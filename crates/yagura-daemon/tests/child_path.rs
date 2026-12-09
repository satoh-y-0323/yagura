#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Integration test: a window's child finds `yagura-daemon` by its bare name.
//!
//! A CLI's hook runs in the CLI's own shell, so it can only name the daemon's executable
//! the same way on every shell if `PATH` resolves it. The daemon therefore keeps a
//! folder of its own under the instance's state root (`bin/`) holding one link or copy of
//! its executable and puts only that folder at the front of each child's `PATH`; the
//! installation folder itself is never exposed (it holds an uninstaller).
//!
//! Every property is measured through a real daemon process
//! ([`common::real_daemon`]) and a real child (`env_probe`).

use crate::common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::bins::{holder_child_path, install_window_runtime};
use common::real_daemon::{
    ClientLog, ClientRead, RunningDaemon, Sandbox, daemon_base_dirs, daemon_bin,
};
use yagura_daemon::config::{
    REPORT_EXE_NAME, open_report_lock, prepare_report_dir, report_lock_path,
};
use yagura_os::install_dir::{CONPTY_DLL_NAME, OPEN_CONSOLE_EXE_NAME, RELAY_EXE_NAME};
use yagura_protocol::{ClientMessage, DaemonMessage, WindowStatus};
use yagura_test_support::HANG_GUARD;
use yagura_test_support::paths::TempDir;
use yagura_test_support::process::install_exe;

// --- fixtures --------------------------------------------------------------

const EXE_NAME: &str = if cfg!(windows) {
    "yagura-daemon.exe"
} else {
    "yagura-daemon"
};

fn profile_path_value() -> &'static str {
    if cfg!(windows) {
        r"C:\yprofile"
    } else {
        "/yprofile"
    }
}

impl Sandbox {
    fn write_path_probe_profile(&self, id: &str, env_table: &str) {
        self.write_var_probe_profile(id, "PATH", env_table);
    }
}

impl RunningDaemon {
    /// The `PATH` the profile's `env_probe` child reports, split into entries.
    async fn probed_path(&mut self, sandbox: &Sandbox, profile: &str) -> Vec<PathBuf> {
        let window_id = self.open_profile_window(sandbox, profile).await;
        let text = self
            .output_until(&window_id, "the PATH report", |text| {
                path_report(text).is_some()
            })
            .await;
        let value = path_report(&text).expect("the report was just seen");
        std::env::split_paths(&value).collect()
    }

    /// The `PATH` an `env_probe` window opened with a command of its own (the approved
    /// `OpenWindow` request, not a profile) reports, split into entries.
    async fn probed_command_path(&mut self) -> Vec<PathBuf> {
        let probe = common::bins::env_probe_path().to_str().unwrap().to_string();
        let window_id =
            common::call_open_window(&mut self.client, vec![probe, "PATH".to_string()]).await;
        let text = self
            .output_until(&window_id, "the PATH report of a command window", |text| {
                path_report(text).is_some()
            })
            .await;
        let value = path_report(&text).expect("the report was just seen");
        std::env::split_paths(&value).collect()
    }
}

/// The value between `<<PATH=` and `>>` once the whole report has arrived.
fn path_report(output: &str) -> Option<String> {
    let flat: String = output
        .chars()
        .filter(|c| !matches!(c, '\r' | '\n'))
        .collect();
    let start = flat.rfind("<<PATH=")? + "<<PATH=".len();
    let end = flat[start..].find(">>")? + start;
    Some(flat[start..end].to_string())
}

/// Windows paths compare without regard to case or a trailing separator.
fn same_path(a: &Path, b: &Path) -> bool {
    let normalize = |path: &Path| {
        let text = path.to_string_lossy().into_owned();
        let text = text.trim_end_matches(['\\', '/']).to_string();
        if cfg!(windows) {
            text.to_ascii_lowercase().replace('/', "\\")
        } else {
            text
        }
    };
    normalize(a) == normalize(b)
}

fn non_empty(entries: Vec<PathBuf>) -> Vec<PathBuf> {
    entries
        .into_iter()
        .filter(|entry| !entry.as_os_str().is_empty())
        .collect()
}

fn assert_paths(actual: &[PathBuf], expected: &[PathBuf], what: &str) {
    let matches =
        actual.len() == expected.len() && actual.iter().zip(expected).all(|(a, e)| same_path(a, e));
    assert!(matches, "{what}: expected {expected:?}, got {actual:?}");
}

// =============================================================================
// The child's PATH leads with the report folder and keeps everything else
// =============================================================================

#[tokio::test]
async fn child_path_leads_with_the_report_folder_and_keeps_the_original_entries_in_order() {
    let sandbox = Sandbox::new("child-path-leads");
    sandbox.write_path_probe_profile("probe", "");
    let report_dir = sandbox.report_dir();
    let instance_root = report_dir.parent().unwrap().to_path_buf();
    std::fs::create_dir_all(&instance_root).unwrap();
    // A regular file stands where the report folder belongs, so the folder cannot be made.
    std::fs::write(&report_dir, b"in the way").unwrap();
    let mut daemon = sandbox.start().await;

    // (1) Without the folder a window keeps the PATH it would have had before there was one.
    let original = non_empty(daemon.probed_path(&sandbox, "probe").await);
    assert!(
        !original
            .iter()
            .any(|entry| entry.starts_with(&instance_root)),
        "no entry may point into the report folder's instance root while the folder does not \
        exist; got {original:?}"
    );
    if cfg!(windows) {
        let system32 = Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32");
        assert!(
            original.iter().any(|entry| same_path(entry, &system32)),
            "the child must still receive its usual PATH; got {original:?}"
        );
    } else {
        assert_paths(
            &original,
            &daemon_base_dirs(),
            "the child keeps the daemon's PATH",
        );
    }

    // (2) Once the folder can be made, the next window gets it in front of the same entries,
    // although something else still stands at the name the daemon's copy belongs at.
    std::fs::remove_file(&report_dir).unwrap();
    std::fs::create_dir_all(report_dir.join(REPORT_EXE_NAME)).unwrap();
    let mut expected = vec![report_dir.clone()];
    expected.extend(original);
    let entries = daemon.probed_path(&sandbox, "probe").await;
    assert_paths(
        &non_empty(entries),
        &non_empty(expected),
        "a window's PATH must be the report folder followed by the entries the child \
        received before",
    );
    // A second window makes a second attempt that fails for the same reason, which is not
    // told again as a warning.
    daemon.probed_path(&sandbox, "probe").await;
    let log = sandbox.daemon_log();
    let copy_warnings = log
        .lines()
        .filter(|line| {
            line.contains(" WARN ") && line.contains("the daemon's copy cannot be placed")
        })
        .count();
    assert_eq!(
        copy_warnings, 1,
        "two failed attempts for the same reason must warn once; daemon log:\n{log}"
    );

    // (3) Once the name is free, the next window places the daemon's copy there.
    std::fs::remove_dir(report_dir.join(REPORT_EXE_NAME)).unwrap();
    daemon.probed_path(&sandbox, "probe").await;
    let placed = std::fs::read(report_dir.join(REPORT_EXE_NAME)).unwrap_or_default();
    let original_bytes = std::fs::read(daemon_bin()).unwrap();
    assert!(
        placed == original_bytes,
        "the daemon's own copy must stand in the report folder once its name is free ({} \
        bytes expected, {} found)",
        original_bytes.len(),
        placed.len()
    );
}

// The report folder is made and the daemon's copy placed once, at the first event after
// they can be; a window opened with a command of its own is such an event.
#[tokio::test]
async fn a_command_window_makes_the_report_folder_and_places_the_copy_once_they_can_be() {
    let sandbox = Sandbox::new("child-path-command");
    let report_dir = sandbox.report_dir();
    std::fs::create_dir_all(report_dir.parent().unwrap()).unwrap();
    std::fs::write(&report_dir, b"in the way").unwrap();
    let mut daemon = sandbox.start().await;
    std::fs::remove_file(&report_dir).unwrap();

    let entries = non_empty(daemon.probed_command_path().await);

    assert!(
        entries
            .first()
            .is_some_and(|entry| same_path(entry, &report_dir)),
        "a command window's PATH must lead with the report folder; got {entries:?}"
    );
    let placed = std::fs::read(report_dir.join(REPORT_EXE_NAME)).unwrap_or_default();
    let original_bytes = std::fs::read(daemon_bin()).unwrap();
    assert!(
        placed == original_bytes,
        "a command window must place the daemon's copy in the report folder ({} bytes \
        expected, {} found)",
        original_bytes.len(),
        placed.len()
    );
}

#[tokio::test]
async fn profile_env_path_replaces_the_whole_child_path() {
    let sandbox = Sandbox::new("child-path-profile");
    sandbox.write_path_probe_profile(
        "probe",
        &format!("\n[env]\nPATH = '{}'\n", profile_path_value()),
    );
    let mut daemon = sandbox.start().await;

    let entries = daemon.probed_path(&sandbox, "probe").await;

    assert_paths(
        &entries,
        &[PathBuf::from(profile_path_value())],
        "a profile's own PATH is the last layer and must win over the report folder",
    );
}

// =============================================================================
// The report folder holds the daemon's executable and nothing else
// =============================================================================

#[tokio::test]
async fn report_folder_holds_exactly_the_daemon_executable() {
    let sandbox = Sandbox::new("report-folder-content");
    sandbox.write_path_probe_profile("probe", "");
    let mut daemon = sandbox.start().await;
    // A window has opened, so the folder was prepared before any child needed it.
    daemon.probed_path(&sandbox, "probe").await;

    let names: Vec<String> = std::fs::read_dir(sandbox.report_dir())
        .unwrap_or_else(|err| {
            panic!(
                "the report folder {:?} must exist: {err}",
                sandbox.report_dir()
            )
        })
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        vec![EXE_NAME.to_string()],
        "the report folder must hold only the daemon executable"
    );
    let linked = std::fs::read(sandbox.report_dir().join(EXE_NAME)).unwrap();
    let original = std::fs::read(daemon_bin()).unwrap();
    assert!(
        linked == original,
        "the executable in the report folder must be the running daemon's own ({} bytes \
         expected, {} found)",
        original.len(),
        linked.len()
    );
}

#[tokio::test]
async fn a_stale_executable_in_the_report_folder_is_replaced_at_startup() {
    let sandbox = Sandbox::new("report-folder-stale");
    sandbox.write_path_probe_profile("probe", "");
    std::fs::create_dir_all(sandbox.report_dir()).unwrap();
    std::fs::write(
        sandbox.report_dir().join(EXE_NAME),
        b"left by an older version",
    )
    .unwrap();
    let mut daemon = sandbox.start().await;
    daemon.probed_path(&sandbox, "probe").await;

    let linked = std::fs::read(sandbox.report_dir().join(EXE_NAME)).unwrap();
    let original = std::fs::read(daemon_bin()).unwrap();
    assert!(
        linked == original,
        "an executable left by an earlier start must be replaced by the current one \
         ({} bytes expected, {} found)",
        original.len(),
        linked.len()
    );
}

/// The identity `exe` has now, the one the daemon placing it started from.
fn image_of(exe: &Path) -> yagura_os::FileIdentity {
    yagura_os::file_identity(exe).unwrap()
}

/// A state root with an empty report folder in it and a stand-in executable beside it.
fn report_fixture(tag: &str) -> (TempDir, PathBuf, PathBuf, PathBuf) {
    let tree = TempDir::new("yagura-report-dir", tag);
    let state = tree.make_dir("state");
    let dir = state.join("bin");
    std::fs::create_dir_all(&dir).unwrap();
    let exe = tree.path().join("daemon-image");
    std::fs::write(&exe, b"the running daemon's image").unwrap();
    (tree, state, dir, exe)
}

#[test]
fn a_staging_file_an_interrupted_start_left_is_removed() {
    let (_tree, _state, dir, exe) = report_fixture("stale-staging");
    std::fs::write(
        dir.join(format!(".{REPORT_EXE_NAME}.tmp-1")),
        b"half-written",
    )
    .unwrap();

    prepare_report_dir(&dir, &exe, image_of(&exe)).unwrap();

    let names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec![REPORT_EXE_NAME.to_string()]);
}

#[test]
fn a_report_executable_that_cannot_be_replaced_and_is_not_the_daemon_is_an_error() {
    let (_tree, _state, dir, exe) = report_fixture("blocked-target");
    std::fs::create_dir(dir.join(REPORT_EXE_NAME)).unwrap();

    let message = prepare_report_dir(&dir, &exe, image_of(&exe))
        .unwrap_err()
        .to_string();
    assert!(
        message.contains("cannot move the file aside") && message.contains("not a regular file"),
        "the error must name the refused step and why it was refused: {message}"
    );
}

// A file held open without delete sharing refuses a rename over it and a move aside
// alike, so it stands for a file that can be neither replaced nor retired. A running
// image is different: it can be moved aside (see `running_image`).
#[cfg(windows)]
mod in_use {
    use std::os::windows::fs::OpenOptionsExt;

    use yagura_daemon::config::{REPORT_EXE_NAME, prepare_report_dir};

    use super::{image_of, report_fixture};

    const FILE_SHARE_READ: u32 = 0x0000_0001;

    fn hold_open(path: &std::path::Path) -> std::fs::File {
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(path)
            .unwrap()
    }

    #[test]
    fn an_executable_in_use_that_is_already_the_daemon_is_kept() {
        let (_tree, _state, dir, exe) = report_fixture("in-use-same");
        let target = dir.join(REPORT_EXE_NAME);
        std::fs::copy(&exe, &target).unwrap();
        let _held = hold_open(&target);

        prepare_report_dir(&dir, &exe, image_of(&exe)).unwrap();
        assert_eq!(
            std::fs::read(&target).unwrap(),
            std::fs::read(&exe).unwrap()
        );
    }

    #[test]
    fn an_executable_in_use_that_differs_from_the_daemon_is_an_error() {
        let (_tree, _state, dir, exe) = report_fixture("in-use-other");
        let target = dir.join(REPORT_EXE_NAME);
        std::fs::write(&target, b"an older daemon").unwrap();
        let _held = hold_open(&target);

        let message = prepare_report_dir(&dir, &exe, image_of(&exe))
            .unwrap_err()
            .to_string();
        assert!(
            message.contains("cannot move the file aside") && message.contains("(os error 32)"),
            "the error must name the refused step and the OS error: {message}"
        );
    }
}

// =============================================================================
// A copy moved aside because a process ran it, and one nothing runs, are swept
// =============================================================================

/// The names in `dir`, sorted.
fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn retired_copies_nothing_runs_are_removed_when_the_report_folder_is_prepared() {
    let (_tree, _state, dir, exe) = report_fixture("retired-swept");
    let target = dir.join(REPORT_EXE_NAME);
    std::fs::write(&target, b"an older daemon").unwrap();
    for number in 1..=2 {
        std::fs::write(
            dir.join(format!("{REPORT_EXE_NAME}.old-{number}")),
            b"moved aside by an earlier version",
        )
        .unwrap();
    }

    prepare_report_dir(&dir, &exe, image_of(&exe)).unwrap();

    assert_eq!(names_in(&dir), vec![REPORT_EXE_NAME.to_string()]);
    assert_eq!(
        std::fs::read(&target).unwrap(),
        std::fs::read(&exe).unwrap()
    );
}

// A process runs the file at the report folder's name. On Windows that file cannot be
// written over but can be moved aside; on Unix it can simply be replaced.
mod running_image {
    use std::path::Path;
    use std::process::{Child, Command, Stdio};

    use yagura_daemon::config::{REPORT_EXE_NAME, prepare_report_dir};
    use yagura_test_support::process::install_exe;

    use super::common::bins::echo_child_path;
    use super::{image_of, names_in, report_fixture};

    /// A process whose image is `path`, kept alive by the stdin it holds open; ended
    /// when dropped.
    struct Running(Child);

    impl Running {
        fn start(path: &Path) -> Self {
            // The test is the child's owner and ends it itself; no daemon is involved.
            #[allow(clippy::disallowed_methods)]
            let child = Command::new(path)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            Self(child)
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_running_report_executable_is_moved_aside_for_the_new_one_and_swept_once_it_ends() {
        let (_tree, _state, dir, exe) = report_fixture("running-image");
        let target = dir.join(REPORT_EXE_NAME);
        install_exe(&echo_child_path(), &target);
        let image = std::fs::read(&target).unwrap();
        let running = Running::start(&target);

        prepare_report_dir(&dir, &exe, image_of(&exe)).unwrap();

        let retired = format!("{REPORT_EXE_NAME}.old-1");
        assert_eq!(
            std::fs::read(&target).unwrap(),
            std::fs::read(&exe).unwrap(),
            "the new executable must stand at the report folder's name"
        );
        assert_eq!(
            names_in(&dir),
            vec![REPORT_EXE_NAME.to_string(), retired.clone()]
        );
        assert_eq!(
            std::fs::read(dir.join(&retired)).unwrap(),
            image,
            "the file moved aside is the image the process runs"
        );

        drop(running);
        prepare_report_dir(&dir, &exe, image_of(&exe)).unwrap();
        assert_eq!(
            names_in(&dir),
            vec![REPORT_EXE_NAME.to_string()],
            "once nothing runs the retired copy, preparing the folder removes it"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_running_report_executable_is_replaced_in_place_and_nothing_is_moved_aside() {
        let (_tree, _state, dir, exe) = report_fixture("running-image");
        let target = dir.join(REPORT_EXE_NAME);
        install_exe(&echo_child_path(), &target);
        let _running = Running::start(&target);

        prepare_report_dir(&dir, &exe, image_of(&exe)).unwrap();

        assert_eq!(names_in(&dir), vec![REPORT_EXE_NAME.to_string()]);
        assert_eq!(
            std::fs::read(&target).unwrap(),
            std::fs::read(&exe).unwrap()
        );
    }
}

#[tokio::test]
async fn a_start_removes_the_retired_copies_beside_its_executable_and_in_the_report_folder() {
    let sandbox = Sandbox::new("start-sweeps-retired");
    sandbox.write_path_probe_profile("probe", "");
    let install = sandbox.tree.make_dir("install");
    install_window_runtime(&install);
    let bin = install.join(EXE_NAME);
    install_exe(&daemon_bin(), &bin);
    // The names yagura retires itself: the relay's beside the executable, and the
    // report folder's copy of the daemon.
    let swept: Vec<PathBuf> = vec![
        install.join(format!("{RELAY_EXE_NAME}.old-1")),
        sandbox
            .report_dir()
            .join(format!("{REPORT_EXE_NAME}.old-1")),
    ];
    // A name other software ships too is never one yagura retired, whatever else the
    // folder holds.
    let kept: Vec<PathBuf> = [OPEN_CONSOLE_EXE_NAME, CONPTY_DLL_NAME, "notes.txt"]
        .iter()
        .map(|name| install.join(format!("{name}.old-1")))
        .collect();
    std::fs::create_dir_all(sandbox.report_dir()).unwrap();
    for path in swept.iter().chain(&kept) {
        std::fs::write(path, b"moved aside by an earlier version").unwrap();
    }
    let mut daemon = sandbox.start_bin(&bin).await;

    // A window has opened, so the start is over.
    daemon.probed_path(&sandbox, "probe").await;

    for path in &swept {
        assert!(
            !path.exists(),
            "a start must remove the retired copy nothing runs: {}",
            path.display()
        );
    }
    for path in &kept {
        assert!(
            path.exists(),
            "a retired copy of a name yagura does not retire is left: {}",
            path.display()
        );
    }
}

// =============================================================================
// A held lock keeps the daemon from placing its copy; the folder is still handed out
// =============================================================================

// While the lock is held the copy is not placed, whatever opens a window; once it is let
// go, either request a window's own process makes through its door (no window is opened,
// no status event is sent for an `Identify`) is what places it. Each request gets a daemon
// of its own, since a placed copy is not placed again.
#[tokio::test]
async fn a_daemon_does_not_place_its_copy_while_the_lock_beside_the_folder_is_held() {
    let status_event = ClientMessage::StatusEvent {
        source: "cli".to_owned(),
        status: WindowStatus::Running,
        window_id: Some("$YAGURA_WINDOW_ID".to_owned()),
        token: "$YAGURA_STATUS_TOKEN".to_owned(),
    };
    // What the MCP bridge of a window's CLI sends first.
    let identify = ClientMessage::Identify {
        window_id: "$YAGURA_WINDOW_ID".to_owned(),
        token: "$YAGURA_STATUS_TOKEN".to_owned(),
        declaration: Some(yagura_protocol::Declaration {
            profile: "script".to_owned(),
        }),
    };
    let answers = lock_held_then_requested("door", &status_event, ClientRead::Pong).await;
    assert!(
        answers.is_empty(),
        "the window's own status event must be accepted, got {answers:?}"
    );
    let answers = lock_held_then_requested("identify", &identify, ClientRead::One).await;
    assert!(
        matches!(answers.as_slice(), [DaemonMessage::Identified { .. }]),
        "the window's own identify must be accepted, got {answers:?}"
    );
}

/// Holds the lock beside the report folder while a daemon starts and a window opens, lets
/// it go, sends `request` from the window's own process alone and waits for the daemon's
/// copy to stand in the folder. Returns the answers `request` read.
async fn lock_held_then_requested(
    tag: &str,
    request: &ClientMessage,
    read: ClientRead,
) -> Vec<DaemonMessage> {
    let sandbox = Sandbox::new(&format!("report-lock-held-{tag}"));
    sandbox.write_path_probe_profile("probe", "");
    let input_log = sandbox.tree.path().join("input.log");
    let holder_child = holder_child_path();
    sandbox.write_probe_profile(
        "script",
        &[
            holder_child.to_str().unwrap(),
            "script",
            input_log.to_str().unwrap(),
        ],
        "",
    );
    let report_dir = sandbox.report_dir();
    std::fs::create_dir_all(report_dir.parent().unwrap()).unwrap();
    // The report folder is `<base>/<instance>/bin`, so its base is two levels up.
    let lock_path = report_lock_path(report_dir.ancestors().nth(2).unwrap(), &sandbox.namespace());
    let lock = open_report_lock(&lock_path).unwrap();
    lock.lock().unwrap();
    let mut daemon = sandbox.start().await;

    let entries = non_empty(daemon.probed_path(&sandbox, "probe").await);
    assert!(
        entries
            .first()
            .is_some_and(|entry| same_path(entry, &report_dir)),
        "{tag}: the report folder leads the PATH although the copy is not placed: {entries:?}"
    );
    let script = daemon.open_profile_window(&sandbox, "script").await;
    assert!(
        !report_dir.join(REPORT_EXE_NAME).exists(),
        "{tag}: the daemon must not place its copy while another process holds the lock"
    );

    lock.unlock().unwrap();
    let mut client = ClientLog::new(&sandbox, tag);
    let conn = client.new_conn();
    let command = client.exchange(&conn, request, read);
    daemon
        .start_client_once(&script, &client, std::slice::from_ref(&command))
        .await;
    let answers = client.messages(&command).await;
    let original_bytes = std::fs::read(daemon_bin()).unwrap();
    let deadline = tokio::time::Instant::now() + HANG_GUARD;
    loop {
        let placed = std::fs::read(report_dir.join(REPORT_EXE_NAME)).unwrap_or_default();
        if placed == original_bytes {
            return answers;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "{tag}: an accepted request of a window must place the daemon's copy once the \
            lock is free ({} bytes expected, {} found)",
            original_bytes.len(),
            placed.len()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

// =============================================================================
// Windows environment names ignore case: PATH must not appear twice
// =============================================================================

#[cfg(windows)]
#[tokio::test]
async fn windows_child_environment_has_a_single_path_variable() {
    let sandbox = Sandbox::new("child-path-single");
    let cmd = common::real_daemon::shell_path();
    sandbox.write_probe_profile("dump", &[cmd.to_str().unwrap(), "/c", "set"], "");
    let mut daemon = sandbox.start().await;
    let window_id = daemon.open_profile_window(&sandbox, "dump").await;

    let text = daemon
        .output_until(&window_id, "the environment listing", |text| {
            text.to_ascii_lowercase().contains("windir=")
        })
        .await;

    let path_variables = text
        .lines()
        .filter(|line| {
            line.split_once('=')
                .is_some_and(|(name, _)| name.trim().eq_ignore_ascii_case("path"))
        })
        .count();
    assert_eq!(
        path_variables, 1,
        "the child must see exactly one PATH variable whatever its letter case; listing: {text}"
    );
}

// =============================================================================
// A window that reports through hooks does not let cmd run a program from its cwd
// =============================================================================

#[cfg(windows)]
mod cwd_search {
    use super::*;

    const VAR: &str = "NoDefaultCurrentDirectoryInExePath";

    #[tokio::test]
    async fn hooks_windows_turn_the_cwd_program_search_off_and_plain_windows_are_left_alone() {
        let sandbox = Sandbox::new("cwd-search");
        sandbox.write_var_probe_profile(
            "with-hooks",
            VAR,
            "
[hooks]
args = [\"--settings\", '{\"hooks\":{}}']
",
        );
        sandbox.write_var_probe_profile("plain", VAR, "");
        let mut daemon = sandbox.start().await;

        assert_eq!(
            daemon
                .probed_var(&sandbox, "with-hooks", VAR)
                .await
                .as_deref(),
            Some("1"),
            "a window that carries hooks must not search its cwd for programs"
        );
        assert_eq!(
            daemon.probed_var(&sandbox, "plain", VAR).await,
            None,
            "an ordinary shell window keeps the system's own search behaviour"
        );
    }
}

// =============================================================================
// A window's environment is refreshed from the registry, not the daemon's own
// =============================================================================

#[cfg(windows)]
#[tokio::test]
async fn windows_child_environment_takes_the_registrys_variables_over_a_stale_daemon_environment() {
    let sandbox = Sandbox::new("child-env-registry");
    // `OS` is stored as a plain string and `windir` as one to expand, and the machine
    // key's own `USERNAME` (SYSTEM) must not replace the user's.
    let names = ["OS", "windir", "USERNAME"];
    for name in names {
        sandbox.write_var_probe_profile(&name.to_ascii_lowercase(), name, "");
    }
    sandbox.write_path_probe_profile("path", "");
    let mut daemon = sandbox
        .start_from(&[("OS", "stale-os"), ("windir", "stale-windir")])
        .await;

    for name in names {
        let seen = daemon
            .probed_var(&sandbox, &name.to_ascii_lowercase(), name)
            .await
            .unwrap_or_default();
        let own = std::env::var(name).expect("the test process's own session sets it");
        assert!(
            seen.eq_ignore_ascii_case(&own),
            "a window's {name} must be the session's {own:?}, got {seen:?}"
        );
    }
    let system32 =
        Path::new(&std::env::var_os("SystemRoot").expect("SystemRoot is set")).join("System32");
    let path = daemon.probed_path(&sandbox, "path").await;
    assert!(
        path.iter().any(|entry| same_path(entry, &system32)),
        "a window's PATH must carry the machine PATH's {} although the daemon's lacks it: \
         {path:?}",
        system32.display()
    );
}
