#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The processes made here are real ones this binary starts as its own
// fixtures (copies of an executable, or this binary again), so they are
// spawned directly.
#![allow(clippy::disallowed_methods)]

//! What the installer-side entry points of `yagura_os::install_dir` need from
//! Windows, called as the daemon's installer step calls them: telling files
//! apart by identity, choosing the processes that run a given image, asking
//! whether a file can be written or deleted without doing either, cutting the
//! names of a file that reach it from outside the install folder, reading who started the installer, listing the daemons'
//! pipes by name, and ending the GUI through the Restart Manager.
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
    yagura_os::install_dir::select_image_processes(&images)
        .unwrap()
        .iter()
        .map(|chosen| chosen.pid())
        .collect()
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

    // A directory is told by the same identity, whatever way it is written.
    let dir = root.make_dir("dir");
    let other_dir = root.make_dir("other-dir");
    let dir_written_otherwise =
        PathBuf::from(format!(r"\\?\{}", dir.to_string_lossy().to_uppercase()));
    assert!(same_file(&dir, &dir), "a directory is itself");
    assert!(
        same_file(&dir, &dir_written_otherwise),
        "a directory written in another case and with the extended prefix is the same one"
    );
    assert!(
        !same_file(&dir, &other_dir),
        "another directory is not the same one"
    );

    // Every name of a file, by what the OS says; each is the same file.
    use yagura_os::install_dir::file_names;
    let names = file_names(&file).unwrap();
    let mut leaves: Vec<String> = names
        .iter()
        .map(|name| name.file_name().unwrap().to_string_lossy().to_lowercase())
        .collect();
    leaves.sort();
    assert_eq!(
        leaves,
        ["file.bin", "link.bin"],
        "the file and its link, and nothing else: {names:?}"
    );
    for name in &names {
        assert!(
            same_file(name, &file),
            "{} is a name of the file",
            name.display()
        );
        assert!(
            !same_file(name, &copy),
            "{} is not a name of the copy",
            name.display()
        );
    }
    let names_of_copy = file_names(&copy).unwrap();
    assert_eq!(
        names_of_copy.len(),
        1,
        "a file with one name has one: {names_of_copy:?}"
    );
    assert!(
        same_file(&names_of_copy[0], &copy) && !same_file(&names_of_copy[0], &file),
        "and it is the copy's own"
    );
}

/// Whether this process runs with an elevated token.
fn this_process_is_elevated() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    // SAFETY: the pseudo handle of this process is always valid; the token
    // handle is closed on every path; `elevation` is a live local of the size
    // passed.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).unwrap();
        let mut elevation = TOKEN_ELEVATION::default();
        let mut size = 0u32;
        let read = GetTokenInformation(
            token,
            TokenElevation,
            Some(std::ptr::from_mut(&mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        );
        let _ = CloseHandle(token);
        read.unwrap();
        elevation.TokenIsElevated != 0
    }
}

/// The processes, by id and image file, that this account can open
/// (`PROCESS_QUERY_LIMITED_INFORMATION`) and read the image of, whose image
/// file can be identified, and whose user is not this account's: it reads as
/// another SID, or it cannot be read (a standard user opens a few service
/// processes, `audiodg.exe` among them, whose token it may not open; an
/// elevated one opens most). Read here by the OS's own calls, apart from the
/// code under test.
fn other_account_processes() -> Vec<(u32, PathBuf)> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows::core::PWSTR;

    fn user_of(process: HANDLE) -> Option<String> {
        // SAFETY: the handle is open for the call; the token handle is closed
        // on every path; the buffer is u64-aligned and as large as the size
        // the first call reports, and the SID is read within it.
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
            let mut size = 0u32;
            let _ = GetTokenInformation(token, TokenUser, None, 0, &mut size);
            let mut buffer = vec![0u64; (size as usize).div_ceil(8).max(1)];
            let read = GetTokenInformation(
                token,
                TokenUser,
                Some(buffer.as_mut_ptr().cast()),
                size,
                &mut size,
            );
            let _ = CloseHandle(token);
            read.ok()?;
            let sid = (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid;
            let mut raw = PWSTR::null();
            ConvertSidToStringSidW(sid, &mut raw).ok()?;
            let text = raw.to_string().ok();
            let _ = LocalFree(HLOCAL(raw.0.cast()));
            text
        }
    }

    let own = WindowsIpc.current_user_id().unwrap();
    let mut pids = Vec::new();
    // SAFETY: plain values in, a new handle out; `entry` is a live local with
    // its size set; the snapshot is closed after the walk.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..PROCESSENTRY32W::default()
        };
        let mut next = Process32FirstW(snapshot, &mut entry);
        while next.is_ok() {
            pids.push(entry.th32ProcessID);
            next = Process32NextW(snapshot, &mut entry);
        }
        let _ = CloseHandle(snapshot);
    }

    let mut found = Vec::new();
    for pid in pids {
        // SAFETY: the handle is closed before the next process; the buffer is
        // live for the call and `written` is its capacity going in.
        let image = unsafe {
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                continue;
            };
            let user = user_of(process);
            let mut buffer = vec![0u16; 32_768];
            let mut written = buffer.len() as u32;
            let name = QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                PWSTR(buffer.as_mut_ptr()),
                &mut written,
            )
            .ok()
            .map(|()| PathBuf::from(String::from_utf16_lossy(&buffer[..written as usize])));
            let _ = CloseHandle(process);
            match (user, name) {
                (Some(user), Some(name)) if user != own => name,
                (None, Some(name)) => name,
                _ => continue,
            }
        };
        if yagura_os::install_dir::same_file(&image, &image) {
            found.push((pid, image));
        }
    }
    found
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

    use yagura_os::install_dir::end_image_processes;
    let of_a_pids = vec![from_a.pid(), from_alias.pid()];

    // Processes this account can open and read the image of, but whose user is
    // not this account's or cannot be read: what the choice tells apart by the
    // user alone. (A process it cannot open at all is left alone before the
    // user is read, so it proves nothing.) The choice is by the image, so each
    // is asked for by its own. Where none exists the choice by user is not
    // measured: that is a failure for an elevated test process (which opens
    // most service processes), and said aloud for a standard user, whose
    // candidates depend on what happens to be running.
    let foreign = other_account_processes();
    if foreign.is_empty() {
        assert!(
            !this_process_is_elevated(),
            "no process of another account can be opened here, so the choice by user is not measured"
        );
        eprintln!(
            "NOT MEASURED: no process of another account can be opened by this standard user; the choice by user was skipped"
        );
    }
    for (pid, image) in &foreign {
        let chosen = selected(&[image]);
        assert!(
            !chosen.contains(pid),
            "{pid} runs {} for another account and is not the caller's to end: {chosen:?}",
            image.display()
        );
    }

    // The system's own program, which this account usually cannot open at all.
    let system = std::env::var_os("SystemRoot").unwrap();
    let wininit = Path::new(&system).join("System32").join("wininit.exe");
    assert!(wininit.is_file(), "the system's own program is there");
    let of_foreign = selected(&[&wininit]);
    assert!(
        of_foreign.is_empty(),
        "a process of another account is not the caller's to end: {of_foreign:?}"
    );
    assert!(
        process_is_running(from_a.pid())
            && process_is_running(from_alias.pid())
            && process_is_running(from_b.pid()),
        "choosing ends none"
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
    let left = selected(&[&image_a]);
    assert!(left.is_empty(), "nothing runs the image any more: {left:?}");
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
fn a_link_named_for_the_report_is_cut_off_and_the_install_folders_own_name_is_kept() {
    use yagura_os::install_dir::{HeldImages, can_delete, can_write, cut_off_links, same_file};
    let root = TempDir::new("os-install", "cut-off");
    let install = root.make_dir("install");
    let elsewhere = root.make_dir("elsewhere");
    let exe = place_image(&install, "yagura-daemon.exe");
    let original = std::fs::read(&exe).unwrap();
    // The report's name: another name of the same file in another folder, and
    // a name of it that is not the report's.
    let link = elsewhere.join("yagura-daemon.exe");
    std::fs::hard_link(&exe, &link).unwrap();
    let other_name = elsewhere.join("some-other-hook.exe");
    std::fs::hard_link(&exe, &other_name).unwrap();
    let mut run = Running::start(&link);

    // The folder to keep, written in another case and with the extended
    // prefix, so only the file it is can tell it from `install`.
    let keep = PathBuf::from(format!(r"\\?\{}", install.to_string_lossy().to_uppercase()));
    // The processes are chosen and held before any name is changed.
    let held = HeldImages::of(&exe).unwrap();
    let renamed = cut_off_links(held, &keep, "Yagura-Daemon.EXE");
    let cut = renamed.outcome();

    let uncut: Vec<&Path> = cut.uncut.iter().map(|one| one.path.as_path()).collect();
    assert!(uncut.is_empty(), "nothing is left uncut: {uncut:?}");
    assert_eq!(cut.cut.len(), 1, "one name is cut: {:?}", cut.cut);
    assert!(
        same_file(&cut.cut[0], &link),
        "the name cut is the link: {:?}",
        cut.cut
    );
    assert!(
        !same_file(&link, &exe),
        "the link's name is now another file than the install folder's"
    );
    assert_eq!(
        std::fs::read(&link).unwrap(),
        original,
        "that file is a copy, with the same content"
    );

    // The file the process runs is kept under a retired name beside the link.
    let retired: Vec<PathBuf> = std::fs::read_dir(&elsewhere)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("yagura-daemon.exe.old-")
        })
        .collect();
    assert_eq!(retired.len(), 1, "one retired name: {retired:?}");
    assert_retired_name(&retired[0], &link);
    assert!(
        process_is_running(run.pid()),
        "the process that ran the image runs on"
    );
    assert!(
        same_file(&retired[0], &exe) && !can_write(&retired[0]),
        "the retired name is the install folder's file, and something maps it"
    );

    // The install folder's own name is what it was: the same file as before
    // (the other name of that file still is it), not renamed, not retired.
    assert!(
        same_file(&exe, &other_name),
        "the install folder's name is still the file the other name is"
    );
    let in_install: Vec<String> = std::fs::read_dir(&install)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        in_install,
        ["yagura-daemon.exe"],
        "nothing was renamed or put in the install folder"
    );
    assert!(
        !cut.cut
            .iter()
            .any(|name| same_file(name.parent().unwrap(), &install)),
        "no name in the install folder is cut: {:?}",
        cut.cut
    );

    // Every name but the install folder's own can be deleted while the image
    // runs, the retired one too; the install folder's name is then the last.
    std::fs::remove_file(&retired[0])
        .expect("the name the process was started from goes while another name stays");
    std::fs::remove_file(&other_name).expect("so does a name that is not the report's");
    assert!(process_is_running(run.pid()), "deleting names ends nothing");
    assert!(
        !can_delete(&exe),
        "the install folder's name is now the last name of a running image"
    );

    // What was held before the names changed ends without any choice made
    // after them, and it was the process that mapped the file.
    let rest = renamed.end(&[], HANG_GUARD).unwrap();
    assert_eq!(
        rest,
        yagura_os::TreeEndRest::default(),
        "the held process was ended and seen to end"
    );
    yagura_test_support::process::wait_processes_gone_blocking(&[run.pid()], |left| {
        format!("{left:?} still runs after the held processes were ended")
    });
    assert!(
        can_write(&exe) && can_delete(&exe),
        "nothing maps the install folder's file any more"
    );
    run.end();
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
        installer_mode_for_chain(Some("4242.777000000"), &chain, false),
        InstallerMode::Update,
        "the marked process is in the chain however far the chain was read"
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
        installer_mode_for_chain(Some("4242.777000001"), &chain, false),
        uninstall,
        "an ancestor holding the marked id under another start rules the marked process out, \
         however far the chain was read"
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
fn the_daemon_pipes_of_this_user_are_listed_by_their_name() {
    use yagura_os::install_dir::daemon_endpoint_pipes;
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
    reports_until(&mut host, |line| line == "ready");

    let listed = daemon_endpoint_pipes().unwrap();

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
