//! `yagura-daemon`: the process that owns the windows (each a PTY with its
//! own child process) and serves the IPC protocol to the GUI over the
//! platform's local transport ([`yagura_os`]).
//!
//! Execution order is fixed: argument parsing (`--shutdown`,
//! `--emit-status`, the `--deliver-*` doors, `--report-session`; the answer
//! door `--print-answer` ends here, asking no daemon) -> instance identifier resolution -> the children's base
//! environment -> multi-instance prevention -> connection acceptance. The
//! daemon starts with no window: every window is opened by a client, so none
//! is spawned before the endpoint is protected and a losing multi-instance
//! race, or a client-side invocation, never orphans a child process. The base
//! environment's login-shell read comes earlier, but it is a one-shot capture
//! collected with its whole process tree before the endpoint is bound, not a
//! window's shell.
//!
//! `--shutdown` returns only once the daemon it asked has ended, and fails
//! when that end cannot be confirmed.

mod shutdown;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use yagura_os::{IpcTransport, OsError, PeerAuth, PlatformIpc};

use yagura_daemon::child_env::{
    ChildBaseEnvInputs, LOGIN_ENV_MAX_OUTPUT_BYTES, resolve_child_base_env,
};
use yagura_daemon::cli::{self, CliCommand, HOOK_STDIN_DRAIN_GRACE};
use yagura_daemon::config::{
    ReportKeeper, StartupParts, ensure, log_dir, registration_cwd,
    remove_retired_beside_executable, resolve_default_window_cwd, resolve_input_echo_window_ms,
    resolve_max_windows, resolve_resize_redraw_window_ms, resolve_status_token_override,
};
use yagura_daemon::control::{self, ApprovalPolicy};
use yagura_daemon::detector::definition::bundled_definition_names;
use yagura_daemon::detector::layers::DetectionLayers;
use yagura_daemon::holder_host::{HolderPlace, holder_file_name};
use yagura_daemon::inbox::{PointerValue, is_session_id, values_at_pointers};
use yagura_daemon::ipc::{attachment, chat, plan};
use yagura_daemon::palette_store::PaletteStore;
use yagura_daemon::profile::ProfileOs;
use yagura_daemon::profile_hook_events::HookOrigin;
use yagura_daemon::store;
use yagura_daemon::transcript::TranscriptPath;
use yagura_daemon::{DaemonConfig, IpcServer, WindowRegistry, WindowsShellSearch, resolve_shell};
use yagura_protocol::{
    ClientMessage, DOOR_ANSWER_TIMEOUT, DaemonMessage, DeliveryStream, Door, HookInputValue,
    HookPointer, HookPointerKind, WindowCredentials, WindowStatus, decode_daemon_message,
    encode_client_message, frame_encode, process_window_credentials, status_detail_line,
};

/// A client-side connection to the daemon's endpoint, named through the OS
/// boundary.
type ClientConnection = <PlatformIpc as IpcTransport>::ClientConnection;

/// Stands in for a startup-log field the OS would not tell us.
const UNKNOWN_LOG_FIELD: &str = "unknown";

/// Whether this process runs in a window whose daemon is not one of this
/// side's, by the window's side mark.
fn window_of_unreachable_side() -> bool {
    let mark = std::env::var_os(yagura_protocol::WINDOW_HOST_ENV);
    yagura_os::window_side(mark.as_deref(), yagura_os::program::Platform::host()).is_unreachable()
}

fn main() -> Result<ExitCode> {
    let args = yagura_protocol::process_args();
    // The overlay door is no hook door: none of its failures may look like the
    // silent success a hook outside a window has, so it is decided first.
    if cli::names_overlay_door(&args) {
        return Ok(launch_overlay_door(&args));
    }
    // A hook also runs outside any window (a CLI started by hand) and may carry
    // arguments only a newer copy knows, so it is decided on the raw arguments,
    // before they are parsed and before logging is set up: such a hook stays
    // silent and leaves no trace. So does another instance's hook inside a window:
    // registered hooks run in every session of the CLI. A window of the other
    // side's daemon is judged first, by its side alone: credentials found there
    // belong to a window no daemon of this side knows.
    let credentials = process_window_credentials(&args, yagura_os::open_regular_file);
    if cli::names_hook_door(&args)
        && (window_of_unreachable_side()
            || credentials.is_none()
            || cli::names_another_instance(&args, std::env::var_os("YAGURA_INSTANCE")))
    {
        // The CLI writes its input to the hook; a hook that leaves it unread
        // would make that write fail. Bounded like a door inside a window, for a
        // CLI that leaves stdin open.
        let _ = drain_hook_stdin().recv_timeout(HOOK_STDIN_DRAIN_GRACE);
        return Ok(ExitCode::SUCCESS);
    }
    let command = match cli::parse_args(&args) {
        Ok(command) => command,
        // A hook written by a newer copy may carry an argument this copy does not
        // know; refusing it would fail the CLI's hook, so inside a window it is
        // read to its end and left unanswered. Only a window's own process has
        // credentials, so a mistyped daemon start outside one still fails.
        Err(error) if credentials.is_some() => {
            ignore_unreadable_hook(&error);
            return Ok(ExitCode::SUCCESS);
        }
        Err(error) => return Err(error).context("invalid command line"),
    };
    // Answers what the window's open left, so it answers while no daemon runs.
    if let CliCommand::PrintAnswer { name } = &command {
        return Ok(print_answer(&args, name));
    }
    // Resolves no instance and creates none: a step names the folder it works on.
    if let CliCommand::InstallerStep(step) = command {
        return Ok(yagura_daemon::installer_step::run(&step));
    }

    // Before any thread or child exists: a daemon holds a few descriptors for
    // every window, more than a default soft limit allows for many windows.
    let descriptor_limit = matches!(command, CliCommand::Run { .. })
        .then(raise_descriptor_limit)
        .flatten();

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("failed to build the tokio runtime")?;

    runtime.block_on(async_main(command, credentials, descriptor_limit))
}

/// Raises the soft descriptor limit; the children started later get the one
/// from before back.
#[cfg(unix)]
fn raise_descriptor_limit() -> Option<std::io::Result<u64>> {
    Some(yagura_os::platform_unix::raise_descriptor_limit())
}

#[cfg(not(unix))]
fn raise_descriptor_limit() -> Option<std::io::Result<u64>> {
    None
}

/// The answer door: prints the answer for the hook event `name` the window's
/// open left beside the `--credentials` file in `args`, asking no daemon.
/// The file itself must read as a window's credentials file: credentials in
/// the environment do not vouch for a folder the arguments name. Prints
/// nothing when there is no such answer, and always ends with 0, as a hook
/// door does.
fn print_answer(args: &[String], name: &str) -> ExitCode {
    let drained = drain_hook_stdin();
    let answer = yagura_protocol::credentials_path_arg(args)
        .and_then(|file| yagura_daemon::wake_file::answer_beside(&file, name));
    if let Some(answer) = answer {
        let mut stdout = std::io::stdout().lock();
        let _ = stdout.write_all(&answer).and_then(|()| stdout.flush());
    }
    let _ = drained.recv_timeout(HOOK_STDIN_DRAIN_GRACE);
    ExitCode::SUCCESS
}

/// Leaves a command line this copy cannot read unanswered: one warning in the
/// instance's log (no argument value), then stdin read to its end, bounded.
fn ignore_unreadable_hook(error: &cli::CliError) {
    // No instance means no log to put the warning in.
    if let Ok(namespace) = cli::resolve_instance_id(std::env::var_os("YAGURA_INSTANCE")) {
        init_client_logging(&namespace);
        tracing::warn!(
            "a window's command line was ignored and its input read to the end: {}",
            error.without_values()
        );
    }
    let _ = drain_hook_stdin().recv_timeout(HOOK_STDIN_DRAIN_GRACE);
}

/// Sets up a client-side command: logging into the instance's existing log and
/// the endpoint resolved without creating it, so a command addressed to an
/// instance that never started leaves nothing behind.
fn client_endpoint(ipc: &PlatformIpc, namespace: &yagura_os::InstanceNamespace) -> Result<String> {
    init_client_logging(namespace);
    let user = ipc
        .current_user_id()
        .context("failed to resolve the current user identifier")?;
    Ok(yagura_os::default_endpoint(&user, namespace))
}

async fn async_main(
    command: CliCommand,
    credentials: Option<WindowCredentials>,
    descriptor_limit: Option<std::io::Result<u64>>,
) -> Result<ExitCode> {
    // Resolved before anything else that derives from it (the log directory,
    // the endpoint name): every command needs a namespace, and the logger is
    // not yet installed, so a rejection here reaches stderr through this
    // function's own `Result`.
    let namespace = cli::resolve_instance_id(std::env::var_os("YAGURA_INSTANCE"))
        .context("failed to resolve YAGURA_INSTANCE")?;

    let ipc = PlatformIpc::default();

    // Every client-side command is resolved before anything else: neither may
    // enter the multi-instance-prevention sequence below, where an
    // already-running daemon would make this process exit successfully. Only
    // `Run` below may create the instance's directories.
    let (
        detection_name,
        detection_dir_arg,
        playbook_arg,
        profiles_dir_arg,
        approver_exe_arg,
        roles_arg,
    ) = match command {
        CliCommand::Shutdown => {
            let endpoint = client_endpoint(&ipc, &namespace)?;
            return send_shutdown(&ipc, &endpoint).await.map(succeeded);
        }
        door @ (CliCommand::EmitStatus { .. }
        | CliCommand::DeliverContext { .. }
        | CliCommand::DeliverTake { .. }
        | CliCommand::DeliverWait { .. }
        | CliCommand::ReportSession { .. }) => {
            let endpoint = client_endpoint(&ipc, &namespace)?;
            return run_hook(&ipc, &endpoint, door, credentials).await;
        }
        CliCommand::Hook { profile, event } => {
            let endpoint = client_endpoint(&ipc, &namespace)?;
            return run_hook_event(&ipc, &endpoint, (&profile, &event), credentials).await;
        }
        // Run by `main` before anything else.
        CliCommand::LaunchOverlay => {
            anyhow::bail!("--launch-overlay is not run as one of the daemon's commands")
        }
        CliCommand::PrintAnswer { .. } => {
            anyhow::bail!("--print-answer is not run as one of the daemon's commands")
        }
        CliCommand::InstallerStep(_) => {
            anyhow::bail!("--installer-step is not run as one of the daemon's commands")
        }
        // `--detection` / `--detection-dir` / `--playbook` /
        // `--profiles-dir` / `--approver-exe` / `--roles`
        // configure the daemon this process is about to start, and are
        // meaningless for the client-side commands above.
        CliCommand::Run {
            detection_name,
            detection_dir_arg,
            playbook_arg,
            profiles_dir_arg,
            approver_exe_arg,
            roles_arg,
        } => (
            detection_name,
            detection_dir_arg,
            playbook_arg,
            profiles_dir_arg,
            approver_exe_arg,
            roles_arg,
        ),
    };

    init_logging(&namespace);
    match descriptor_limit {
        Some(Ok(soft)) => tracing::info!("descriptor limit: {soft}"),
        Some(Err(error)) => {
            tracing::warn!("the descriptor limit could not be read to raise it: {error}");
        }
        None => {}
    }
    // Fail-closed on a platform whose identity support is not implemented:
    // without the daemon's own identifier neither the endpoint protection nor
    // the peer check can be built, so startup stops here.
    let daemon_sid = ipc
        .current_user_id()
        .context("failed to resolve the current user identifier")?;
    // Owning: the daemon's bind path, which may create the Unix runtime
    // directory. Clients use the non-owning `yagura_os::default_endpoint`.
    let endpoint = yagura_os::default_endpoint_owning(&daemon_sid, &namespace);

    // This check sits here, inside the `Run` continuation and before the
    // endpoint is bound, because it guards a resource (the session store) only `Run` opens;
    // `--shutdown` / `--emit-status` already returned above and never reach it.
    let env_store_db = std::env::var_os("YAGURA_STORE_DB");
    if yagura_os::store_override_conflicts(&namespace, env_store_db.as_deref()) {
        return Err(
            anyhow::Error::new(yagura_os::StartupEnvError::StoreOverrideWithNamedInstance)
                .context("YAGURA_STORE_DB is set; unset it to start this named instance"),
        );
    }
    // Before the endpoint is bound: a daemon that cannot capture its peers would
    // refuse every client. The log line is for a daemon the GUI started, whose
    // stderr nobody reads.
    if let Err(error) = yagura_os::peer_capture::check_peer_capture_available() {
        let refusal = yagura_os::StartupEnvError::peer_capture_unavailable(&error);
        tracing::error!("{refusal}");
        return Err(anyhow::Error::new(refusal));
    }

    // Whether the daemon inherited a terminal decides whether the login shell
    // is read.
    let term = std::env::var_os("TERM");
    let shell_env = std::env::var_os("SHELL").map(PathBuf::from);
    // Before the endpoint is bound: a client that can connect must find the
    // children's environment already decided (the GUI waits out the read).
    let child_base_env = resolve_child_base_env(ChildBaseEnvInputs {
        host_os: ProfileOs::host(),
        term,
        shell_env: shell_env.clone(),
        passwd_shell: tokio::task::spawn_blocking(yagura_os::login_shell::passwd_login_shell)
            .await
            .ok()
            .flatten(),
        shell_exists: yagura_os::program::default_is_executable,
        inherited: std::env::vars_os().collect(),
        preferred_locale: yagura_locale::preferred_locale()
            .and_then(|preferred| preferred.utf8_name()),
        locale_exists: yagura_locale::locale_exists,
        limits: yagura_os::CaptureLimits {
            timeout: yagura_os::LOGIN_ENV_READ_TIMEOUT,
            max_output_bytes: LOGIN_ENV_MAX_OUTPUT_BYTES,
        },
    })
    .await;

    // Multi-instance prevention, create-first: the endpoint name is claimed
    // by binding it and that very listener is kept for serving, so no
    // squatter can slip into a probe/drop/recreate window. The endpoint's lock
    // tells a daemon still setting up from a squatter without waiting on it.
    let security = ipc
        .endpoint_security()
        .context("failed to build the ipc endpoint security")?;
    // Another program can remove the endpoint's files under a running daemon, and
    // the endpoint is then free; the lock beside the session store still tells.
    #[cfg(unix)]
    let store_lock = match lock_store(&namespace, env_store_db.clone()) {
        Ok(lock) => lock,
        Err(OsError::EndpointHeld(reason)) => {
            tracing::warn!("an existing yagura-daemon keeps the session store ({reason}); exiting");
            return Ok(ExitCode::SUCCESS);
        }
        Err(error) => {
            tracing::warn!("the session store is not locked against a second daemon: {error}");
            None
        }
    };
    #[cfg_attr(
        not(unix),
        expect(unused_mut, reason = "only Unix has a lock to hand it")
    )]
    let mut listener = match ipc.bind(&endpoint, security).await {
        Ok(listener) => listener,
        Err(OsError::EndpointHeld(reason)) => {
            tracing::info!("an existing yagura-daemon is already running ({reason}); exiting");
            return Ok(ExitCode::SUCCESS);
        }
        Err(err) => {
            tracing::error!(
                "failed to claim the ipc endpoint ({err}) and no daemon holds its lock; \
                 a non-daemon process may be occupying the endpoint name"
            );
            std::process::exit(1);
        }
    };

    #[cfg(unix)]
    if let Some(lock) = store_lock {
        listener.hold(lock);
    }

    let defaults = DaemonConfig::default();
    let max_windows = resolve_max_windows(
        std::env::var("YAGURA_MAX_WINDOWS").ok().as_deref(),
        defaults.max_windows,
    );
    let input_echo_window_ms = resolve_input_echo_window_ms(
        std::env::var("YAGURA_INPUT_ECHO_WINDOW_MS").ok().as_deref(),
        defaults.input_echo_window_ms,
    );
    let resize_redraw_window_ms = resolve_resize_redraw_window_ms(
        std::env::var("YAGURA_RESIZE_REDRAW_WINDOW_MS")
            .ok()
            .as_deref(),
        defaults.resize_redraw_window_ms,
    );
    // The playbook is read exactly once, here. A path that cannot be read or
    // parsed leaves the policy at `None`, so a broken playbook degrades to
    // "nothing is auto-approved" instead of taking the daemon down.
    let playbook = cli::resolve_playbook(playbook_arg, std::env::var_os("YAGURA_PLAYBOOK"));
    // Logged verbatim, with no `canonicalize()`: an explicitly given path may
    // be relative, and Windows's `canonicalize` would add a `\\?\` prefix
    // that would not match what an operator typed or sees on disk.
    match playbook.as_deref() {
        Some(path) => tracing::info!("resolved playbook: {}", path.display()),
        None => tracing::info!("no playbook resolved"),
    }
    let approval_policy = playbook
        .as_deref()
        .and_then(|path| match control::load_policy(path) {
            Ok(policy) => Some(policy),
            Err(err) => {
                tracing::warn!(
                    "failed to load the playbook {}: {err}; \
                     every destructive operation stays denied",
                    path.display()
                );
                None
            }
        });

    // Canonicalized once, here, so that `register_approver` compares two
    // already-normalized paths without touching the filesystem per frame.
    let approver_exe = match approver_exe_arg {
        Some(path) => match path.canonicalize() {
            Ok(resolved) => Some(resolved),
            Err(err) => {
                tracing::warn!(
                    "approver registration disabled: --approver-exe could not be resolved: {err}"
                );
                None
            }
        },
        None => {
            tracing::warn!("approver registration disabled: --approver-exe was not given");
            None
        }
    };

    let config_base = yagura_os::default_config_base_dir();
    let detection_layers = DetectionLayers::from_resolution(cli::resolve_detection_dir(
        detection_dir_arg,
        std::env::var_os("YAGURA_DETECTION_DIR"),
        config_base.clone(),
        &namespace,
    ));
    log_startup_identity();
    log_detection_layers(&detection_layers);

    // Built once, here, from the same base environment every child starts
    // with, so resolution searches the `PATH` the resolved program will see;
    // carried forward on `DaemonConfig` for every resolution thereafter.
    let program_lookup = child_base_env.program_lookup();
    // Logged the same way as the playbook / detection-dir resolution above.
    let (profiles_dir, bundled_profiles) = match cli::resolve_profiles_dir(
        profiles_dir_arg,
        std::env::var_os("YAGURA_PROFILES_DIR"),
        config_base.clone(),
        &namespace,
    ) {
        cli::ProfilesDirResolution::Explicit(path) => {
            tracing::info!(
                "resolved profiles dir: {} (explicit, alone)",
                path.display()
            );
            (Some(path), false)
        }
        cli::ProfilesDirResolution::ConfigRoot(path) => {
            tracing::info!(
                "resolved profiles dir: {} (over the shipped profiles)",
                path.display()
            );
            (Some(path), true)
        }
        cli::ProfilesDirResolution::Unresolved => {
            tracing::info!("no profiles dir resolved: the shipped profiles alone");
            (None, true)
        }
    };
    let roles_path = cli::resolve_roles_path(
        roles_arg,
        std::env::var_os("YAGURA_ROLES"),
        config_base,
        &namespace,
    );
    match roles_path.as_deref() {
        Some(path) => tracing::info!("resolved roles path: {}", path.display()),
        None => tracing::info!("no roles path resolved"),
    }

    // One home directory serves both the default window cwd and
    // `config.home_dir`. The existence check runs off the async workers: a
    // home on a network mount can stall.
    let home_dir = std::env::home_dir();
    let default_window_cwd = {
        let home_dir = home_dir.clone();
        tokio::task::spawn_blocking(move || {
            resolve_default_window_cwd(home_dir.as_deref(), &|path: &Path| path.is_dir())
        })
        .await
        .ok()
        .flatten()
    };
    match default_window_cwd.as_deref() {
        Some(path) => tracing::info!("default window cwd: {}", path.display()),
        None => match home_dir.as_deref() {
            Some(path) => tracing::warn!(
                "the home directory {} is not an existing directory; a window opened \
                 without a cwd starts in the daemon's current directory",
                path.display()
            ),
            None => tracing::warn!(
                "no home directory resolved; a window opened without a cwd starts in \
                 the daemon's current directory"
            ),
        },
    }

    let mut config = DaemonConfig::from_startup(StartupParts {
        detection_dir: detection_layers.directory,
        bundled_definitions: detection_layers.bundled,
        detection_name,
        max_windows,
        input_echo_window_ms,
        resize_redraw_window_ms,
        playbook,
        approval_policy: approval_policy.clone(),
        approver_exe,
        // Test / development-only escape hatch. Production leaves this env
        // var unset, so the registry generates its token from the OS RNG.
        status_token_override: resolve_status_token_override(
            std::env::var("YAGURA_STATUS_TOKEN_OVERRIDE")
                .ok()
                .as_deref(),
        ),
        profiles_dir,
        bundled_profiles,
        roles_path,
        program_lookup,
        child_base_env,
        default_window_cwd,
    });
    control::apply_limits(
        &mut config,
        approval_policy.as_ref().and_then(ApprovalPolicy::limits),
    );
    control::apply_chat_section(
        &mut config,
        approval_policy
            .as_ref()
            .and_then(|policy| policy.chat.as_ref()),
    );
    control::apply_plans_section(
        &mut config,
        approval_policy
            .as_ref()
            .and_then(|policy| policy.plans.as_ref()),
    );
    let configured_shell = std::env::var_os("YAGURA_SHELL").map(PathBuf::from);
    // Unix only: the user's login shell is a better fallback than a hardcoded
    // literal, and `$SHELL` is read above rather than inside the pure
    // `resolve_shell`, keeping that function free of environment access.
    // `WindowsShellSearch::from_env` is likewise read once, here, rather than
    // inside `resolve_shell`.
    let windows_shell_search = WindowsShellSearch::from_env();
    // A profile that omits `[command]` uses exactly this shell, resolved once
    // here rather than re-read from the environment by every launch. Without
    // one the daemon still serves: only such a profile is refused.
    config.default_shell = match resolve_shell(
        configured_shell.as_deref(),
        shell_env.as_deref(),
        &windows_shell_search,
    ) {
        // A window's argv is UTF-8, so a shell path that is not cannot be launched.
        Ok(shell) if shell.to_str().is_some() => Some(shell),
        Ok(shell) => {
            tracing::warn!(
                "the resolved shell path {} is not valid UTF-8; a profile without \
                 [command] cannot open a window",
                shell.display()
            );
            None
        }
        Err(err) => {
            tracing::warn!(
                "failed to resolve a shell executable: {err}; a profile without \
                 [command] cannot open a window"
            );
            None
        }
    };
    config.mcp_bridge = resolve_mcp_bridge(config.host_os.platform());
    config.wsl_guest = yagura_os::host_is_wsl();
    config.holder_exe = resolve_holder_exe();
    // One spelling of the holders directory for every launch: a holder's
    // endpoint name is derived from it.
    let state_base = yagura_os::default_state_base_dir();
    config.holder_place = match &state_base {
        Some(base) => Some(HolderPlace {
            daemon_endpoint: endpoint.clone(),
            holders_dir: yagura_os::instance_dir(base, &namespace).join(HOLDERS_DIR_NAME),
            log_file: Some(log_dir(base, &namespace).join(LOG_FILE_NAME)),
        }),
        None => {
            tracing::warn!(
                "no state directory resolved; window holders keep their files in a temporary \
                 directory of this run"
            );
            None
        }
    };
    // Beside the holders' records: without them no window outlives this daemon.
    // The endpoint is already bound, so this is the boot count's only writer.
    if let Some(base) = state_base {
        let dir = yagura_os::instance_dir(&base, &namespace);
        let advanced =
            tokio::task::spawn_blocking(move || yagura_daemon::status_boot::advance(&base, &dir));
        config.status_boot = match advanced.await {
            Ok(boot) => boot,
            Err(err) => {
                tracing::warn!(
                    "the daemon boot count could not be taken ({err}); this daemon names no \
                     boot, so readers do not order its status generations"
                );
                None
            }
        };
    }
    config.mcp_config_dir = yagura_os::default_state_base_dir()
        .map(|base| yagura_os::instance_dir(&base, &namespace).join(MCP_CONFIG_DIR_NAME));
    config.report_keeper = tokio::task::spawn_blocking({
        let namespace = namespace.clone();
        move || resolve_report_keeper(&namespace)
    })
    .await
    .ok()
    .flatten();
    // The start waits for the first attempt, so the sweeps are over before the
    // first request; a refusal is tried again when a window opens.
    ensure(&config).await;
    // A named instance's registration must carry `YAGURA_INSTANCE` so
    // it never overwrites, or reads as, the default instance's own.
    config.instance_id = namespace.id().map(str::to_string);
    config.home_dir = home_dir;
    let data_base_dir = yagura_os::default_data_base_dir();
    config.data_base_dir = data_base_dir.clone();
    config.registration_cwd =
        yagura_os::default_state_base_dir().map(|base| registration_cwd(&base, &namespace));
    // Armed before the registry takes its copy, so every clone shares it.
    #[cfg(feature = "fault-injection")]
    {
        config.faults = yagura_daemon::fault_point::FaultPoints::from_env()
            .context("failed to arm the fault point")?;
        if let Some(point) = config.faults.point() {
            tracing::warn!(point = point.name(), "fault point armed");
        }
    }

    let registry = Arc::new(WindowRegistry::new(config.clone()));
    // Held out here so that a body that ends any way but by `--shutdown` leaves
    // the registry, and with it every window and credentials folder, undropped.
    let kept_registry = Arc::clone(&registry);
    let body = tokio::spawn(async move {
        serve(
            registry,
            config,
            ServeInputs {
                endpoint,
                listener,
                daemon_sid,
                env_store_db,
                data_base_dir,
                namespace,
            },
        )
        .await
    });
    match body.await {
        Ok(Ok(code)) => {
            drop(kept_registry);
            Ok(code)
        }
        Ok(Err(error)) => {
            tracing::error!(
                "the daemon stopped with an error; its windows and their credentials are left \
                 for the next daemon: {error:#}"
            );
            std::process::exit(1);
        }
        Err(error) => {
            tracing::error!(
                "the daemon stopped on a panic; its windows and their credentials are left \
                 for the next daemon: {error}"
            );
            std::process::exit(1);
        }
    }
}

/// Takes the lock beside the session store of `namespace`, which one daemon holds
/// at a time. `None` for a store that is no file, which no other daemon can open.
#[cfg(unix)]
fn lock_store(
    namespace: &yagura_os::InstanceNamespace,
    env_store_db: Option<std::ffi::OsString>,
) -> Result<Option<yagura_os::platform_unix::EndpointLock>, OsError> {
    if env_store_db
        .as_ref()
        .is_some_and(|store| store.is_empty() || store == ":memory:")
    {
        return Ok(None);
    }
    let data_base = yagura_os::default_data_base_dir();
    if env_store_db.is_none()
        && let Some(base) = &data_base
        && let Err(reason) =
            yagura_os::secure_owned_dir(base, &yagura_os::instance_dir(base, namespace))
    {
        tracing::debug!("{reason}");
    }
    let store = store::resolve_db_path(
        None,
        env_store_db,
        data_base.map(PathBuf::into_os_string),
        namespace,
    )
    .ok_or_else(|| {
        OsError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "it has no place",
        ))
    })?;
    if let Some(folder) = store.parent() {
        std::fs::create_dir_all(folder).map_err(OsError::Io)?;
    }
    yagura_os::platform_unix::lock_endpoint(&store).map(Some)
}

/// What `serve` takes from the start besides the registry and the config.
struct ServeInputs {
    endpoint: String,
    listener: <PlatformIpc as IpcTransport>::Listener,
    daemon_sid: String,
    env_store_db: Option<std::ffi::OsString>,
    data_base_dir: Option<PathBuf>,
    namespace: yagura_os::InstanceNamespace,
}

/// Everything after the registry exists, up to and including the serve loop.
/// Returns only by `--shutdown` (`Ok`) or by an error; the caller leaves the
/// windows alone for either failure.
async fn serve(
    registry: Arc<WindowRegistry>,
    mut config: DaemonConfig,
    inputs: ServeInputs,
) -> Result<ExitCode> {
    let ServeInputs {
        endpoint,
        listener,
        daemon_sid,
        env_store_db,
        data_base_dir,
        namespace,
    } = inputs;

    // The store is wired before any window can be opened or taken back.
    let explicit_db_path = config.store_db_path.clone();
    let store_db_path = store::resolve_db_path(
        explicit_db_path.clone(),
        env_store_db.clone(),
        data_base_dir.clone().map(PathBuf::into_os_string),
        &namespace,
    );
    // The IPC layer answers restore candidates from the config, so the
    // resolved path must reach the config before the store is wired; the two
    // can then never name different files.
    config.store_db_path_resolved = store_db_path.clone();
    // Only the default `<data_base>/<namespace>` layout is narrowed to an
    // owner-only directory; forcing a caller-chosen path to 0700 could break
    // other legitimate access to it. `env_store_db` is always `None` here for
    // a named instance (the `YAGURA_STORE_DB` check above already refused the
    // combination), so this stays reachable for every instance rather than
    // just the default one.
    if explicit_db_path.is_none()
        && env_store_db.is_none()
        && let Some(base) = &data_base_dir
        && let Err(reason) =
            yagura_os::secure_owned_dir(base, &yagura_os::instance_dir(base, &namespace))
    {
        tracing::warn!("{reason}; the session store directory may not be owner-restricted");
    }
    store::wire_into(&registry, store_db_path);

    // The windows a previous daemon of this instance left are registered
    // before any connection is accepted; each one's holder is reached once
    // the server accepts, since a holder lets in only a daemon it can reach.
    let (accepting, accepted) = tokio::sync::watch::channel(false);
    let remaining = yagura_daemon::recovery::take_back_windows(&registry, accepted)
        .await
        .context("taking the windows back panicked")?;
    let remaining_ids = remaining.window_ids();

    // The endpoint is held and the windows that remain are known, so what is
    // left in there for any other window belongs to no window that may run.
    if let Some(dir) = config.mcp_config_dir.clone() {
        let registry = Arc::clone(&registry);
        tokio::task::spawn_blocking(move || {
            registry.remove_stale_credentials(&dir, &remaining);
        })
        .await
        .context("the startup credentials cleanup panicked")?;
    }

    // Opening a database is blocking I/O, so it runs on a blocking thread
    // rather than this async one. Installed before any window can be opened,
    // so every participant window gets the intro.
    let chat = Arc::new(
        tokio::task::spawn_blocking({
            let config = config.clone();
            let remaining_ids = remaining_ids.clone();
            move || chat::ChatRuntime::from_config(&config, &remaining_ids)
        })
        .await
        .context("chat runtime initialization panicked")?,
    );
    chat::install_intro_hook(&registry, chat.clone());

    // Opened after the restart (clearing the plan owners and task window
    // bindings of every window that did not remain), on a blocking thread for
    // the same reason the chat store above is.
    let ledger = Arc::new(
        tokio::task::spawn_blocking({
            let config = config.clone();
            move || plan::PlanRuntime::from_config(&config, &remaining_ids)
        })
        .await
        .context("plan ledger initialization panicked")?,
    );

    let attachments = Arc::new(
        tokio::task::spawn_blocking({
            let config = config.clone();
            move || attachment::AttachmentRuntime::from_config(&config)
        })
        .await
        .context("attachment store initialization panicked")?,
    );

    // Read before any window can be opened, so the first one already answers
    // with what the GUI last sent.
    let palette_store = tokio::task::spawn_blocking({
        let registry = Arc::clone(&registry);
        let db_path = config.store_db_path_resolved.clone();
        move || open_palette_store(&registry, db_path.as_deref())
    })
    .await
    .context("default palette store initialization panicked")?;

    #[cfg(feature = "fault-injection")]
    let faults = config.faults.clone();
    let mut server = IpcServer::new_with_chat(registry, endpoint, config, chat)
        .with_ledger(ledger)
        .with_attachments(attachments)
        .with_accepting(accepting);
    if let Some(palette_store) = palette_store {
        server = server.with_palette_store(palette_store);
    }
    server.restore_kept_parcels().await;
    let server = Arc::new(server);
    #[cfg(feature = "fault-injection")]
    faults.panic_before_serving();
    server
        .run_with_listener(listener, daemon_sid)
        .await
        .context("IPC server loop failed")?;
    Ok(ExitCode::SUCCESS)
}

/// Opens the store of the default palettes and hands what it holds to
/// `registry`. `None` when there is no database or it cannot be opened: the
/// palettes then live in memory for this run only.
fn open_palette_store(registry: &WindowRegistry, db_path: Option<&Path>) -> Option<PaletteStore> {
    let db_path = db_path?;
    let store = match PaletteStore::open(db_path) {
        Ok(store) => store,
        Err(err) => {
            tracing::warn!("default palettes will not be saved: {err}");
            return None;
        }
    };
    match store.load() {
        Ok(Some(palettes)) => {
            registry.set_default_palettes(palettes);
        }
        Ok(None) => {}
        Err(err) => tracing::warn!("failed to read the saved default palettes: {err}"),
    }
    Some(store)
}

fn succeeded((): ()) -> ExitCode {
    ExitCode::SUCCESS
}

/// Directory, under the instance's state directory, holding the MCP
/// settings files profile launches ask for.
const MCP_CONFIG_DIR_NAME: &str = "mcp";

/// File stem of the MCP bridge executable shipped next to the daemon.
const MCP_BRIDGE_EXE_STEM: &str = "yagura-mcp";

/// Directory, under the instance's state directory, the window holders keep
/// their records in.
const HOLDERS_DIR_NAME: &str = "holders";

/// The daemon's log file in its log directory.
const LOG_FILE_NAME: &str = "daemon.log";

/// The window holder shipped beside this executable, and nowhere else.
/// `None` (with an error) when the daemon's own location is unknown: no
/// window can open then.
fn resolve_holder_exe() -> Option<PathBuf> {
    let holder = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(holder_file_name())));
    match holder.as_deref() {
        Some(path) => tracing::info!("window holder: {}", path.display()),
        None => tracing::error!("cannot locate the daemon executable; no window can open"),
    }
    holder
}

/// Resolves the MCP bridge shipped next to this executable, in the form a
/// child process can be handed. `None` (with a warning) when it is absent or
/// its path has no such form: windows then open without MCP injection.
fn resolve_mcp_bridge(platform: yagura_os::program::Platform) -> Option<PathBuf> {
    let dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    let bridge = dir
        .and_then(|dir| yagura_os::resolve_sibling_executable(&dir, MCP_BRIDGE_EXE_STEM, platform))
        .and_then(|path| yagura_os::to_plain_path(&path))
        .filter(|path| path.to_str().is_some());
    match bridge.as_deref() {
        Some(path) => tracing::info!("resolved mcp bridge: {}", path.display()),
        None => tracing::warn!(
            "no usable mcp bridge next to the daemon; windows open without MCP injection"
        ),
    }
    bridge
}

const NO_REPORT_PATH: &str =
    "windows open without the report dir in PATH, so CLI hooks cannot reach the daemon";

/// Blocking: sweeps the retired copies beside the executable and makes the
/// keeper of the report folder (see [`ReportKeeper`]). `None`, with one
/// warning, when no keeper can be made: windows then open with their `PATH`
/// unchanged.
fn resolve_report_keeper(namespace: &yagura_os::InstanceNamespace) -> Option<Arc<ReportKeeper>> {
    let exe = std::env::current_exe()
        .map_err(|err| tracing::warn!("failed to resolve the daemon executable: {err}"))
        .ok()?;
    remove_retired_beside_executable(&exe);
    let Some(base) = yagura_os::default_report_base_dir() else {
        tracing::warn!("failed to resolve the report directory's base; {NO_REPORT_PATH}");
        return None;
    };
    let keeper = ReportKeeper::new(&base, namespace, exe);
    if keeper.is_none() {
        tracing::warn!("failed to identify the daemon executable; {NO_REPORT_PATH}");
    }
    keeper.map(Arc::new)
}

/// Logs which build is running: the package version compiled in, the
/// executable's path and the time that file was last modified (unix seconds),
/// so a log can be tied back to the binary that produced it. A field the OS
/// does not answer for is reported as `unknown` rather than taken as a
/// startup failure.
fn log_startup_identity() {
    let exe = std::env::current_exe().ok();
    let exe_display = exe.as_ref().map_or_else(
        || UNKNOWN_LOG_FIELD.to_string(),
        |path| path.display().to_string(),
    );
    let exe_modified = exe
        .as_ref()
        .and_then(|path| std::fs::metadata(path).ok())
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or_else(
            || UNKNOWN_LOG_FIELD.to_string(),
            |since_epoch| since_epoch.as_secs().to_string(),
        );
    tracing::info!(
        "daemon starting: version={} exe={} exe_modified={}",
        env!("CARGO_PKG_VERSION"),
        exe_display,
        exe_modified
    );
}

/// Logs the resolved definition layers: the directory layer's path (or
/// `none`), which combination of layers that makes, and how many bundled
/// definitions this daemon can reach.
///
/// The directory is logged verbatim, with no `canonicalize()`, for the same
/// reason the playbook path above is: an explicitly given path may be
/// relative, and Windows's `canonicalize` would add a `\\?\` prefix that
/// matches neither what an operator typed nor what is on disk.
fn log_detection_layers(layers: &DetectionLayers) {
    let directory = layers
        .directory
        .as_deref()
        .map_or_else(|| "none".to_string(), |path| path.display().to_string());
    let mode = match (layers.directory.is_some(), layers.bundled) {
        (true, false) => "exclusive",
        (true, true) => "overlay",
        (false, true) => "bundled-only",
        (false, false) => "disabled",
    };
    let bundled = if layers.bundled {
        bundled_definition_names().len()
    } else {
        0
    };
    tracing::info!(
        "detection layers: directory={} mode={} bundled={}",
        directory,
        mode,
        bundled
    );
}

/// Connects to `endpoint`, sends `shutdown` (the `--shutdown` CLI entry
/// point) and returns once the daemon's process has ended. The wait has no
/// time limit: the daemon bounds its own windows' close.
///
/// # Errors
///
/// Fails when the daemon cannot be reached or the message cannot be sent,
/// and when its end cannot be confirmed (its process id is not known, its
/// process cannot be opened, or the wait fails); a daemon whose end is not
/// confirmed is never reported as stopped.
async fn send_shutdown(ipc: &PlatformIpc, endpoint: &str) -> Result<()> {
    let mut client = ipc.connect(endpoint).await.with_context(|| {
        format!("failed to connect to the daemon endpoint {endpoint} for --shutdown")
    })?;
    // Watched before the message is sent, so the daemon's end cannot be missed.
    let watch = watch_server_exit(ipc, &client);
    let frame = frame_encode(&encode_client_message(&ClientMessage::Shutdown));
    let client = &mut client;
    shutdown::shut_down_and_confirm(
        watch,
        move || async move { Ok(client.write_all(&frame).await?) },
        |watch| async move { Ok(tokio::task::spawn_blocking(move || watch.wait()).await??) },
    )
    .await
}

/// A watch of the end of the process serving `client`'s endpoint; `None`
/// when no such process runs any more, which is its end.
fn watch_server_exit(
    ipc: &PlatformIpc,
    client: &ClientConnection,
) -> Result<Option<yagura_os::ExitWatch>> {
    let pid = ipc
        .server_process_id(client)
        .context("the daemon's process id is not known")?;
    let start = yagura_os::process_start(pid)
        .with_context(|| format!("cannot read the start of the daemon process {pid}"))?;
    let Some(start) = start else {
        return Ok(None);
    };
    let handle = yagura_os::ProcessHandle::open(pid, &start)
        .with_context(|| format!("cannot open the daemon process {pid}"))?;
    let Some(handle) = handle else {
        return Ok(None);
    };
    handle
        .watch_exit()
        .map(Some)
        .with_context(|| format!("cannot watch the daemon process {pid} for its end"))
}

/// A hook's stdin being read to its end on a thread of its own, so the CLI
/// that wrote it never sees its write fail.
struct StdinDrain {
    ended: std::sync::mpsc::Receiver<()>,
    waited: std::cell::Cell<bool>,
}

impl StdinDrain {
    fn new(ended: std::sync::mpsc::Receiver<()>) -> Self {
        Self {
            ended,
            waited: std::cell::Cell::new(false),
        }
    }

    /// Waits for stdin to end, at most `bound`; only the first call waits.
    fn wait(&self, bound: Duration) {
        if !self.waited.replace(true) {
            let _ = self.ended.recv_timeout(bound);
        }
    }
}

/// Runs a hook door that has the credentials of its window
/// (`yagura_protocol::window_credentials`).
///
/// The door always reads the CLI's stdin to the end, so the CLI's write never
/// fails. The values the door needs (`--skip-if`, `--report-session`) are
/// looked for as stdin is read, and the door goes on as soon as they are found
/// or the document has ended, so an answer is not held back by a CLI that
/// leaves stdin open after its input. The end of stdin is waited for, bounded,
/// before the door prints.
async fn run_hook(
    ipc: &PlatformIpc,
    endpoint: &str,
    command: CliCommand,
    credentials: Option<WindowCredentials>,
) -> Result<ExitCode> {
    let started = Instant::now();
    let credentials = credentials.context("a hook door runs only with its window's credentials")?;
    let session_pointer = match &command {
        CliCommand::ReportSession { pointer, .. } => Some(pointer.clone()),
        _ => None,
    };
    let skip_pointer = command.skip_if().map(str::to_string);
    let pointers: Vec<String> = skip_pointer
        .iter()
        .chain(&session_pointer)
        .cloned()
        .collect();
    let (found, drained) = read_hook_stdin(pointers);
    let drained = StdinDrain::new(drained);
    let mut values = found
        .await
        .context("reading the hook input failed")?
        .into_iter();
    let origin = HookOrigin::from_subagent_value(
        skip_pointer.is_some() && values.next().flatten().is_some(),
    );
    let session = values.next().flatten().and_then(PointerValue::into_text);
    let applies = command
        .effect()
        .is_none_or(|effect| effect.applies_to(origin));
    let result = if !applies {
        Ok(ExitCode::SUCCESS)
    } else {
        match command {
            CliCommand::EmitStatus { status, source, .. } => {
                send_status_event(ipc, endpoint, status, source, credentials)
                    .await
                    .map(succeeded)
            }
            door => {
                run_hook_door(ipc, endpoint, door, session, credentials, started, &drained).await
            }
        }
    };
    // Only the end of stdin is waited for; the rest of it is of no use.
    drained.wait(HOOK_STDIN_DRAIN_GRACE);
    result
}

/// Reads stdin to its end on a thread of its own (see [`read_hook_stdin`]);
/// the receiver gets one value when it has ended.
fn drain_hook_stdin() -> std::sync::mpsc::Receiver<()> {
    read_hook_stdin(Vec::new()).1
}

/// Connects to `endpoint` and sends one `StatusEvent` (the `--emit-status`
/// helper), authenticating as the window `credentials` name.
///
/// A `Ping` follows the event and the door ends with the `Pong`: the daemon
/// handles a connection's frames in order, so the event has been handled
/// before the door ends. A refusal of the event is read past.
///
/// # Errors
///
/// Fails when no daemon is reached, when the connection ends before the
/// `Pong`, and when no `Pong` comes within [`DOOR_ANSWER_TIMEOUT`].
async fn send_status_event(
    ipc: &PlatformIpc,
    endpoint: &str,
    status: WindowStatus,
    source: String,
    credentials: WindowCredentials,
) -> Result<()> {
    let WindowCredentials { window_id, token } = credentials;
    let mut client = ipc.connect(endpoint).await.with_context(|| {
        format!("failed to connect to the daemon endpoint {endpoint} for --emit-status")
    })?;
    let event = ClientMessage::StatusEvent {
        source,
        status,
        window_id: Some(window_id),
        token,
    };
    send_hook_request(&mut client, &event).await?;
    send_hook_request(&mut client, &ClientMessage::Ping).await?;
    tokio::time::timeout(DOOR_ANSWER_TIMEOUT, read_until_pong(&mut client))
        .await
        .context("the daemon did not answer")?
}

/// Reads `client` up to the daemon's `Pong`, past any other answer.
async fn read_until_pong(client: &mut ClientConnection) -> Result<()> {
    loop {
        match read_one_daemon_message(client).await {
            Some(DaemonMessage::Pong) => return Ok(()),
            Some(_) => {}
            None => anyhow::bail!("the daemon ended the connection before it answered"),
        }
    }
}

/// Runs one of the commands a CLI's hook uses to reach its window's inbox,
/// authenticating as the window `credentials` name. `session` is the string at
/// the `--report-session` pointer in the hook's stdin.
///
/// What a hook prints and how it ends is the daemon's answer, so a `wait` ends
/// with the exit code the window's profile declares. A refusal prints nothing
/// to stdout and ends with 1, which is never a code a hook reads as a wake.
async fn run_hook_door(
    ipc: &PlatformIpc,
    endpoint: &str,
    command: CliCommand,
    session: Option<String>,
    credentials: WindowCredentials,
    started: Instant,
    drained: &StdinDrain,
) -> Result<ExitCode> {
    let WindowCredentials { window_id, token } = credentials;
    let waits = matches!(command, CliCommand::DeliverWait { .. });
    let read = |door| ClientMessage::DoorRead {
        window_id: window_id.clone(),
        token: token.clone(),
        door,
    };
    let message = match command {
        CliCommand::DeliverContext { .. } => read(Door::Context),
        CliCommand::DeliverTake { .. } => read(Door::Take),
        CliCommand::DeliverWait { .. } => read(Door::Wait),
        CliCommand::ReportSession { .. } => {
            let Some(session) = session.filter(|s| is_session_id(s)) else {
                return Ok(ExitCode::SUCCESS);
            };
            ClientMessage::ReportSession {
                window_id,
                token,
                session,
            }
        }
        other => anyhow::bail!("{other:?} is not a hook door"),
    };

    let mut client = ipc.connect(endpoint).await.with_context(|| {
        format!("failed to connect to the daemon endpoint {endpoint} for a hook door")
    })?;
    send_hook_request(&mut client, &message).await?;

    let answer = if waits {
        read_one_daemon_message(&mut client).await
    } else {
        tokio::time::timeout(DOOR_ANSWER_TIMEOUT, read_one_daemon_message(&mut client))
            .await
            .context("the daemon did not answer")?
    };
    if let Some(DaemonMessage::SessionRecorded { .. }) = answer {
        return Ok(ExitCode::SUCCESS);
    }
    match answer {
        // The daemon went away before it answered a wait: nothing to wake for,
        // and nothing was taken.
        None if waits => Ok(ExitCode::SUCCESS),
        answer => finish_door(&mut client, answer, started, drained).await,
    }
}

/// Ends a door with the daemon's `answer` to its read.
///
/// A delivery is printed, then the daemon is told it was, and the door ends
/// without waiting for a reply: a daemon that ends in between leaves its
/// parcels for the next one, which hands them out again, and none is lost. A
/// door with less than [`cli::HOOK_DOOR_MARGIN`] left of the time its CLI gives the
/// hook prints nothing and does not say it did, so the daemon takes the
/// parcels back. A daemon that names no time leaves the door unmeasured: it
/// prints.
async fn finish_door(
    client: &mut ClientConnection,
    answer: Option<DaemonMessage>,
    started: Instant,
    drained: &StdinDrain,
) -> Result<ExitCode> {
    match answer {
        Some(DaemonMessage::Delivery {
            output,
            stream,
            exit_code,
            hook_timeout_sec,
        }) => {
            drained.wait(cli::door_drain_wait(hook_timeout_sec, started.elapsed()));
            if !cli::door_prints(hook_timeout_sec, started.elapsed()) {
                return Ok(ExitCode::SUCCESS);
            }
            write_hook_output(stream, &output)?;
            // The text is printed whatever comes of this: a daemon that cannot
            // be told puts the parcels back and hands them out again.
            let _ = send_hook_request(client, &ClientMessage::DeliverPrinted).await;
            Ok(ExitCode::from(exit_code))
        }
        // A daemon that predates `door_read` refuses the read by
        // name and takes nothing: there is nothing to print, and the text
        // waits for a newer one.
        Some(DaemonMessage::Error { code, .. }) if code == "unknown_type" => Ok(ExitCode::SUCCESS),
        Some(DaemonMessage::Error { code, .. }) => {
            anyhow::bail!("the daemon refused the request: {code}")
        }
        _ => anyhow::bail!("the daemon sent no usable answer"),
    }
}

/// Runs the overlay door (`--launch-overlay`): prints the launch overlay the
/// daemon makes for the window being launched from what the stdin holds, and
/// ends with success; anything else ends non-zero with one line on stderr
/// that holds no value, and nothing on stdout. A launch statement starts its
/// CLI only with an overlay it was printed.
fn launch_overlay_door(args: &[String]) -> ExitCode {
    match launch_overlay(args) {
        Ok(overlay) => {
            let mut stdout = std::io::stdout().lock();
            if stdout
                .write_all(overlay.as_bytes())
                .and_then(|()| stdout.flush())
                .is_ok()
            {
                return ExitCode::SUCCESS;
            }
            eprintln!("yagura-daemon --launch-overlay: the overlay could not be printed");
        }
        Err(reason) => eprintln!("yagura-daemon --launch-overlay: {reason}"),
    }
    ExitCode::FAILURE
}

/// The overlay [`launch_overlay_door`] prints, or why there is none.
fn launch_overlay(args: &[String]) -> std::result::Result<String, String> {
    use std::io::Read as _;
    use yagura_daemon::launch_overlay::{DoorInputError, MAX_DOOR_INPUT_BYTES, read_door_input};

    cli::parse_args(args).map_err(|error| error.without_values())?;
    let WindowCredentials { window_id, token } =
        process_window_credentials(args, yagura_os::open_regular_file)
            .ok_or_else(|| "the window's credentials are not in its environment".to_string())?;
    let namespace = cli::resolve_instance_id(std::env::var_os("YAGURA_INSTANCE"))
        .map_err(|_| "YAGURA_INSTANCE names no instance".to_string())?;
    let mut input = Vec::new();
    std::io::stdin()
        .lock()
        .take(
            u64::try_from(MAX_DOOR_INPUT_BYTES)
                .unwrap_or(u64::MAX)
                .saturating_add(1),
        )
        .read_to_end(&mut input)
        .map_err(|_| "the input could not be read".to_string())?;
    if input.len() > MAX_DOOR_INPUT_BYTES {
        return Err(DoorInputError::TooLarge.to_string());
    }
    let facts = read_door_input(&input).map_err(|error| error.to_string())?;
    let request = ClientMessage::BuildLaunchOverlay {
        window_id,
        token,
        env: facts.env,
        files: facts.files,
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "the door could not start".to_string())?;
    runtime.block_on(async {
        let ipc = PlatformIpc::default();
        let user = ipc
            .current_user_id()
            .map_err(|_| "the current user could not be resolved".to_string())?;
        let endpoint = yagura_os::default_endpoint(&user, &namespace);
        let mut client = ipc
            .connect(&endpoint)
            .await
            .map_err(|_| "no daemon could be reached".to_string())?;
        send_hook_request(&mut client, &request)
            .await
            .map_err(|_| "the request could not be sent".to_string())?;
        let answer =
            tokio::time::timeout(DOOR_ANSWER_TIMEOUT, read_one_daemon_message(&mut client))
                .await
                .map_err(|_| "the daemon did not answer in time".to_string())?;
        match answer {
            Some(DaemonMessage::LaunchOverlay { overlay }) => Ok(overlay),
            Some(DaemonMessage::Error { code, .. }) => {
                Err(format!("the daemon made no overlay ({code})"))
            }
            Some(_) => Err("the daemon answered with no overlay".to_string()),
            None => Err("the daemon's answer could not be read".to_string()),
        }
    })
}

/// Sends one request of a hook door on `client`.
async fn send_hook_request(client: &mut ClientConnection, message: &ClientMessage) -> Result<()> {
    client
        .write_all(&frame_encode(&encode_client_message(message)))
        .await
        .context("failed to send the request")?;
    client.flush().await.context("failed to flush the request")
}

/// Runs `--hook <profile> <event>`: the daemon does what the profile's
/// `[hook_events]` says for the event, asking for the values of the hook's stdin
/// it needs. `credentials` name the window the hook runs in.
///
/// Stdin is read to its end whichever way this ends: the reader is let go with
/// no pointers once the exchange is over, and its end is waited for, bounded,
/// before the door prints.
async fn run_hook_event(
    ipc: &PlatformIpc,
    endpoint: &str,
    (profile, event): (&str, &str),
    credentials: Option<WindowCredentials>,
) -> Result<ExitCode> {
    let started = Instant::now();
    let (pointers, values, drained) = read_hook_stdin_on_request();
    let drained = StdinDrain::new(drained);
    let result = match credentials {
        Some(credentials) => {
            exchange_hook_event(
                ipc,
                endpoint,
                (profile, event),
                credentials,
                (pointers, values),
                (started, &drained),
            )
            .await
        }
        None => Err(anyhow::anyhow!(
            "a hook door runs only with its window's credentials"
        )),
    };
    drained.wait(HOOK_STDIN_DRAIN_GRACE);
    result
}

/// The requests of [`run_hook_event`]. Owns the reader's `pointers` sender, so
/// it is dropped, and the reader let go, on every way out.
async fn exchange_hook_event(
    ipc: &PlatformIpc,
    endpoint: &str,
    (profile, event): (&str, &str),
    credentials: WindowCredentials,
    (pointers, values): (std::sync::mpsc::Sender<Vec<String>>, FoundValues),
    (started, drained): (Instant, &StdinDrain),
) -> Result<ExitCode> {
    let WindowCredentials { window_id, token } = credentials;
    let request = |input| ClientMessage::DoorRead {
        window_id: window_id.clone(),
        token: token.clone(),
        door: Door::Hook {
            profile: profile.to_string(),
            name: event.to_string(),
            input,
            reads_text: true,
            reads_path: true,
        },
    };
    let mut client = ipc.connect(endpoint).await.with_context(|| {
        format!("failed to connect to the daemon endpoint {endpoint} for --hook")
    })?;
    send_hook_request(&mut client, &request(None)).await?;
    let mut answer =
        tokio::time::timeout(DOOR_ANSWER_TIMEOUT, read_one_daemon_message(&mut client))
            .await
            .context("the daemon did not answer")?;
    if let Some(DaemonMessage::HookInputWanted { pointers: wanted }) = answer {
        pointers
            .send(wanted.iter().map(|p| p.pointer.clone()).collect())
            .map_err(|_| anyhow::anyhow!("the hook input reader has stopped"))?;
        let found = values.await.context("reading the hook input failed")?;
        let input = wanted
            .iter()
            .zip(found)
            .map(|(wanted, value)| hook_input_value(wanted, value))
            .collect();
        send_hook_request(&mut client, &request(Some(input))).await?;
        answer = tokio::time::timeout(DOOR_ANSWER_TIMEOUT, read_one_daemon_message(&mut client))
            .await
            .context("the daemon did not answer")?;
    }
    finish_door(&mut client, answer, started, drained).await
}

/// What the daemon asked about one pointer, answered from the `value` found
/// there. A session identifier is sent as text (a longer or odd string stays
/// out of the request), and so is a value the profile's `says` names, cut to
/// one line, and the transcript's path, whole or not at all; a compared value
/// is sent only as whether it matched, a missing one as not.
fn hook_input_value(wanted: &HookPointer, value: Option<PointerValue>) -> HookInputValue {
    match (wanted.kind, value) {
        (HookPointerKind::Equals, value) => HookInputValue::Equal(
            value
                .zip(wanted.value.as_ref())
                .is_some_and(|(found, expected)| found.equals(expected)),
        ),
        (_, None) => HookInputValue::Absent,
        (HookPointerKind::Presence, Some(_)) => HookInputValue::Present,
        (HookPointerKind::Session, Some(value)) => value
            .into_text()
            .filter(|text| is_session_id(text))
            .map_or(HookInputValue::Absent, HookInputValue::Session),
        (HookPointerKind::Text, Some(value)) => value
            .into_text()
            .and_then(|text| status_detail_line(&text))
            .map_or(HookInputValue::Absent, HookInputValue::Text),
        (HookPointerKind::Path, Some(value)) => value
            .into_text()
            .filter(|text| TranscriptPath::new(text).is_some())
            .map_or(HookInputValue::Absent, HookInputValue::Path),
    }
}

/// Prints `output` on `stream`. Nothing is printed for an empty text.
fn write_hook_output(stream: DeliveryStream, output: &str) -> Result<()> {
    if output.is_empty() {
        return Ok(());
    }
    match stream {
        DeliveryStream::Stdout => {
            let mut out = std::io::stdout().lock();
            out.write_all(output.as_bytes())?;
            out.flush()?;
        }
        DeliveryStream::Stderr => {
            let mut err = std::io::stderr().lock();
            err.write_all(output.as_bytes())?;
            err.flush()?;
        }
    }
    Ok(())
}

/// Reads the whole of stdin on a thread of its own, so the CLI that wrote it
/// never sees its write fail. The first receiver gets the values at `pointers`
/// (see [`values_at_pointers`]) as soon as they are found; the second gets one
/// value when stdin has ended.
fn read_hook_stdin(
    pointers: Vec<String>,
) -> (
    tokio::sync::oneshot::Receiver<Vec<Option<PointerValue>>>,
    std::sync::mpsc::Receiver<()>,
) {
    let (values, found) = tokio::sync::oneshot::channel();
    let (done, drained) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        let pointers: Vec<&str> = pointers.iter().map(String::as_str).collect();
        let _ = values.send(values_at_pointers(&mut stdin, &pointers));
        let _ = std::io::copy(&mut stdin, &mut std::io::sink());
        let _ = done.send(());
    });
    (found, drained)
}

/// What a stdin reader found at the pointers it was given.
type FoundValues = tokio::sync::oneshot::Receiver<Vec<Option<PointerValue>>>;

/// Like [`read_hook_stdin`], for a door that learns its pointers from the
/// daemon: the reader waits for them on the returned sender. A sender dropped
/// without sending them means there are none, and stdin is read to its end.
fn read_hook_stdin_on_request() -> (
    std::sync::mpsc::Sender<Vec<String>>,
    FoundValues,
    std::sync::mpsc::Receiver<()>,
) {
    let (pointers, wanted) = std::sync::mpsc::channel::<Vec<String>>();
    let (values, found) = tokio::sync::oneshot::channel();
    let (done, drained) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let wanted = wanted.recv().unwrap_or_default();
        let mut stdin = std::io::stdin().lock();
        let wanted: Vec<&str> = wanted.iter().map(String::as_str).collect();
        let _ = values.send(values_at_pointers(&mut stdin, &wanted));
        let _ = std::io::copy(&mut stdin, &mut std::io::sink());
        let _ = done.send(());
    });
    (pointers, found, drained)
}

/// Reads a single length-prefixed frame from `client` and decodes it as a
/// [`DaemonMessage`]. Returns `None` on any I/O or decode failure.
async fn read_one_daemon_message(client: &mut ClientConnection) -> Option<DaemonMessage> {
    let mut len_buf = [0u8; 4];
    client.read_exact(&mut len_buf).await.ok()?;
    let len = u32::from_le_bytes(len_buf) as usize;
    let mut body = vec![0u8; len];
    client.read_exact(&mut body).await.ok()?;
    decode_daemon_message(&body).ok()
}

/// Sets up `tracing` with a file appender under `<state_base>/<namespace>/
/// logs/daemon.log` (`state_base` = [`yagura_os::default_state_base_dir`];
/// Windows: `%LOCALAPPDATA%`, macOS: `HOME/Library/Application Support`,
/// other Unix: `XDG_STATE_HOME` falling back to `HOME/.local/state`). Falls
/// back to stderr if the base directory cannot be resolved or the log file
/// cannot be created, warning once through the stderr subscriber right after
/// it is installed so the fallback is never silent. The level defaults to
/// `info` and can be overridden with the `YAGURA_LOG` environment variable.
///
/// On Unix the log directory and file are narrowed to owner-only
/// (`0700`/`0600`). A directory failure is fatal to the file appender (it
/// falls back to stderr); a file *restriction* failure is not, since the file
/// stays usable, so it is surfaced as a warning through the file-backed
/// subscriber once installed.
fn init_logging(namespace: &yagura_os::InstanceNamespace) {
    match create_log_file(namespace) {
        Ok(opened) => install_file_logging(opened),
        Err(reason) => install_logging(
            tracing_subscriber::fmt::writer::BoxMakeWriter::new(std::io::stderr),
            false,
            Some(format!(
                "{reason}; daemon logs are only visible on stderr for this run"
            )),
        ),
    }
}

/// Logs a client-side command into its instance's log, or nowhere when that
/// log cannot be opened (missing, refused or unopenable): the client creates
/// nothing, and its stderr belongs to the CLI running it as a hook.
fn init_client_logging(namespace: &yagura_os::InstanceNamespace) {
    if let Ok(opened) = open_existing_log_file(namespace) {
        install_file_logging(opened);
    }
}

fn install_file_logging((file, restrict_warning): (std::fs::File, Option<String>)) {
    install_logging(
        tracing_subscriber::fmt::writer::BoxMakeWriter::new(std::sync::Mutex::new(file)),
        true,
        restrict_warning
            .map(|reason| format!("{reason}; the log file may not be owner-restricted")),
    );
}

/// Installs the one subscriber, writing to `writer` (without ANSI colours when
/// `plain`), then emits `warning` through it.
fn install_logging(
    writer: tracing_subscriber::fmt::writer::BoxMakeWriter,
    plain: bool,
    warning: Option<String>,
) {
    use tracing_subscriber::Layer as _;
    use tracing_subscriber::layer::SubscriberExt as _;
    use tracing_subscriber::util::SubscriberInitExt as _;

    let level = std::env::var("YAGURA_LOG")
        .ok()
        .and_then(|value| parse_level(&value))
        .unwrap_or(tracing::Level::INFO);
    let layer = tracing_subscriber::fmt::layer().with_writer(writer);
    let layer = if plain { layer.with_ansi(false) } else { layer };
    let _ = tracing_subscriber::registry()
        .with(layer.with_filter(log_filter(level)))
        .try_init();
    if let Some(warning) = warning {
        tracing::warn!("{warning}");
    }
}

/// The daemon's own targets log at `level`; rmcp is held to `ERROR` whatever
/// `level` is, because its `DEBUG`/`INFO`/`WARN` events carry tool arguments,
/// tool results, notifications and received frames verbatim.
fn log_filter(level: tracing::Level) -> tracing_subscriber::filter::Targets {
    tracing_subscriber::filter::Targets::new()
        .with_default(level)
        .with_target("rmcp", tracing_subscriber::filter::LevelFilter::ERROR)
}

fn parse_level(value: &str) -> Option<tracing::Level> {
    match value.to_ascii_lowercase().as_str() {
        "trace" => Some(tracing::Level::TRACE),
        "debug" => Some(tracing::Level::DEBUG),
        "info" => Some(tracing::Level::INFO),
        "warn" | "warning" => Some(tracing::Level::WARN),
        "error" => Some(tracing::Level::ERROR),
        _ => None,
    }
}

/// The opened log file and an optional restriction-failure reason, or why no
/// log file could be opened.
type LogFileOpen = Result<(std::fs::File, Option<String>), String>;

/// Opens the daemon's log file (see [`init_logging`] for the resolved path),
/// creating its directory when missing.
///
/// Returns the opened file together with an optional restriction-failure
/// reason: unlike a directory or file-open failure (`Err`, fatal --
/// [`init_logging`] falls back to stderr), a failure to narrow the
/// already-open file's permissions still leaves a usable log file, so it is
/// reported as data alongside `Ok` for [`init_logging`] to warn about once
/// its subscriber is installed.
///
/// A symlinked log-directory component makes `secure_owned_dir` return `Err`
/// here, so a pre-planted symlink degrades the daemon to stderr-only logging
/// rather than letting it write into the link's target.
fn create_log_file(namespace: &yagura_os::InstanceNamespace) -> LogFileOpen {
    let (base, dir) = log_place(namespace)?;
    secure_log_dir(&base, &dir)?;
    // `secure_owned_dir` narrows an existing directory but only creates one
    // on Unix, so Windows needs this to reach a first-run log.
    std::fs::create_dir_all(&dir).map_err(|err| {
        format!(
            "failed to create the log directory {}: {err}",
            dir.display()
        )
    })?;
    open_log_in(&dir)
}

/// Opens the log file of an instance whose daemon already made its log
/// directory, as [`create_log_file`] does but never creating that directory:
/// without it the error names no path.
fn open_existing_log_file(namespace: &yagura_os::InstanceNamespace) -> LogFileOpen {
    let (base, dir) = log_place(namespace)?;
    if !dir.is_dir() {
        return Err("the instance has no log directory".to_string());
    }
    secure_log_dir(&base, &dir)?;
    open_log_in(&dir)
}

/// The state base directory and the instance's log directory under it.
fn log_place(namespace: &yagura_os::InstanceNamespace) -> Result<(PathBuf, PathBuf), String> {
    let base = yagura_os::default_state_base_dir()
        .ok_or_else(|| "failed to resolve the log directory".to_string())?;
    let dir = log_dir(&base, namespace);
    Ok((base, dir))
}

fn secure_log_dir(base: &Path, dir: &Path) -> Result<(), String> {
    // Unlike the session database, the log directory has no explicit-path
    // override, so it is narrowed to owner-only unconditionally.
    yagura_os::secure_owned_dir(base, dir).map_err(|reason| {
        format!(
            "failed to prepare the log directory {}: {reason}",
            dir.display()
        )
    })
}

fn open_log_in(dir: &Path) -> LogFileOpen {
    let path = dir.join(LOG_FILE_NAME);
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options
        .open(&path)
        .map_err(|err| format!("failed to open the log file {}: {err}", path.display()))?;

    // Idempotent for a file that predates this restriction: `OpenOptions`'s
    // `mode` only governs the file's permissions at creation time, not for
    // one that already existed.
    let restrict_warning = yagura_os::secure_owned_file(&path).err();
    Ok((file, restrict_warning))
}
