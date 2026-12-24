//! Command-line argument resolution for the `yagura-daemon` binary.
//!
//! Every argument is resolved here by pure functions, leaving `main.rs` with
//! dispatching on the result and filling in [`crate::DaemonConfig`]; the
//! binary's startup sequence cannot be driven from an integration test, but
//! these functions can.
//!
//! One default is *not* decided here: an omitted `--detection` stays `None`
//! so `DaemonConfig::default()` remains the single source of truth for the
//! default definition name.
//!
//! Flags are scoped to one command: `--detection` / `--detection-dir` /
//! `--playbook` / `--profiles-dir` / `--approver-exe` / `--roles`
//! configure the daemon itself and are ignored on the client-side paths -- `--emit-status`,
//! `--deliver-context`, `--deliver-take`, `--deliver-wait`, `--report-session`,
//! `--hook`, `--print-answer`, `--shutdown` and `--installer-step` -- none of which starts a detection engine or an approval gate,
//! just as `--source` qualifies `--emit-status` only. `--install-dir`, `--result`,
//! `--materials` and the three `--*-grace-ms` flags qualify `--installer-step` only.

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use thiserror::Error;
use yagura_os::{InstanceIdError, InstanceNamespace};
use yagura_protocol::{
    CREDENTIALS_FLAG, FOR_INSTANCE_FLAG, ForInstanceArg, WindowStatus, for_instance_arg,
    is_valid_source,
};

use crate::detector::definition::{DetectionNameError, validate_detection_name};
use crate::profile::validate_profile_id;
use crate::profile_hook_events::{HookEffect, is_hook_event_name, parse_window_status};

/// `--source` value used when `--emit-status` is invoked without one.
const DEFAULT_EMIT_STATUS_SOURCE: &str = "cli";

/// Name of the directory holding detection definitions under the config
/// root.
const DETECTION_DIR_NAME: &str = "detection";

/// File name of the role table under the config root.
const ROLES_FILE_NAME: &str = "roles.toml";

/// What the command line asked the daemon binary to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliCommand {
    /// Run the daemon itself.
    Run {
        /// Detection definition selected with `--detection`. `None` means the
        /// flag was omitted and `DaemonConfig::default()` decides.
        detection_name: Option<String>,
        /// Definition directory given with `--detection-dir`, i.e. stage (1)
        /// of [`resolve_detection_dir`].
        detection_dir_arg: Option<PathBuf>,
        /// Playbook path given with `--playbook`, i.e. stage (1) of
        /// [`resolve_playbook`]. `None` leaves the approval gate denying
        /// every destructive operation (fail-closed).
        playbook_arg: Option<PathBuf>,
        /// Launch-profiles directory given with `--profiles-dir`, i.e.
        /// stage (1) of [`resolve_profiles_dir`].
        profiles_dir_arg: Option<PathBuf>,
        /// Approver executable given with `--approver-exe`, verbatim as
        /// typed. `None` leaves approver registration refused for every
        /// connection (fail-closed). Canonicalizing it is `main.rs`'s job,
        /// the same split of duties `--playbook` uses.
        approver_exe_arg: Option<PathBuf>,
        /// Role table path given with `--roles`, i.e. stage (1) of
        /// [`resolve_roles_path`].
        roles_arg: Option<PathBuf>,
    },
    /// Ask an already-running daemon to terminate, returning once its
    /// process has ended (`--shutdown`).
    Shutdown,
    /// Send a single structured-source status event to a running daemon
    /// (`--emit-status`).
    EmitStatus {
        /// The reported status.
        status: WindowStatus,
        /// Reporting source name, defaulting to `"cli"`.
        source: String,
        /// `--skip-if`: see [`CliCommand::skip_if`].
        skip_if: Option<String>,
    },
    /// Print the start-up context of the window the hook runs in
    /// (`--deliver-context`).
    DeliverContext {
        /// `--skip-if`: see [`CliCommand::skip_if`].
        skip_if: Option<String>,
    },
    /// Print the parcels waiting for the window the hook runs in
    /// (`--deliver-take`).
    DeliverTake {
        /// `--skip-if`: see [`CliCommand::skip_if`].
        skip_if: Option<String>,
    },
    /// Wait for a parcel for the window the hook runs in (`--deliver-wait`).
    DeliverWait {
        /// `--skip-if`: see [`CliCommand::skip_if`].
        skip_if: Option<String>,
    },
    /// Tell the daemon the session the CLI's hook input names
    /// (`--report-session`).
    ReportSession {
        /// The JSON pointer (RFC 6901) of the string in the hook's stdin.
        pointer: String,
        /// `--skip-if`: see [`CliCommand::skip_if`].
        skip_if: Option<String>,
    },
    /// Do what the named profile's `[hook_events]` says for one event
    /// (`--hook <profile-id> <Event>`).
    Hook {
        /// The profile that declared the hook.
        profile: String,
        /// The event name, a key of that profile's `[hook_events]`.
        event: String,
    },
    /// Print the launch overlay of the window being launched, made by the
    /// daemon from what the stdin holds (`--launch-overlay`). Not a hook
    /// door: every failure ends it non-zero.
    LaunchOverlay,
    /// Print the answer the window's open left beside its credentials file
    /// for the named hook event (`--print-answer <Event>`), asking no daemon.
    PrintAnswer {
        /// The hook event the answer is for.
        name: String,
    },
    /// Run one step the installer asks of the app before or after it writes
    /// into its install folder (`--installer-step`).
    InstallerStep(InstallerStep),
}

/// What an installer step does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallerStepKind {
    /// Answer whether the uninstaller runs as part of an update (`mode`).
    Mode,
    /// Count what runs from the install folder without stopping any of it
    /// (`survey`).
    Survey,
    /// Stop and move aside what stands in the way of the files (`stop-*`).
    Stop(StopMode),
    /// Copy what unregistering needs out of the app's data (`copy-materials`).
    CopyMaterials,
    /// Take the registrations that point into the removed install folder out
    /// of the CLIs (`unregister`).
    Unregister,
}

/// What the stop steps make room for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopMode {
    /// A first install, or one over a copy that was not uninstalled first.
    Install,
    /// The uninstall that precedes an update.
    Update,
    /// The app is being removed.
    Uninstall,
}

impl InstallerStepKind {
    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "mode" => Self::Mode,
            "survey" => Self::Survey,
            "stop-install" => Self::Stop(StopMode::Install),
            "stop-update" => Self::Stop(StopMode::Update),
            "stop-uninstall" => Self::Stop(StopMode::Uninstall),
            "copy-materials" => Self::CopyMaterials,
            "unregister" => Self::Unregister,
            _ => return None,
        })
    }
}

/// One `--installer-step` command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallerStep {
    /// What the step does.
    pub kind: InstallerStepKind,
    /// The folder the installer writes into (`--install-dir`).
    pub install_dir: PathBuf,
    /// The file the step writes what it found to (`--result`).
    pub result_file: PathBuf,
    /// The folder `copy-materials` writes to and `unregister` reads from
    /// (`--materials`).
    pub materials: Option<PathBuf>,
    /// How long the processes that run the daemon's file may take to end after
    /// they are ended, in milliseconds (`--daemon-grace-ms`). An upper bound:
    /// the wait is for the end itself.
    pub daemon_grace_ms: Option<u64>,
    /// How long the processes of the windows may take to end after they are
    /// ended (`--holder-grace-ms`). An upper bound.
    pub holder_grace_ms: Option<u64>,
    /// How long the relays may take to end after they are ended
    /// (`--image-grace-ms`). An upper bound.
    pub image_grace_ms: Option<u64>,
}

impl CliCommand {
    /// The JSON pointer (RFC 6901) given with `--skip-if` to a hook door: when
    /// the hook's stdin has a value there, the hook is a subagent's, and the
    /// door does only what [`HookEffect::applies_to`] a subagent's hook. The
    /// pointer is profile data, so the daemon names no CLI's field.
    #[must_use]
    pub fn skip_if(&self) -> Option<&str> {
        match self {
            Self::EmitStatus { skip_if, .. }
            | Self::DeliverContext { skip_if }
            | Self::DeliverTake { skip_if }
            | Self::DeliverWait { skip_if }
            | Self::ReportSession { skip_if, .. } => skip_if.as_deref(),
            // The pointer of a `--hook` door is profile data, never an argument.
            Self::Run { .. }
            | Self::Shutdown
            | Self::Hook { .. }
            | Self::LaunchOverlay
            | Self::PrintAnswer { .. }
            | Self::InstallerStep(_) => None,
        }
    }

    /// What a hook door that names its doing does to its window; `None` for a
    /// command that is no such door.
    #[must_use]
    pub fn effect(&self) -> Option<HookEffect> {
        match self {
            Self::EmitStatus { status, .. } => Some(HookEffect::Status(*status)),
            Self::DeliverContext { .. } | Self::DeliverTake { .. } | Self::DeliverWait { .. } => {
                Some(HookEffect::Deliver)
            }
            Self::ReportSession { .. } => Some(HookEffect::Session),
            Self::Run { .. }
            | Self::Shutdown
            | Self::Hook { .. }
            | Self::LaunchOverlay
            | Self::PrintAnswer { .. }
            | Self::InstallerStep(_) => None,
        }
    }
}

/// Whether `args` name a hook door (`--emit-status`, `--deliver-*`,
/// `--report-session`, `--hook`, `--print-answer`). Decided on the raw arguments, before
/// [`parse_args`], so that a hook outside a window stays silent even when a copy
/// of the binary older than the hook file does not know one of its other
/// arguments.
#[must_use]
pub fn names_hook_door(args: &[String]) -> bool {
    args.iter().any(|arg| {
        matches!(
            arg.as_str(),
            "--emit-status"
                | "--deliver-context"
                | "--deliver-take"
                | "--deliver-wait"
                | "--report-session"
                | "--hook"
                | "--print-answer"
        )
    })
}

/// The most a hook waits for the rest of its stdin to be read, before it prints
/// inside a window and in place of an answer outside one. Bounds a CLI that
/// leaves stdin open.
pub const HOOK_STDIN_DRAIN_GRACE: Duration = Duration::from_secs(2);

/// What a door keeps out of the time its CLI gives the hook for printing,
/// saying so, and ending. A door with less than this left prints nothing.
///
/// A CLI cuts a hook off at its time, and a door adds its own start-up before
/// it takes the time and the notice and exit after the print, so it keeps more
/// than a CLI was measured to need, and still leaves a hook given one second
/// (the least a profile gives) half a second.
pub const HOOK_DOOR_MARGIN: Duration = Duration::from_millis(500);

/// How long a door answered with a delivery waits for the rest of its stdin,
/// `elapsed` after it started, when the daemon names `hook_timeout_sec`: never
/// into its [`HOOK_DOOR_MARGIN`], and never past [`HOOK_STDIN_DRAIN_GRACE`].
#[must_use]
pub fn door_drain_wait(hook_timeout_sec: Option<u64>, elapsed: Duration) -> Duration {
    door_time_left(hook_timeout_sec, elapsed).map_or(HOOK_STDIN_DRAIN_GRACE, |left| {
        left.saturating_sub(HOOK_DOOR_MARGIN)
            .min(HOOK_STDIN_DRAIN_GRACE)
    })
}

/// Whether a door answered with a delivery prints it, `elapsed` after it
/// started, when the daemon names `hook_timeout_sec`: only with at least
/// [`HOOK_DOOR_MARGIN`] left of the time its CLI gives the hook, and always
/// when the daemon names no time.
#[must_use]
pub fn door_prints(hook_timeout_sec: Option<u64>, elapsed: Duration) -> bool {
    door_time_left(hook_timeout_sec, elapsed).is_none_or(|left| left >= HOOK_DOOR_MARGIN)
}

/// What is left, `elapsed` after a door started, of the time its CLI gives the
/// hook; `None` when the daemon names no time, which the door does not measure.
fn door_time_left(hook_timeout_sec: Option<u64>, elapsed: Duration) -> Option<Duration> {
    hook_timeout_sec.map(|seconds| Duration::from_secs(seconds).saturating_sub(elapsed))
}

/// The flag of the installer's step command ([`CliCommand::InstallerStep`]).
pub const INSTALLER_STEP_FLAG: &str = "--installer-step";

/// The flag of the overlay door ([`CliCommand::LaunchOverlay`]).
pub const LAUNCH_OVERLAY_FLAG: &str = "--launch-overlay";

/// Whether `args` name the overlay door. Decided on the raw arguments, before
/// [`parse_args`], so that its every failure, an unreadable argument too, is
/// one a launch statement can tell from an overlay.
#[must_use]
pub fn names_overlay_door(args: &[String]) -> bool {
    args.iter().any(|arg| arg == LAUNCH_OVERLAY_FLAG)
}

/// Whether a hook door's single `--for-instance` names a registration other
/// than the one `instance_id` (the window's `YAGURA_INSTANCE`) registers under,
/// following [`yagura_os::bridge_server_name`]. Every instance's registered
/// hook runs in every session of the CLI, so this is decided on the raw
/// arguments, before [`parse_args`]: a copy of the binary older than the hook
/// file stays silent in another instance's window. A `YAGURA_INSTANCE` that
/// names no valid instance matches nothing. A missing, repeated or invalid
/// value is not decided here, so that [`parse_args`] rejects it.
#[must_use]
pub fn names_another_instance(args: &[String], instance_id: Option<OsString>) -> bool {
    let ForInstanceArg::Named(named) = for_instance_arg(args) else {
        return false;
    };
    if !yagura_os::is_bridge_server(named) {
        return false;
    }
    !resolve_instance_id(instance_id)
        .is_ok_and(|own| yagura_os::bridge_server_name(own.id()) == named)
}

/// Why a command line was rejected.
///
/// Every rejection is fail-loud: no value is silently dropped, clamped or
/// guessed at.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CliError {
    /// An argument that is not part of the daemon's command line.
    #[error("unknown argument: {0}")]
    UnknownArgument(String),
    /// A flag that takes a value was given as the last argument.
    #[error("missing value for {flag}")]
    MissingValue {
        /// The flag whose value is missing.
        flag: String,
    },
    /// A flag's value failed validation.
    #[error("invalid value for {flag}: {value:?}")]
    InvalidValue {
        /// The flag that carried the rejected value.
        flag: String,
        /// The rejected value.
        value: String,
    },
    /// `--detection` was given a name no definition can have.
    #[error("invalid value for --detection: {value:?}: {reason}")]
    InvalidDetectionName {
        /// The rejected name.
        value: String,
        /// The rule it breaks.
        reason: DetectionNameError,
    },
    /// A flag that may be given only once was repeated.
    #[error("{0} may be given only once")]
    RepeatedArgument(String),
    /// Two mutually exclusive commands were requested at once.
    #[error(
        "only one of --shutdown, --emit-status, --deliver-context, --deliver-take, \
         --deliver-wait, --report-session, --hook, --print-answer and --installer-step may be given"
    )]
    ConflictingCommands,
}

impl CliError {
    /// The rejection described without any argument value, for a log that must
    /// not hold what a hook was given: only a flag's name (an argument that is
    /// not a flag is not named at all).
    #[must_use]
    pub fn without_values(&self) -> String {
        match self {
            Self::UnknownArgument(arg) if arg.starts_with("--") => {
                let flag = arg.split('=').next().unwrap_or(arg);
                format!("unknown argument {flag}")
            }
            Self::UnknownArgument(_) => "unknown argument".to_string(),
            Self::MissingValue { flag } => format!("missing value for {flag}"),
            Self::InvalidValue { flag, .. } => format!("invalid value for {flag}"),
            Self::InvalidDetectionName { .. } => "invalid value for --detection".to_string(),
            Self::RepeatedArgument(flag) => format!("{flag} repeated"),
            Self::ConflictingCommands => "conflicting commands".to_string(),
        }
    }
}

/// Resolves `args` (the command line *without* the program name) into the
/// single command the binary should perform.
///
/// Values are validated at parse time against the same rules the receiving
/// side enforces -- [`validate_detection_name`] for `--detection`,
/// [`is_valid_source`] for `--source` -- so an invalid command line never reaches the
/// daemon. When a flag is repeated, the last occurrence wins, except
/// `--for-instance` and `--credentials`, which are read only when given once.
///
/// # Errors
///
/// Returns [`CliError`] for an unknown argument, a flag missing its value, a
/// value that fails validation, a repeated `--for-instance` or `--credentials`, two of the
/// client-side commands combined, or anything beside `--launch-overlay`.
pub fn parse_args(args: &[String]) -> Result<CliCommand, CliError> {
    // The overlay door reads everything it needs from the window's
    // environment and its stdin.
    if names_overlay_door(args) {
        return match args.iter().find(|arg| *arg != LAUNCH_OVERLAY_FLAG) {
            None if args.len() == 1 => Ok(CliCommand::LaunchOverlay),
            None => Err(CliError::RepeatedArgument(LAUNCH_OVERLAY_FLAG.to_string())),
            Some(other) => Err(CliError::UnknownArgument(other.clone())),
        };
    }
    let mut shutdown = false;
    let mut emit_status: Option<WindowStatus> = None;
    let mut source: Option<String> = None;
    let mut hook_door: Option<CliCommand> = None;
    let mut skip_if: Option<String> = None;
    let mut for_instance = false;
    let mut credentials = false;
    let mut detection_name: Option<String> = None;
    let mut detection_dir_arg: Option<PathBuf> = None;
    let mut playbook_arg: Option<PathBuf> = None;
    let mut profiles_dir_arg: Option<PathBuf> = None;
    let mut approver_exe_arg: Option<PathBuf> = None;
    let mut roles_arg: Option<PathBuf> = None;
    let mut installer_step: Option<InstallerStepKind> = None;
    let mut install_dir_arg: Option<PathBuf> = None;
    let mut result_arg: Option<PathBuf> = None;
    let mut materials_arg: Option<PathBuf> = None;
    // `--daemon-grace-ms`, `--holder-grace-ms`, `--image-grace-ms`, in this order.
    let mut grace_args: [Option<u64>; 3] = [None; 3];

    let mut remaining = args.iter();
    while let Some(arg) = remaining.next() {
        match arg.as_str() {
            "--shutdown" => shutdown = true,
            "--emit-status" => {
                let value = next_value(&mut remaining, "--emit-status")?;
                emit_status = Some(
                    parse_window_status(value).ok_or_else(|| invalid("--emit-status", value))?,
                );
            }
            "--hook" => {
                let profile = next_value(&mut remaining, "--hook")?;
                if !validate_profile_id(profile) {
                    return Err(invalid("--hook", profile));
                }
                let event = next_value(&mut remaining, "--hook")?;
                if !is_hook_event_name(event) {
                    return Err(invalid("--hook", event));
                }
                set_hook_door(
                    &mut hook_door,
                    CliCommand::Hook {
                        profile: profile.clone(),
                        event: event.clone(),
                    },
                )?;
            }
            "--print-answer" => {
                let name = next_value(&mut remaining, "--print-answer")?;
                // The name becomes part of a file name beside the credentials.
                if !is_hook_event_name(name) {
                    return Err(invalid("--print-answer", name));
                }
                set_hook_door(
                    &mut hook_door,
                    CliCommand::PrintAnswer { name: name.clone() },
                )?;
            }
            "--deliver-context" => {
                set_hook_door(&mut hook_door, CliCommand::DeliverContext { skip_if: None })?
            }
            "--deliver-take" => {
                set_hook_door(&mut hook_door, CliCommand::DeliverTake { skip_if: None })?;
            }
            "--deliver-wait" => {
                set_hook_door(&mut hook_door, CliCommand::DeliverWait { skip_if: None })?;
            }
            "--report-session" => {
                let value = next_value(&mut remaining, "--report-session")?;
                if !value.starts_with('/') {
                    return Err(invalid("--report-session", value));
                }
                set_hook_door(
                    &mut hook_door,
                    CliCommand::ReportSession {
                        pointer: value.clone(),
                        skip_if: None,
                    },
                )?;
            }
            "--skip-if" => {
                let value = next_value(&mut remaining, "--skip-if")?;
                if !value.starts_with('/') {
                    return Err(invalid("--skip-if", value));
                }
                skip_if = Some(value.clone());
            }
            // Already matched against the window by `names_another_instance`, so
            // only validated here.
            FOR_INSTANCE_FLAG => {
                let value = next_value(&mut remaining, FOR_INSTANCE_FLAG)?;
                if for_instance {
                    return Err(CliError::RepeatedArgument(FOR_INSTANCE_FLAG.to_string()));
                }
                if !yagura_os::is_bridge_server(value) {
                    return Err(invalid(FOR_INSTANCE_FLAG, value));
                }
                for_instance = true;
            }
            // Read from the raw arguments by `yagura_protocol::credentials_path_arg`,
            // so only validated here.
            CREDENTIALS_FLAG => {
                next_path(&mut remaining, CREDENTIALS_FLAG)?;
                if credentials {
                    return Err(CliError::RepeatedArgument(CREDENTIALS_FLAG.to_string()));
                }
                credentials = true;
            }
            "--source" => {
                let value = next_value(&mut remaining, "--source")?;
                if !is_valid_source(value) {
                    return Err(invalid("--source", value));
                }
                source = Some(value.clone());
            }
            "--detection" => {
                let value = next_value(&mut remaining, "--detection")?;
                validate_detection_name(value).map_err(|reason| {
                    CliError::InvalidDetectionName {
                        value: value.clone(),
                        reason,
                    }
                })?;
                detection_name = Some(value.clone());
            }
            "--detection-dir" => {
                detection_dir_arg = Some(next_path(&mut remaining, "--detection-dir")?);
            }
            "--playbook" => playbook_arg = Some(next_path(&mut remaining, "--playbook")?),
            "--profiles-dir" => {
                profiles_dir_arg = Some(next_path(&mut remaining, "--profiles-dir")?);
            }
            "--approver-exe" => {
                approver_exe_arg = Some(next_path(&mut remaining, "--approver-exe")?);
            }
            "--roles" => roles_arg = Some(next_path(&mut remaining, "--roles")?),
            INSTALLER_STEP_FLAG => {
                let name = next_value(&mut remaining, INSTALLER_STEP_FLAG)?;
                if installer_step.is_some() {
                    return Err(CliError::RepeatedArgument(INSTALLER_STEP_FLAG.to_string()));
                }
                installer_step = Some(
                    InstallerStepKind::from_name(name)
                        .ok_or_else(|| invalid(INSTALLER_STEP_FLAG, name))?,
                );
            }
            "--install-dir" => install_dir_arg = Some(next_path(&mut remaining, "--install-dir")?),
            "--result" => result_arg = Some(next_path(&mut remaining, "--result")?),
            "--materials" => materials_arg = Some(next_path(&mut remaining, "--materials")?),
            flag @ ("--daemon-grace-ms" | "--holder-grace-ms" | "--image-grace-ms") => {
                let value = next_value(&mut remaining, flag)?;
                let milliseconds = value.parse::<u64>().map_err(|_| invalid(flag, value))?;
                let slot = match flag {
                    "--daemon-grace-ms" => 0,
                    "--holder-grace-ms" => 1,
                    _ => 2,
                };
                grace_args[slot] = Some(milliseconds);
            }
            other => return Err(CliError::UnknownArgument(other.to_string())),
        }
    }

    let requested = usize::from(shutdown)
        + usize::from(emit_status.is_some())
        + usize::from(hook_door.is_some())
        + usize::from(installer_step.is_some());
    if requested > 1 {
        return Err(CliError::ConflictingCommands);
    }
    if let Some(kind) = installer_step {
        let missing = |flag: &str| CliError::MissingValue {
            flag: flag.to_string(),
        };
        let [daemon_grace_ms, holder_grace_ms, image_grace_ms] = grace_args;
        return Ok(CliCommand::InstallerStep(InstallerStep {
            kind,
            install_dir: install_dir_arg.ok_or_else(|| missing("--install-dir"))?,
            result_file: result_arg.ok_or_else(|| missing("--result"))?,
            materials: materials_arg,
            daemon_grace_ms,
            holder_grace_ms,
            image_grace_ms,
        }));
    }
    // These flags qualify a step and mean nothing beside any other command.
    if let Some(flag) = [
        ("--install-dir", install_dir_arg.is_some()),
        ("--result", result_arg.is_some()),
        ("--materials", materials_arg.is_some()),
        ("--daemon-grace-ms", grace_args[0].is_some()),
        ("--holder-grace-ms", grace_args[1].is_some()),
        ("--image-grace-ms", grace_args[2].is_some()),
    ]
    .into_iter()
    .find_map(|(flag, given)| given.then_some(flag))
    {
        return Err(CliError::UnknownArgument(flag.to_string()));
    }
    if let Some(door) = hook_door {
        // The pointers of a `--hook` door come from its profile alone; the
        // answer door asks the daemon nothing a pointer could narrow.
        if matches!(
            door,
            CliCommand::Hook { .. } | CliCommand::PrintAnswer { .. }
        ) && skip_if.is_some()
        {
            return Err(CliError::UnknownArgument("--skip-if".to_string()));
        }
        return Ok(with_skip_if(door, skip_if));
    }
    if emit_status.is_none() {
        if skip_if.is_some() {
            return Err(CliError::UnknownArgument("--skip-if".to_string()));
        }
        if for_instance {
            return Err(CliError::UnknownArgument(FOR_INSTANCE_FLAG.to_string()));
        }
        if credentials {
            return Err(CliError::UnknownArgument(CREDENTIALS_FLAG.to_string()));
        }
    }
    match (shutdown, emit_status) {
        (true, _) => Ok(CliCommand::Shutdown),
        (false, Some(status)) => Ok(CliCommand::EmitStatus {
            status,
            source: source.unwrap_or_else(|| DEFAULT_EMIT_STATUS_SOURCE.to_string()),
            skip_if,
        }),
        (false, None) => Ok(CliCommand::Run {
            detection_name,
            detection_dir_arg,
            playbook_arg,
            profiles_dir_arg,
            approver_exe_arg,
            roles_arg,
        }),
    }
}

/// `door` with the `--skip-if` pointer the command line carried.
fn with_skip_if(door: CliCommand, pointer: Option<String>) -> CliCommand {
    match door {
        CliCommand::DeliverContext { .. } => CliCommand::DeliverContext { skip_if: pointer },
        CliCommand::DeliverTake { .. } => CliCommand::DeliverTake { skip_if: pointer },
        CliCommand::DeliverWait { .. } => CliCommand::DeliverWait { skip_if: pointer },
        CliCommand::ReportSession {
            pointer: session, ..
        } => CliCommand::ReportSession {
            pointer: session,
            skip_if: pointer,
        },
        other => other,
    }
}

/// Records `command` as the hook door asked for. Repeating one door keeps the
/// last occurrence; two different doors conflict.
fn set_hook_door(slot: &mut Option<CliCommand>, command: CliCommand) -> Result<(), CliError> {
    if let Some(existing) = slot
        && std::mem::discriminant(existing) != std::mem::discriminant(&command)
    {
        return Err(CliError::ConflictingCommands);
    }
    *slot = Some(command);
    Ok(())
}

/// Where the directory layer of the detection definitions came from.
///
/// The two directory-carrying variants differ in what they imply for the
/// bundled definitions: a directory the user pointed at answers alone, while
/// one merely found under the config root is overlaid on the bundled
/// definitions ([`crate::detector::layers::DetectionLayers`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DetectionDirResolution {
    /// Given by `--detection-dir` or a non-empty `YAGURA_DETECTION_DIR`.
    Explicit(PathBuf),
    /// The `detection` directory under the config root, adopted because it
    /// exists.
    ConfigRoot(PathBuf),
    /// No directory layer at all.
    Unresolved,
}

/// Resolves the directory detection definitions are loaded from, in this
/// order: (1) `--detection-dir`, (2) the `YAGURA_DETECTION_DIR` environment
/// variable (an empty value counts as unset), (3) the `detection` directory
/// under `namespace`'s config root (the same layout `seed_config_file` seeds
/// the default playbook into) -- adopted only when it already exists as a
/// directory, empty or not.
///
/// Stage (1)/(2) is never second-guessed: a directory that does not exist is
/// still what that stage returns, and whether it carries the requested
/// definition is decided at load time. There is no executable-adjacent or
/// ancestor search, so nothing outside the two places above can become the
/// directory layer.
///
/// [`DetectionDirResolution::Unresolved`] leaves the bundled definitions as
/// the only source, which keeps a daemon with no configuration of its own
/// detecting rather than pinned to `Unknown`.
///
/// The caller supplies all three path inputs, so this function reads the
/// environment itself nowhere and the filesystem only for stage (3)'s
/// existence check.
#[must_use]
pub fn resolve_detection_dir(
    arg: Option<PathBuf>,
    env: Option<OsString>,
    config_base: Option<PathBuf>,
    namespace: &InstanceNamespace,
) -> DetectionDirResolution {
    if let Some(arg) = arg {
        return DetectionDirResolution::Explicit(arg);
    }
    if let Some(env) = env.filter(|value| !value.is_empty()) {
        return DetectionDirResolution::Explicit(PathBuf::from(env));
    }
    let Some(base) = config_base else {
        return DetectionDirResolution::Unresolved;
    };
    let candidate = yagura_os::instance_dir(&base, namespace).join(DETECTION_DIR_NAME);
    if candidate.is_dir() {
        DetectionDirResolution::ConfigRoot(candidate)
    } else {
        DetectionDirResolution::Unresolved
    }
}

/// Resolves the playbook path: (1) `--playbook`, (2) the `YAGURA_PLAYBOOK`
/// environment variable.
///
/// `None` means no playbook was configured, which is what keeps the approval
/// gate denying every destructive operation (fail-closed). An empty
/// environment value counts as unset, so exporting `YAGURA_PLAYBOOK=` does
/// not turn into a load failure for the path `""`.
///
/// The caller supplies both inputs, so this function does not read the
/// environment itself.
#[must_use]
pub fn resolve_playbook(arg: Option<PathBuf>, env: Option<std::ffi::OsString>) -> Option<PathBuf> {
    arg.or_else(|| env.filter(|value| !value.is_empty()).map(PathBuf::from))
}

/// Where the launch-profile directory was found, which decides whether the
/// profiles shipped with this build are laid under it: a directory given
/// explicitly answers alone, the config root's is laid over the shipped ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfilesDirResolution {
    /// Given by `--profiles-dir` or a non-empty `YAGURA_PROFILES_DIR`.
    Explicit(PathBuf),
    /// The `profiles` directory under the config root, whether or not it
    /// exists yet: a user's first change creates it.
    ConfigRoot(PathBuf),
    /// No config root could be resolved: the shipped profiles alone.
    Unresolved,
}

/// Resolves the launch-profile directory, in this order: (1)
/// `--profiles-dir`, (2) the `YAGURA_PROFILES_DIR` environment variable (an
/// empty value counts as unset), (3) the `profiles` directory under
/// `namespace`'s config root.
///
/// As in [`resolve_detection_dir`], an explicit stage (1)/(2) answer is
/// never second-guessed: a directory that does not exist, or a path that is
/// a file, is still what that stage returns, and the mismatch is left for
/// `crate::profile::list_profiles` to report as a warning.
///
/// The caller supplies all three path inputs, so this function reads
/// neither the environment nor the filesystem.
#[must_use]
pub fn resolve_profiles_dir(
    arg: Option<PathBuf>,
    env: Option<std::ffi::OsString>,
    config_base: Option<PathBuf>,
    namespace: &InstanceNamespace,
) -> ProfilesDirResolution {
    if let Some(arg) = arg {
        return ProfilesDirResolution::Explicit(arg);
    }
    if let Some(env) = env.filter(|value| !value.is_empty()) {
        return ProfilesDirResolution::Explicit(PathBuf::from(env));
    }
    match config_base {
        Some(base) => ProfilesDirResolution::ConfigRoot(
            yagura_os::instance_dir(&base, namespace).join("profiles"),
        ),
        None => ProfilesDirResolution::Unresolved,
    }
}

/// Resolves the role table path: (1) `--roles`, (2) the `YAGURA_ROLES`
/// environment variable (an empty value counts as unset), (3) the
/// `roles.toml` file under `namespace`'s config root -- the same layout
/// `seed_config_file` seeds the default playbook into.
///
/// Unlike [`resolve_detection_dir`], stage (3) is returned whether or not
/// `roles.toml` already exists on disk: the caller may be about to create it.
///
/// The caller supplies all three path inputs, so this function reads
/// neither the environment nor the filesystem.
#[must_use]
pub fn resolve_roles_path(
    arg: Option<PathBuf>,
    env: Option<OsString>,
    config_base: Option<PathBuf>,
    namespace: &InstanceNamespace,
) -> Option<PathBuf> {
    resolve_config_file(arg, env, config_base, namespace, ROLES_FILE_NAME)
}

/// The flag, then a non-empty environment value, then `file_name` under the
/// config root.
fn resolve_config_file(
    arg: Option<PathBuf>,
    env: Option<OsString>,
    config_base: Option<PathBuf>,
    namespace: &InstanceNamespace,
    file_name: &str,
) -> Option<PathBuf> {
    if let Some(arg) = arg {
        return Some(arg);
    }
    if let Some(env) = env.filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(env));
    }
    Some(yagura_os::instance_dir(&config_base?, namespace).join(file_name))
}

fn next_value<'a>(
    remaining: &mut std::slice::Iter<'a, String>,
    flag: &str,
) -> Result<&'a String, CliError> {
    remaining.next().ok_or_else(|| CliError::MissingValue {
        flag: flag.to_string(),
    })
}

/// The value of a path-taking flag; an empty value is rejected rather than
/// read as the current directory.
fn next_path(
    remaining: &mut std::slice::Iter<'_, String>,
    flag: &str,
) -> Result<PathBuf, CliError> {
    let value = next_value(remaining, flag)?;
    if value.is_empty() {
        return Err(invalid(flag, value));
    }
    Ok(PathBuf::from(value))
}

fn invalid(flag: &str, value: &str) -> CliError {
    CliError::InvalidValue {
        flag: flag.to_string(),
        value: value.to_string(),
    }
}

/// Resolves `YAGURA_INSTANCE` into the [`InstanceNamespace`] every command -- `Run`,
/// `--shutdown`, `--emit-status` -- must have before anything namespace-derived (the
/// endpoint name, the log directory) can be decided.
///
/// Deliberately asymmetric with [`resolve_playbook`], which treats an empty environment
/// value as unset: an empty `YAGURA_INSTANCE` must not round silently to the default
/// instance. This function holds no rule of its own -- it
/// forwards straight to `yagura_os::resolve_instance_from`, which is what closes that class
/// (an empty string fails validation there rather than being special-cased here).
///
/// # Errors
///
/// Returns [`InstanceIdError`] for a rejected identifier.
pub fn resolve_instance_id(
    instance_id: Option<OsString>,
) -> Result<InstanceNamespace, InstanceIdError> {
    yagura_os::resolve_instance_from(instance_id.as_deref())
}
