#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The processes made here are real ones this binary starts as its own
// fixtures (copies of an executable, or this binary again), so they are
// spawned directly.
#![allow(clippy::disallowed_methods)]

//! What the installer-side entry points of `yagura_os::install_dir` need from
//! Windows, called as the daemon's installer step calls them: telling files
//! apart by identity, choosing the processes that run a given image, asking
//! whether a file can be written or deleted without doing either, moving a
//! file in use aside, reading who started the installer, finding the daemons'
//! pipes, and ending the GUI through the Restart Manager.
//!
//! Every executable a process runs here is a copy of `ping.exe` placed in a
//! directory of the test's own; a hard link is used only where the property
//! is about one file under two names. Processes are told by id, and every
//! wait is on the end of a process.

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;

use yagura_os::IpcTransport as _;
use yagura_os::PeerAuth as _;
use yagura_os::platform_windows::WindowsIpc;
use yagura_test_support::HANG_GUARD;
use yagura_test_support::paths::TempDir;
use yagura_test_support::process::{install_exe, libtest_name, process_is_running};

const FIXTURE: &str = "install_dir_fixture";
const ROLE_ENV: &str = "YAGURA_OS_INSTALL_DIR_ROLE";
/// Starts a process with no console, so none it shares with another process
/// is the way a test reaches it or is reached.
const DETACHED_PROCESS: u32 = 0x0000_0008;
/// The two pipe names the `pipes` role binds, one a line.
const PIPES_ENV: &str = "YAGURA_OS_INSTALL_DIR_PIPES";
/// The environment variable the installer puts its mark in
/// (`<pid>.<creation ticks>`).
const MARK_ENV: &str = "YAGURA_INSTALLER";
/// Prefix of the lines the fixtures report on, apart from libtest's own.
const TAG: &str = "@install_dir ";

/// The roles this binary is started in by the tests below.
///
/// - `pipes`: binds the two pipe names of `PIPES_ENV`, reports `ready`, and
///   holds them until its input ends.
/// - `relay`: starts an `answer` and reports what it answered.
/// - `answer`: reports the mode it reads from its own environment and
///   creator chain.
/// - `window`: a program with a top-level window, as the GUI is: reports
///   `ready` once it has one, agrees to end when asked to, and ends once the
///   session ends.
#[test]
#[ignore = "the processes of the install_dir tests"]
fn install_dir_fixture() {
    match std::env::var(ROLE_ENV).as_deref() {
        Ok("pipes") => hold_pipes(),
        Ok("relay") => relay(),
        Ok("answer") => answer(),
        Ok("window") => gui_window::run(),
        _ => {}
    }
}

fn report(text: &str) {
    let line = format!("{TAG}{text}\n");
    let mut out = std::io::stdout().lock();
    out.write_all(line.as_bytes()).unwrap();
    out.flush().unwrap();
}

fn hold_pipes() {
    let names = std::env::var(PIPES_ENV).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let ipc = WindowsIpc;
        let mut held = Vec::new();
        for name in names.lines() {
            let security = ipc.endpoint_security().unwrap();
            held.push(ipc.bind(name, security).await.unwrap());
        }
        report("ready");
        tokio::task::spawn_blocking(|| {
            let mut line = String::new();
            while std::io::stdin().read_line(&mut line).is_ok_and(|n| n > 0) {
                line.clear();
            }
        })
        .await
        .unwrap();
        drop(held);
    });
}

fn relay() {
    let output = fixture("answer").stdout(Stdio::piped()).output().unwrap();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if let Some((_, rest)) = line.split_once(TAG) {
            report(rest);
        }
    }
}

fn answer() {
    let mode = match yagura_os::install_dir::installer_mode_here() {
        yagura_os::install_dir::InstallerMode::Update => "update",
        yagura_os::install_dir::InstallerMode::Uninstall => "uninstall",
    };
    report(&format!("mode={mode}"));
}

/// This binary, started again in `role`, with no mark of the installer.
fn fixture(role: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            libtest_name(module_path!(), FIXTURE).as_str(),
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(ROLE_ENV, role)
        .stderr(Stdio::null());
    command
}

/// Runs `body` on a thread of its own and returns what it returns, failing
/// as `what` if it has not returned within the hang guard.
fn guarded<T: Send + 'static>(what: &str, body: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, finished) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(body());
    });
    finished
        .recv_timeout(HANG_GUARD)
        .unwrap_or_else(|_| panic!("{what} did not return"))
}

/// The lines a fixture reports, from its output, up to the first one `until`
/// accepts (inclusive).
fn reports_until(child: &mut Child, until: impl Fn(&str) -> bool + Send + 'static) -> Vec<String> {
    let stdout = child.stdout.take().unwrap();
    guarded("the fixture's report", move || {
        let mut seen = Vec::new();
        for line in BufReader::new(stdout).lines() {
            let line = line.unwrap();
            // libtest's own `test ... ` prefix may precede the tag on its line.
            if let Some((_, rest)) = line.split_once(TAG) {
                let done = until(rest);
                seen.push(rest.to_owned());
                if done {
                    break;
                }
            }
        }
        seen
    })
}

/// A copy of a long-running console executable, in `dir` under `name`.
fn place_image(dir: &Path, name: &str) -> PathBuf {
    let system = std::env::var_os("SystemRoot").unwrap();
    let source = Path::new(&system).join("System32").join("PING.EXE");
    let to = dir.join(name);
    install_exe(&source, &to);
    to
}

/// A process running an image, ended when this is dropped.
struct Running {
    child: Child,
}

impl Running {
    /// Starts the image at `path` and returns once it is running.
    fn start(path: &Path) -> Self {
        let mut child = Command::new(path)
            .args(["-n", "3000", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(DETACHED_PROCESS)
            .spawn()
            .unwrap();
        assert!(
            child.try_wait().unwrap().is_none(),
            "{} must keep running",
            path.display()
        );
        Self { child }
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Ends the process and returns once it has ended.
    fn end(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.end();
    }
}

/// The processes whose image is one of `images`, by the file each is.
fn selected(images: &[&Path]) -> Vec<u32> {
    let images: Vec<PathBuf> = images.iter().map(|path| path.to_path_buf()).collect();
    yagura_os::install_dir::select_image_processes(&images).unwrap()
}

#[test]
fn files_are_told_apart_by_volume_and_file_id_not_by_name_or_content() {
    let root = TempDir::new("os-install", "same-file");
    let file = root.write_file("file.bin", "same bytes");
    let link = root.path().join("link.bin");
    std::fs::hard_link(&file, &link).unwrap();
    let copy = root.write_file("copy.bin", "same bytes");
    let missing = root.path().join("missing.bin");

    use yagura_os::install_dir::same_file;
    assert!(same_file(&file, &file), "a file is the same file as itself");
    assert!(same_file(&file, &link), "a hard link is the same file");
    assert!(same_file(&link, &file), "and so the other way round");
    assert!(
        !same_file(&file, &copy),
        "a copy with the same content is another file"
    );
    assert!(
        !same_file(&file, &missing),
        "a file that is not there is no file's twin"
    );
    assert!(
        !same_file(&missing, &missing),
        "a file that is not there is not the same as itself either"
    );
}

#[test]
fn processes_are_chosen_by_the_file_their_image_is_not_by_its_name() {
    let root = TempDir::new("os-install", "select");
    let dir_a = root.make_dir("a");
    let dir_b = root.make_dir("b");
    let image_a = place_image(&dir_a, "yagura-fixture.exe");
    let image_b = place_image(&dir_b, "yagura-fixture.exe");
    let alias_a = dir_a.join("alias.exe");
    std::fs::hard_link(&image_a, &alias_a).unwrap();
    let from_a = Running::start(&image_a);
    let from_alias = Running::start(&alias_a);
    let from_b = Running::start(&image_b);

    let of_a = selected(&[&image_a]);
    assert!(
        of_a.contains(&from_a.pid()),
        "the process run from the file is chosen: {of_a:?}"
    );
    assert!(
        of_a.contains(&from_alias.pid()),
        "so is the process run from another name of the same file: {of_a:?}"
    );
    assert!(
        !of_a.contains(&from_b.pid()),
        "a process run from a file of the same name in another directory is not: {of_a:?}"
    );

    let of_b = selected(&[&image_b]);
    assert!(of_b.contains(&from_b.pid()), "{of_b:?}");
    assert!(
        !of_b.contains(&from_a.pid()) && !of_b.contains(&from_alias.pid()),
        "the files of directory a are not the file of directory b: {of_b:?}"
    );

    let of_both = selected(&[&image_a, &image_b]);
    for pid in [from_a.pid(), from_alias.pid(), from_b.pid()] {
        assert!(
            of_both.contains(&pid),
            "{pid} runs one of them: {of_both:?}"
        );
    }
    assert!(
        !of_both.contains(&std::process::id()),
        "this process runs none of them"
    );

    use std::time::Duration;
    use yagura_os::install_dir::{end_image_processes, wait_image_processes_gone};
    let short = Duration::from_millis(300);
    let pids = |mut ids: Vec<u32>| {
        ids.sort_unstable();
        ids
    };
    let mut of_a_pids = vec![from_a.pid(), from_alias.pid()];
    of_a_pids.sort_unstable();

    let waited = wait_image_processes_gone(std::slice::from_ref(&image_a), short).unwrap();
    assert_eq!(
        pids(waited.unended),
        of_a_pids,
        "waiting reports at its limit the processes that still run the image, by file"
    );
    assert!(
        process_is_running(from_a.pid())
            && process_is_running(from_alias.pid())
            && process_is_running(from_b.pid()),
        "waiting ends none"
    );

    // Run as the system account. Only where this account can open that
    // process's token does the check tell a process of another account apart
    // from one it cannot open; waiting ends nothing either way.
    let system = std::env::var_os("SystemRoot").unwrap();
    let foreign = Path::new(&system).join("System32").join("wininit.exe");
    assert!(foreign.is_file(), "the system's own program is there");
    let waited = wait_image_processes_gone(&[foreign], short).unwrap();
    assert!(
        waited.unended.is_empty() && waited.unsent.is_empty(),
        "a process of another account is not the caller's to wait for: {waited:?}"
    );

    let ended = end_image_processes(std::slice::from_ref(&image_a), HANG_GUARD).unwrap();
    assert_eq!(
        ended,
        yagura_os::TreeEndRest::default(),
        "every process of the image was ended and seen to end"
    );
    yagura_test_support::process::wait_processes_gone_blocking(&of_a_pids, |left| {
        format!("{left:?} still runs after its image was ended")
    });
    assert!(
        process_is_running(from_b.pid()),
        "a process of a file of the same name in another directory is left alone"
    );
    let waited = wait_image_processes_gone(&[image_a], short).unwrap();
    assert_eq!(
        waited,
        yagura_os::TreeEndRest::default(),
        "nothing runs the image any more"
    );
}

#[test]
fn can_write_and_can_delete_answer_as_the_real_operations_do_and_change_nothing() {
    use yagura_os::install_dir::{can_delete, can_write};
    let root = TempDir::new("os-install", "open");
    let dir = root.make_dir("dir");

    // A file nothing runs.
    let idle = place_image(&dir, "idle.exe");
    let idle_bytes = std::fs::read(&idle).unwrap();
    assert!(can_write(&idle), "a file nothing runs can be written");
    assert!(can_delete(&idle), "a file nothing runs can be deleted");
    assert_eq!(
        std::fs::read(&idle).unwrap(),
        idle_bytes,
        "asking neither truncates nor deletes the file"
    );

    // An image under its one name: neither writable nor deletable. Opening
    // it for delete succeeds all the same, so the answer cannot be that of
    // the open.
    let held = place_image(&dir, "held.exe");
    let held_bytes = std::fs::read(&held).unwrap();
    let mut held_run = Running::start(&held);
    assert!(!can_write(&held), "a running image cannot be written");
    assert!(!can_delete(&held), "a running image cannot be deleted");
    assert!(held.exists(), "asking does not delete the file");
    assert_eq!(std::fs::read(&held).unwrap(), held_bytes);
    assert!(
        std::fs::remove_file(&held).is_err(),
        "the real delete of a running image fails, as can_delete said"
    );

    // An image with a second name: the other name can be deleted, and is.
    let linked = place_image(&dir, "linked.exe");
    let alias = dir.join("linked-alias.exe");
    std::fs::hard_link(&linked, &alias).unwrap();
    let mut linked_run = Running::start(&linked);
    assert!(
        !can_write(&alias),
        "the file is mapped whatever name it is opened by"
    );
    assert!(
        can_delete(&alias),
        "one of two names of a running image can be deleted"
    );
    assert!(alias.exists(), "asking does not delete the name");
    std::fs::remove_file(&alias)
        .expect("the real delete of that name succeeds, as can_delete said");
    assert!(
        !can_delete(&linked),
        "the last name of a running image cannot be deleted"
    );
    assert!(std::fs::remove_file(&linked).is_err());

    // Once the processes are gone, everything can be written and deleted.
    held_run.end();
    linked_run.end();
    for path in [&held, &linked] {
        assert!(
            can_write(path),
            "{} after its process ended",
            path.display()
        );
        assert!(
            can_delete(path),
            "{} after its process ended",
            path.display()
        );
    }
    std::fs::remove_file(&held).expect("the real delete succeeds, as can_delete said");
}

/// Asserts `old` is `image`'s name with `.old-<n>` after it, in the same
/// directory.
fn assert_retired_name(old: &Path, image: &Path) {
    assert_eq!(old.parent(), image.parent(), "{old:?} is beside {image:?}");
    let prefix = format!("{}.old-", image.file_name().unwrap().to_string_lossy());
    let name = old.file_name().unwrap().to_string_lossy().into_owned();
    let number = name
        .strip_prefix(&prefix)
        .unwrap_or_else(|| panic!("{name} must start with {prefix}"));
    assert!(
        !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()),
        "{name} must end in a number"
    );
}

#[test]
fn a_running_image_is_moved_aside_and_a_copy_of_it_is_put_under_its_name() {
    use yagura_os::install_dir::{can_delete, can_write, retire};
    let root = TempDir::new("os-install", "retire");
    let dir = root.make_dir("dir");
    let image = place_image(&dir, "yagura-mcp.exe");
    let original = std::fs::read(&image).unwrap();

    let mut first = Running::start(&image);
    let old_first = retire(&image).unwrap();
    assert_retired_name(&old_first, &image);
    assert!(
        old_first.exists(),
        "the running file is kept, under its new name"
    );
    assert_eq!(
        std::fs::read(&image).unwrap(),
        original,
        "the original name holds a copy of the same content"
    );
    assert!(
        process_is_running(first.pid()),
        "the process that ran the image runs on"
    );
    assert!(!can_write(&old_first), "the moved file is the running one");
    assert!(
        can_write(&image),
        "the copy under the name is not run by anyone"
    );
    assert!(
        selected(&[&old_first]).contains(&first.pid()),
        "the process is now found by the moved name's file"
    );
    assert!(
        !selected(&[&image]).contains(&first.pid()),
        "and not by the file under the original name"
    );

    // A second one while the first is still held takes another name.
    let mut second = Running::start(&image);
    let old_second = retire(&image).unwrap();
    assert_retired_name(&old_second, &image);
    assert_ne!(old_first, old_second, "a name in use is not taken again");
    assert!(old_first.exists() && old_second.exists() && image.exists());
    assert_eq!(std::fs::read(&image).unwrap(), original);

    first.end();
    second.end();
    assert!(can_delete(&old_first) && can_delete(&old_second));
}

#[test]
fn the_mode_is_update_only_when_the_marked_process_is_in_the_chain() {
    use yagura_os::install_dir::{InstallerMode, installer_mode, installer_mode_for_chain};
    // (process id, creation ticks) from the process itself up to its root.
    let chain = [(100_u32, 1_000_u64), (4242, 777_000_000), (8, 5)];
    assert_eq!(
        installer_mode_for_chain(Some("9999.1234"), &chain, false),
        InstallerMode::Update,
        "a mark that reads fine but a chain not read to its end cannot rule the marked process out"
    );

    assert_eq!(
        installer_mode(Some("4242.777000000"), &chain),
        InstallerMode::Update,
        "the marked process, by id and by start, is in the chain"
    );
    assert_eq!(
        installer_mode(Some("100.1000"), &chain),
        InstallerMode::Update,
        "the first of the chain"
    );
    assert_eq!(
        installer_mode(Some("8.5"), &chain),
        InstallerMode::Update,
        "the last of the chain"
    );
}

#[test]
fn the_mode_is_uninstall_for_every_mark_that_does_not_name_an_ancestor() {
    use yagura_os::install_dir::{InstallerMode, installer_mode, installer_mode_for_chain};
    let chain = [(100_u32, 1_000_u64), (4242, 777_000_000), (8, 5)];
    let uninstall = InstallerMode::Uninstall;

    for no_mark in [None, Some("4242"), Some("abc.1")] {
        assert_eq!(
            installer_mode_for_chain(no_mark, &chain, false),
            uninstall,
            "no mark or a broken one is no mark even when the chain was cut short: {no_mark:?}"
        );
    }

    assert_eq!(
        installer_mode(Some("4242.777000001"), &chain),
        uninstall,
        "the id of an ancestor with another start is another process that took the id"
    );
    assert_eq!(
        installer_mode(Some("4242.5"), &chain),
        uninstall,
        "the id of one ancestor with the start of another is no process of the chain"
    );
    assert_eq!(
        installer_mode(Some("4243.777000000"), &chain),
        uninstall,
        "a start of an ancestor under an id that is not in the chain"
    );
    assert_eq!(
        installer_mode(Some("9999.1234"), &chain),
        uninstall,
        "a process that is not in the chain"
    );
    assert_eq!(installer_mode(None, &chain), uninstall, "no mark at all");
    assert_eq!(
        installer_mode(Some("4242.777000000"), &[]),
        uninstall,
        "no chain to find the marked process in"
    );
    for broken in [
        "",
        "4242",
        "4242.",
        ".777000000",
        "4242.abc",
        "abc.777000000",
    ] {
        assert_eq!(
            installer_mode(Some(broken), &chain),
            uninstall,
            "a mark that does not read as <pid>.<ticks> is no mark: {broken:?}"
        );
    }
}

#[test]
fn a_process_reads_the_mode_from_the_mark_in_its_environment_and_its_own_chain_of_creators() {
    // This process is the grandparent of the process that answers: the mark
    // reaches it through an environment only its parent was given, and the
    // creator chain it walks is two steps long.
    let pid = std::process::id();
    let ticks: u64 = yagura_os::process_start(pid)
        .unwrap()
        .unwrap()
        .to_string()
        .parse()
        .unwrap();

    let asked = |mark: Option<String>| -> String {
        let mut relay = fixture("relay");
        match mark {
            Some(mark) => relay.env(MARK_ENV, mark),
            None => relay.env_remove(MARK_ENV),
        };
        let mut relay = relay.stdout(Stdio::piped()).spawn().unwrap();
        let seen = reports_until(&mut relay, |line| line.starts_with("mode="));
        let _ = relay.wait();
        seen.into_iter()
            .find(|line| line.starts_with("mode="))
            .unwrap_or_else(|| panic!("the relay reported no mode"))
    };

    assert_eq!(
        asked(Some(format!("{pid}.{ticks}"))),
        "mode=update",
        "the mark names this process, two creators up"
    );
    assert_eq!(
        asked(Some(format!("{pid}.{}", ticks + 1))),
        "mode=uninstall",
        "the same id under another start is not this process"
    );
    assert_eq!(asked(None), "mode=uninstall", "no mark");
}

#[test]
fn the_daemon_pipes_of_this_user_are_listed_by_their_name_and_the_server_of_one_is_found() {
    use yagura_os::install_dir::{daemon_endpoint_pipes, pipe_server_process_id};
    let user = WindowsIpc.current_user_id().unwrap();
    let instance = format!("tmp-os{}", std::process::id());
    let namespace =
        yagura_os::resolve_instance_from(Some(std::ffi::OsStr::new(&instance))).unwrap();
    let daemon_pipe = yagura_os::default_endpoint(&user, &namespace);
    let holder_pipe = yagura_os::holder_endpoint(
        &user,
        &namespace,
        Path::new(r"C:\yagura-test\holders"),
        "w1",
    )
    .unwrap();
    assert_ne!(daemon_pipe, holder_pipe);

    let mut host = fixture("pipes")
        .env(PIPES_ENV, format!("{daemon_pipe}\n{holder_pipe}"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let host_pid = host.id();
    reports_until(&mut host, |line| line == "ready");

    let listed = daemon_endpoint_pipes().unwrap();
    let server = pipe_server_process_id(&daemon_pipe);

    // End the host before judging, so a failed assert leaves nothing behind.
    drop(host.stdin.take());
    let _ = host.wait();

    assert!(
        listed.contains(&daemon_pipe),
        "the pipe named as a daemon's endpoint is listed: {listed:?}"
    );
    assert!(
        !listed.contains(&holder_pipe),
        "a holder's pipe, which has the daemon's name and more after it, is not a daemon's: {listed:?}"
    );
    assert_eq!(
        server,
        Some(host_pid),
        "the server of the pipe is the process that bound it, not this one"
    );
}

/// A copy of this test binary in `dir` as `name`, started as a program with a
/// window and returned once it has one.
fn start_window_program(dir: &Path, name: &str) -> (PathBuf, Running) {
    let image = dir.join(name);
    install_exe(&std::env::current_exe().unwrap(), &image);
    let mut command = Command::new(&image);
    command
        .args([
            libtest_name(module_path!(), FIXTURE).as_str(),
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(ROLE_ENV, "window")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(DETACHED_PROCESS);
    let mut child = command.spawn().unwrap();
    reports_until(&mut child, |line| line == "ready");
    (image, Running { child })
}

#[test]
fn the_gui_is_ended_through_the_restart_manager_by_the_file_its_process_runs() {
    use yagura_os::install_dir::shut_down_gui_images;
    let root = TempDir::new("os-install", "restart-manager");
    let dir = root.make_dir("dir");
    let (gui, mut gui_run) = start_window_program(&dir, "yagura-gui.exe");
    let (_other, other_run) = start_window_program(&dir, "other.exe");

    shut_down_gui_images(&[gui]).unwrap();

    yagura_test_support::process::wait_processes_gone_blocking(&[gui_run.pid()], |left| {
        format!("{left:?} still runs after the Restart Manager shut it down")
    });
    assert!(
        process_is_running(other_run.pid()),
        "a program running another file is left alone"
    );
    gui_run.end();
}

#[test]
fn shutting_down_an_image_nothing_runs_succeeds_and_ends_nothing() {
    use yagura_os::install_dir::shut_down_gui_images;
    let root = TempDir::new("os-install", "restart-manager-none");
    let dir = root.make_dir("dir");
    let idle = place_image(&dir, "yagura-gui.exe");
    let (_other, other_run) = start_window_program(&dir, "other.exe");

    shut_down_gui_images(&[idle]).expect("no process running the image is not a failure");
    assert!(
        process_is_running(other_run.pid()),
        "a program running another file is left alone"
    );
}

/// The window a GUI-like fixture has: a top-level window that agrees when the
/// session asks it to end and ends when the session does.
mod gui_window {
    use std::io::Write as _;

    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, PostQuitMessage,
        RegisterClassExW, WINDOW_EX_STYLE, WM_CLOSE, WM_ENDSESSION, WM_QUERYENDSESSION,
        WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
    };
    use windows::core::{PCWSTR, w};

    unsafe extern "system" fn window_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match message {
            WM_QUERYENDSESSION => LRESULT(1),
            WM_ENDSESSION if wparam.0 != 0 => std::process::exit(0),
            WM_CLOSE => {
                // SAFETY: only posts a quit message to this thread's own queue.
                unsafe { PostQuitMessage(0) };
                LRESULT(0)
            }
            // SAFETY: passes the window procedure's own arguments on unchanged.
            _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
        }
    }

    /// Creates the window, reports `ready` and serves its messages until it
    /// is closed.
    pub fn run() {
        // SAFETY: registers a class and creates a window that belong to this
        // thread, then runs this thread's own message loop.
        unsafe {
            let instance = GetModuleHandleW(PCWSTR::null()).expect("the module handle");
            let class = WNDCLASSEXW {
                cbSize: u32::try_from(std::mem::size_of::<WNDCLASSEXW>()).expect("size"),
                lpfnWndProc: Some(window_proc),
                hInstance: instance.into(),
                lpszClassName: w!("yagura_os_install_dir_fixture"),
                ..Default::default()
            };
            assert_ne!(RegisterClassExW(&class), 0, "register the window class");
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("yagura_os_install_dir_fixture"),
                w!("yagura os install_dir fixture"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                1,
                1,
                HWND(0),
                None,
                instance,
                None,
            );
            assert_ne!(window.0, 0, "create the window");
            super::report("ready");
            let mut message = MSG::default();
            while GetMessageW(&mut message, HWND(0), 0, 0).as_bool() {
                DispatchMessageW(&message);
            }
        }
        let _ = std::io::stdout().flush();
    }
}
