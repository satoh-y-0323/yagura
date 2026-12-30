#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Integration test: how the daemon is started and where it keeps its files.
//!
//! The session store and the user's configuration live under the user's own base
//! directories; one daemon serves an instance and `--shutdown` stops it; windows are
//! handed the MCP bridge installed beside the daemon; on Windows a daemon refuses to open
//! windows beside a bundled pseudoconsole that is not the pinned build, and the GUI's
//! detached start reports truthfully whether the daemon left the caller's job.

use crate::common;
use crate::common::bins::{env_probe_path, install_window_runtime};

use std::io::Read as _;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::Duration;

use common::real_daemon::{RunningDaemon, Sandbox, daemon_bin, shell_path, wait_for_end};
use yagura_os::{IpcTransport, PeerAuth, PlatformIpc};
use yagura_protocol::{ClientMessage, DaemonMessage, MCP_BRIDGE_ENV};
use yagura_test_support::HANG_GUARD;
use yagura_test_support::ipc::{ReadOutcome, read_daemon_frame};
use yagura_test_support::paths::{
    redirect_base_dirs, redirect_temp_dir, strip_extended_length_prefix,
};
use yagura_test_support::process::install_exe;
use yagura_test_support::window_env::scrub;

#[cfg(windows)]
const HOST: &str = "OpenConsole.exe";

/// A copy of the built daemon in a folder of its own, beside the holder and, on Windows,
/// the pseudoconsole pair, without which it opens no window.
fn install_copy(sandbox: &Sandbox) -> PathBuf {
    let dir = sandbox.tree.make_dir("install");
    install_window_runtime(&dir);
    let bin = dir.join(format!("yagura-daemon{}", std::env::consts::EXE_SUFFIX));
    install_exe(&daemon_bin(), &bin);
    bin
}

/// Waits for `child` to exit on its own; one still running after [`HANG_GUARD`] is killed
/// and fails the test.
async fn wait_for_exit(child: &mut Child, sandbox: &Sandbox) -> ExitStatus {
    let deadline = tokio::time::Instant::now() + HANG_GUARD;
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        if tokio::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!(
                "the process was still running after {HANG_GUARD:?}; daemon log:\n{}",
                sandbox.daemon_log()
            );
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// What `env_probe` reported for `name` once its whole report has arrived: `Some(None)`
/// when unset. Line breaks are dropped first, since a long value wraps.
fn reported_var(output: &str, name: &str) -> Option<Option<String>> {
    let flat: String = output
        .chars()
        .filter(|c| !matches!(c, '\r' | '\n'))
        .collect();
    let marker = format!("<<{name}");
    let rest = &flat[flat.rfind(&marker)? + marker.len()..];
    if rest.starts_with(" unset>>") {
        return Some(None);
    }
    let value = rest.strip_prefix('=')?;
    value.find(">>").map(|end| Some(value[..end].to_string()))
}

#[tokio::test]
async fn the_session_store_is_kept_under_the_users_data_directory() {
    let sandbox = Sandbox::new("launch-data-root");
    let _daemon = sandbox.start().await;
    let store = sandbox.data_root().join("yagura.db");

    let deadline = tokio::time::Instant::now() + HANG_GUARD;
    while !store.is_file() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the daemon never created its session store at {}; daemon log:\n{}",
            store.display(),
            sandbox.daemon_log()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test]
async fn profiles_are_read_from_the_users_config_directory() {
    let sandbox = Sandbox::new("launch-config-root");
    let profiles = sandbox.config_root().join("profiles");
    std::fs::create_dir_all(&profiles).unwrap();
    let probe = env_probe_path();
    common::write_profile(
        &profiles,
        "config-root-probe",
        &format!(
            "schema = 1\ndisplay_name = \"config-root-probe\"\n\n[command]\ndefault = ['{}', 'PATH']\n",
            probe.to_str().expect("env_probe path must be UTF-8")
        ),
    );
    let mut daemon = sandbox.start_on_config_root().await;

    daemon
        .open_profile_window(&sandbox, "config-root-probe")
        .await;
}

/// The windows the daemon lists, as `(window_id, cwd)` pairs.
async fn listed_windows(daemon: &mut RunningDaemon) -> Vec<(String, String)> {
    common::send(&mut daemon.client, &ClientMessage::ListWindows).await;
    match common::read_response(&mut daemon.client).await {
        DaemonMessage::WindowList { windows } => windows
            .into_iter()
            .map(|window| (window.window_id, window.cwd))
            .collect(),
        other => panic!("expected window_list, got {other:?}"),
    }
}

#[tokio::test]
async fn the_daemon_starts_with_no_window() {
    let sandbox = Sandbox::new("launch-no-window");
    let mut daemon = sandbox.start().await;

    let windows = listed_windows(&mut daemon).await;

    assert!(
        windows.is_empty(),
        "a freshly started daemon must hold no window, got {windows:?}"
    );
}

#[tokio::test]
async fn a_status_event_without_a_window_id_is_rejected() {
    let sandbox = Sandbox::new("launch-status-no-window-id");
    let mut daemon = sandbox.start().await;

    common::send(
        &mut daemon.client,
        &ClientMessage::StatusEvent {
            source: "cli".to_string(),
            status: yagura_protocol::WindowStatus::Running,
            window_id: None,
            token: "0123456789abcdef0123456789abcdef".to_string(),
        },
    )
    .await;

    match common::read_response(&mut daemon.client).await {
        DaemonMessage::Error { code, .. } => assert_eq!(code, "invalid_argument"),
        other => panic!("expected error(invalid_argument), got {other:?}"),
    }
}

#[tokio::test]
async fn a_window_opened_without_a_cwd_starts_in_the_home_directory() {
    let sandbox = Sandbox::new("launch-home-cwd");
    let home = sandbox.tree.make_dir("home");
    let home_str = home.to_str().expect("the sandbox home must be UTF-8");
    // The sandbox starts the daemon from a terminal (`TERM` set), and the test runner's own
    // current directory is not the home: neither may decide where the window starts.
    let mut daemon = sandbox.start_from(&[("USERPROFILE", home_str)]).await;

    common::send(
        &mut daemon.client,
        &ClientMessage::OpenWindow {
            command: vec![shell_path().to_str().unwrap().to_string()],
            cwd: None,
            name: None,
            vendor: None,
            detection: None,
            on_name_taken: Default::default(),
        },
    )
    .await;
    let window_id = match common::read_response(&mut daemon.client).await {
        DaemonMessage::WindowOpened { window_id, .. } => window_id,
        other => panic!(
            "expected window_opened, got {other:?}; daemon log:\n{}",
            sandbox.daemon_log()
        ),
    };

    let windows = listed_windows(&mut daemon).await;
    let (_, cwd) = windows
        .iter()
        .find(|(id, _)| *id == window_id)
        .expect("the opened window must be listed");
    let expected = strip_extended_length_prefix(&home.canonicalize().unwrap());
    let actual = strip_extended_length_prefix(&std::path::Path::new(cwd).canonicalize().unwrap());
    let same = if cfg!(windows) {
        actual
            .to_string_lossy()
            .eq_ignore_ascii_case(&expected.to_string_lossy())
    } else {
        actual == expected
    };
    assert!(
        same,
        "the window must start in the home directory {}, but its cwd is {cwd}",
        expected.display()
    );
}

#[tokio::test]
async fn a_second_daemon_for_a_served_instance_exits_as_a_success_and_the_first_keeps_serving() {
    let sandbox = Sandbox::new("launch-second");
    let mut first = sandbox.start().await;

    let mut second = sandbox.spawn_bin(&daemon_bin());
    let status = wait_for_exit(&mut second, &sandbox).await;

    assert!(
        status.success(),
        "a daemon whose instance already answers must leave it to that daemon, got \
         {status:?}; daemon log:\n{}",
        sandbox.daemon_log()
    );
    common::send(&mut first.client, &ClientMessage::Ping).await;
    let reply = common::read_response(&mut first.client).await;
    assert!(matches!(reply, DaemonMessage::Pong), "got {reply:?}");
}

/// The second daemon finds the endpoint free, as after another program removed the first
/// one's files: what it looks for is in a runtime directory of its own.
#[cfg(unix)]
#[tokio::test]
async fn a_second_daemon_that_finds_the_endpoint_free_leaves_the_session_store_to_the_first() {
    let sandbox = Sandbox::new("launch-store");
    let mut first = sandbox.start().await;
    let elsewhere = yagura_test_support::paths::short_tmp_dir("launch", "elsewhere");
    std::fs::set_permissions(
        elsewhere.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )
    .unwrap();

    let runtime_dir = elsewhere.path().to_str().unwrap();
    let mut second = sandbox.spawn_from(&[("XDG_RUNTIME_DIR", runtime_dir)]);
    let status = wait_for_exit(&mut second, &sandbox).await;

    assert!(status.success(), "got {status:?}");
    assert_eq!(std::fs::read_dir(elsewhere.path()).unwrap().count(), 0);
    common::send(&mut first.client, &ClientMessage::Ping).await;
    let reply = common::read_response(&mut first.client).await;
    assert!(matches!(reply, DaemonMessage::Pong), "got {reply:?}");
}

#[cfg(unix)]
#[tokio::test]
async fn a_daemon_whose_endpoint_files_were_removed_is_reached_again() {
    let sandbox = Sandbox::new("launch-put-back");
    let _daemon = sandbox.start().await;
    let endpoint = PathBuf::from(owned_endpoint(&sandbox));
    std::fs::remove_file(&endpoint).unwrap();
    std::fs::remove_file(yagura_os::platform_unix::endpoint_lock_path(&endpoint)).unwrap();

    let mut client = yagura_test_support::ipc::connect_with_retry(sandbox.endpoint()).await;

    common::send(&mut client, &ClientMessage::Ping).await;
    let reply = common::read_response(&mut client).await;
    assert!(matches!(reply, DaemonMessage::Pong), "got {reply:?}");
}

/// The instance's endpoint name, resolved the way the daemon resolves it.
fn owned_endpoint(sandbox: &Sandbox) -> String {
    let user = PlatformIpc::default()
        .current_user_id()
        .expect("the current user id must resolve");
    yagura_os::default_endpoint_owning(&user, &sandbox.namespace())
}

/// Holds `endpoint` the way an unrelated process would: the raw pipe, without
/// the lock a daemon's bind takes.
#[cfg(windows)]
#[allow(clippy::disallowed_types)] // a squatter is by definition not bound through yagura-os
fn squat(endpoint: &str) -> tokio::net::windows::named_pipe::NamedPipeServer {
    tokio::net::windows::named_pipe::ServerOptions::new()
        .first_pipe_instance(true)
        .create(endpoint)
        .expect("claim the instance's pipe name")
}

/// Unix counterpart of the Windows `squat`: the raw socket, removed again on drop.
#[cfg(not(windows))]
fn squat(endpoint: &str) -> Squatter {
    let listener =
        std::os::unix::net::UnixListener::bind(endpoint).expect("claim the instance's socket path");
    Squatter {
        _listener: listener,
        path: PathBuf::from(endpoint),
    }
}

#[cfg(not(windows))]
struct Squatter {
    _listener: std::os::unix::net::UnixListener,
    path: PathBuf,
}

#[cfg(not(windows))]
impl Drop for Squatter {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[tokio::test]
async fn a_second_daemon_exits_as_a_success_while_the_first_holds_its_endpoint_without_answering() {
    let sandbox = Sandbox::new("launch-silent");
    let ipc = PlatformIpc::default();
    // Bound the way a daemon binds, and never accepting: a daemon still setting up.
    let _first = ipc
        .bind(
            &owned_endpoint(&sandbox),
            ipc.endpoint_security().expect("endpoint security"),
        )
        .await
        .expect("claim the instance's endpoint");

    let mut second = sandbox.spawn_bin(&daemon_bin());
    let status = wait_for_exit(&mut second, &sandbox).await;

    assert!(
        status.success(),
        "a daemon whose instance is held by a daemon that has not answered yet must leave \
         it to that daemon, got {status:?}; daemon log:\n{}",
        sandbox.daemon_log()
    );
}

#[tokio::test]
async fn a_daemon_serves_the_instance_once_the_one_before_it_was_killed() {
    let sandbox = Sandbox::new("launch-after-kill");
    drop(sandbox.start().await);

    let mut next = sandbox.start().await;
    common::send(&mut next.client, &ClientMessage::Ping).await;
    let reply = common::read_response(&mut next.client).await;
    assert!(matches!(reply, DaemonMessage::Pong), "got {reply:?}");
}

#[tokio::test]
async fn a_daemon_whose_endpoint_is_held_by_a_non_daemon_exits_as_a_failure() {
    let sandbox = Sandbox::new("launch-squatted");
    let _squatter = squat(&owned_endpoint(&sandbox));

    let mut daemon = sandbox.spawn_bin(&daemon_bin());
    let status = wait_for_exit(&mut daemon, &sandbox).await;

    assert!(
        !status.success(),
        "a daemon that can neither claim its endpoint nor reach a daemon on it must fail; \
         daemon log:\n{}",
        sandbox.daemon_log()
    );
}

/// What the daemon started with `--detection <name>` leaves on stderr, and how it ends.
// The compiled binary is run as a real child process: its exit code and stderr are what is
// measured.
#[allow(clippy::disallowed_methods)]
async fn run_with_detection(name: &str) -> (ExitStatus, String) {
    let sandbox = Sandbox::new("launch-detection-name");
    let mut command = Command::new(daemon_bin());
    scrub(&mut command);
    command
        .args(["--detection", name])
        .env("YAGURA_INSTANCE", &sandbox.instance)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    redirect_base_dirs(&mut command, &sandbox.tree);
    redirect_temp_dir(&mut command, &sandbox.tree);
    let mut daemon = command.spawn().expect("failed to spawn the daemon");
    let status = wait_for_exit(&mut daemon, &sandbox).await;
    let mut stderr = String::new();
    daemon
        .stderr
        .take()
        .expect("stderr is piped")
        .read_to_string(&mut stderr)
        .expect("stderr must be UTF-8");
    (status, stderr)
}

#[tokio::test]
async fn a_refused_detection_name_ends_the_start_and_says_which_names_can_be_used() {
    const DEVICE_REASON: &str = "this name is reserved for a Windows device";
    for (name, is_device) in [("Claude-Code", false), ("con", true)] {
        let (status, stderr) = run_with_detection(name).await;

        assert!(!status.success(), "{name}: got {status:?}; {stderr}");
        for expected in [
            format!("invalid value for --detection: {name:?}"),
            "1 to 64 characters".to_string(),
            "lowercase letter a-z, a digit, '_' or '-'".to_string(),
            "[a-z0-9_-]{1,64}".to_string(),
            "not a Windows device name (con, prn, aux, nul, com0 to com9, lpt0 to lpt9)"
                .to_string(),
        ] {
            assert!(
                stderr.contains(&expected),
                "{name}: stderr must hold {expected:?}, got: {stderr}"
            );
        }
        assert_eq!(
            stderr.contains(DEVICE_REASON),
            is_device,
            "{name}: only a device name is refused as one, got: {stderr}"
        );
    }
}

#[tokio::test]
async fn shutdown_stops_the_daemon_serving_the_instance() {
    let sandbox = Sandbox::new("launch-shutdown");
    let shell = shell_path();
    let shell = shell.to_str().expect("the shell path must be UTF-8");
    sandbox.write_probe_profile("shutdown-shell", &[shell], "");
    let mut daemon = sandbox.start().await;
    // An open window leaves the daemon work to do between the message and its end.
    daemon.open_profile_window(&sandbox, "shutdown-shell").await;

    let mut shutdown = sandbox.spawn_with_args(&["--shutdown"]);
    let status = wait_for_end(&mut shutdown, "--shutdown").await;
    assert!(
        status.success(),
        "--shutdown must succeed against a running daemon, got {status:?}"
    );
    assert!(
        daemon.has_ended(),
        "--shutdown succeeded while the daemon serving the instance still ran; daemon log:\n{}",
        sandbox.daemon_log()
    );

    // The daemon's exit closes every connection it served.
    let closed = tokio::time::timeout(HANG_GUARD, async {
        while let ReadOutcome::Message(_) = read_daemon_frame(&mut daemon.client).await {}
    })
    .await;
    assert!(
        closed.is_ok(),
        "the daemon kept serving after --shutdown; daemon log:\n{}",
        sandbox.daemon_log()
    );
}

#[tokio::test]
async fn windows_are_handed_the_mcp_bridge_installed_beside_the_daemon() {
    let sandbox = Sandbox::new("launch-mcp-bridge");
    let bin = install_copy(&sandbox);
    let bridge = bin.with_file_name(format!("yagura-mcp{}", std::env::consts::EXE_SUFFIX));
    install_exe(&env_probe_path(), &bridge);
    sandbox.write_var_probe_profile("bridge-probe", MCP_BRIDGE_ENV, "");
    let mut daemon = sandbox.start_bin(&bin).await;

    let window_id = daemon.open_profile_window(&sandbox, "bridge-probe").await;
    let text = daemon
        .output_until(&window_id, "the bridge report", |text| {
            reported_var(text, MCP_BRIDGE_ENV).is_some()
        })
        .await;

    let reported = reported_var(&text, MCP_BRIDGE_ENV).expect("the report was just seen");
    assert_eq!(
        reported
            .as_deref()
            .and_then(|value| std::fs::canonicalize(value).ok()),
        Some(std::fs::canonicalize(&bridge).unwrap()),
        "a window must be handed the bridge beside the daemon, got {reported:?}"
    );
}

#[cfg(windows)]
mod bundled_pair {
    use std::path::Path;

    use yagura_protocol::{ClientMessage, DaemonMessage, DaemonProblemKind};

    use super::common::open_request::OpenRequest;
    use super::common::{self, real_daemon::Sandbox};
    use super::{HOST, install_copy};

    /// Flips one byte in the middle of `path`, keeping its length.
    fn corrupt(path: &Path) {
        let mut bytes = std::fs::read(path).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0xff;
        std::fs::write(path, bytes).unwrap();
    }

    async fn open_probe(sandbox: &Sandbox, bin: &Path) -> DaemonMessage {
        sandbox.write_var_probe_profile("probe", "PATH", "");
        let mut daemon = sandbox.start_bin(bin).await;
        common::send(&mut daemon.client, &OpenRequest::profile("probe").message()).await;
        common::read_response(&mut daemon.client).await
    }

    #[tokio::test]
    async fn a_daemon_beside_the_intact_pair_opens_windows() {
        let sandbox = Sandbox::new("launch-pair-intact");
        let bin = install_copy(&sandbox);

        let reply = open_probe(&sandbox, &bin).await;

        assert!(
            matches!(reply, DaemonMessage::WindowOpened { .. }),
            "a copy beside the vendored pair must open windows, got {reply:?}; daemon log:\n{}",
            sandbox.daemon_log()
        );
    }

    // A refused pair does not end the daemon, so a client can ask why through
    // `get_daemon_health`.
    #[tokio::test]
    async fn a_daemon_beside_an_altered_pseudoconsole_host_stays_up_and_reports_why() {
        let sandbox = Sandbox::new("launch-pair-altered");
        let bin = install_copy(&sandbox);
        corrupt(&bin.with_file_name(HOST));
        sandbox.write_var_probe_profile("probe", "PATH", "");

        let mut daemon = sandbox.start_bin(&bin).await;
        common::send(&mut daemon.client, &ClientMessage::GetDaemonHealth).await;
        match common::read_response(&mut daemon.client).await {
            DaemonMessage::DaemonHealth { problems } => {
                assert_eq!(problems.len(), 1, "{problems:?}");
                assert_eq!(problems[0].kind, DaemonProblemKind::WindowsUnavailable);
            }
            other => panic!("expected daemon_health, got {other:?}"),
        }

        common::send(&mut daemon.client, &OpenRequest::profile("probe").message()).await;
        let reply = common::read_response(&mut daemon.client).await;
        assert!(
            !matches!(reply, DaemonMessage::WindowOpened { .. }),
            "no window may open beside an altered {HOST}, got {reply:?}"
        );
        let log = sandbox.daemon_log();
        assert!(
            log.contains("bundled ConPTY"),
            "the daemon must say the bundled pseudoconsole is why: {log}"
        );
    }
}

#[cfg(windows)]
mod detached {
    use std::ffi::OsStr;
    use std::time::{Duration, Instant};

    use crate::common::bins::capture_child_path;
    use windows::Win32::Foundation::{BOOL, CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        IsProcessInJob, JOBOBJECT_BASIC_PROCESS_ID_LIST, JobObjectBasicProcessIdList,
        QueryInformationJobObject,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
        TerminateProcess,
    };

    use super::common;

    fn in_any_job(process: HANDLE) -> bool {
        let mut result = BOOL::default();
        // SAFETY: `process` is a live handle with query access and `result` is a live
        // out-parameter for the call.
        unsafe { IsProcessInJob(process, None, &mut result) }.expect("IsProcessInJob");
        result.as_bool()
    }

    /// The processes in the job this process belongs to; of nested jobs, the innermost one.
    fn own_job_processes() -> Vec<u32> {
        const CAPACITY: usize = 4096;
        let header = std::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList);
        let mut buffer = vec![0usize; header / size_of::<usize>() + CAPACITY];
        let bytes = u32::try_from(size_of_val(buffer.as_slice())).unwrap();
        // SAFETY: `buffer` is writable for `bytes` and aligned for the list, whose fields are
        // integers, and the call writes no more ids than fit.
        unsafe {
            let list = buffer
                .as_mut_ptr()
                .cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>();
            QueryInformationJobObject(None, JobObjectBasicProcessIdList, list.cast(), bytes, None)
                .expect("QueryInformationJobObject");
            let count = (*list).NumberOfProcessIdsInList as usize;
            std::slice::from_raw_parts((&raw const (*list).ProcessIdList).cast::<usize>(), count)
                .iter()
                .map(|pid| u32::try_from(*pid).unwrap())
                .collect()
        }
    }

    // Only the GUI starts the daemon this way; `used_fallback` is what it tells the user
    // about the daemon dying with it.
    #[test]
    fn a_detached_start_leaves_the_callers_job_unless_it_reports_the_fallback() {
        // A copy under a name of its own: other tests of this binary start
        // `capture_child` as children of this process too.
        let program = common::unique_temp_dir("detached-start").join(format!(
            "detached-start-probe{}",
            std::env::consts::EXE_SUFFIX
        ));
        yagura_test_support::process::install_exe(&capture_child_path(), &program);
        let image = program.file_name().unwrap().to_string_lossy().to_string();
        let own_pid = std::process::id();

        let outcome =
            yagura_os::spawn_daemon_detached(&program, &[OsStr::new("sleep"), OsStr::new("30000")])
                .expect("the detached start must succeed");

        let deadline = Instant::now() + yagura_test_support::HANG_GUARD;
        let pid = loop {
            if let Some(row) = common::children_of(&common::process_table(), own_pid)
                .into_iter()
                .find(|row| row.image.eq_ignore_ascii_case(&image))
            {
                break row.pid;
            }
            assert!(
                Instant::now() < deadline,
                "the detached program never started"
            );
            std::thread::sleep(Duration::from_millis(50));
        };
        // SAFETY: the handle is closed below, after its last use.
        let process = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
                false,
                pid,
            )
        }
        .expect("the detached program must be openable");
        // SAFETY: the pseudo handle of the current process needs no closing.
        let caller_in_job = in_any_job(unsafe { GetCurrentProcess() });
        // A job around the caller's own may refuse the breakaway and keep the child, so only
        // the caller's own job says whether the child left it.
        let child_in_callers_job = if caller_in_job {
            let processes = own_job_processes();
            assert!(processes.contains(&own_pid), "the caller's own job");
            processes.contains(&pid)
        } else {
            in_any_job(process)
        };
        // SAFETY: `process` is the live handle opened above and is closed exactly once.
        unsafe {
            let _ = TerminateProcess(process, 1);
            let _ = CloseHandle(process);
        }

        if outcome.used_fallback {
            assert!(
                caller_in_job,
                "the fallback is only for a caller whose job refuses the breakaway"
            );
        } else {
            assert!(
                !child_in_callers_job,
                "without the fallback reported, the daemon must not share the caller's job"
            );
        }
    }
}
