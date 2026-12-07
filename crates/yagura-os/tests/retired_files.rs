#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The processes made here are real ones started from copies of an executable
// the test places itself, so they are spawned directly.
#![allow(clippy::disallowed_methods)]

//! The names a file in use is moved aside under (`<name>.old-<n>`) and the
//! sweep that removes the moved-aside files nothing runs any more. Both work
//! on every platform: where a running executable can be replaced in place no
//! file is ever moved aside, and the sweep only removes what is there.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use yagura_test_support::paths::TempDir;

/// The names of the entries of `dir`.
fn entries(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

fn touch(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, name).unwrap();
    path
}

fn names(set: &[&str]) -> BTreeSet<String> {
    set.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn a_retired_name_is_the_file_name_with_old_and_a_number_and_is_never_one_in_use() {
    let root = TempDir::new("os-retired", "name");
    let dir = root.path();
    let file = touch(dir, "yagura-mcp.exe");

    let mut taken = BTreeSet::new();
    for round in 0..4 {
        let retired = yagura_os::retired_files::retired_path(&file);
        assert_eq!(
            retired.parent(),
            Some(dir),
            "round {round}: beside the file"
        );
        let name = retired.file_name().unwrap().to_string_lossy().into_owned();
        let number = name
            .strip_prefix("yagura-mcp.exe.old-")
            .unwrap_or_else(|| panic!("round {round}: {name} must be <name>.old-<n>"));
        assert!(
            !number.is_empty() && number.bytes().all(|byte: u8| byte.is_ascii_digit()),
            "round {round}: {name} must end in a number"
        );
        assert!(
            !retired.exists(),
            "round {round}: {name} is not a name in use"
        );
        touch(dir, &name);
        assert!(
            taken.insert(name),
            "round {round}: a name is not given twice"
        );
    }
}

#[test]
fn the_sweep_removes_the_retired_files_of_the_given_names_and_creates_and_touches_nothing_else() {
    let root = TempDir::new("os-retired", "sweep");
    let dir = root.path();
    for name in [
        "a.exe",
        "a.exe.old-1",
        "a.exe.old-2",
        "a.exe.old-10",
        "b.exe",
        "b.exe.old-1",
        "c.dll.old-1",
        "a.exe.old-x",
        "a.exe.old-",
        "a.exe.bak",
        "a.exe.old",
        "other.txt",
    ] {
        touch(dir, name);
    }

    yagura_os::retired_files::remove_unheld_retired(dir, &["a.exe", "b.exe"]).unwrap();

    assert_eq!(
        entries(dir),
        names(&[
            "a.exe",
            "b.exe",
            "c.dll.old-1",
            "a.exe.old-x",
            "a.exe.old-",
            "a.exe.bak",
            "a.exe.old",
            "other.txt",
        ]),
        "only <name>.old-<n> of the given names goes: the files themselves, \
         another name's, and anything else stay, and nothing new appears"
    );
    // A second sweep with nothing to remove is not a failure.
    yagura_os::retired_files::remove_unheld_retired(dir, &["a.exe", "b.exe"]).unwrap();
}

#[cfg(windows)]
mod held {
    use std::process::{Child, Command, Stdio};

    use yagura_test_support::paths::TempDir;
    use yagura_test_support::process::{install_exe, process_is_running};

    use super::{entries, names, touch};

    /// A process running the file `path`, ended when this is dropped.
    struct Running(Child);

    impl Running {
        fn start(path: &std::path::Path) -> Self {
            let child = Command::new(path)
                .args(["-n", "3000", "127.0.0.1"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            Self(child)
        }

        fn end(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            self.end();
        }
    }

    #[test]
    fn a_retired_file_a_process_still_runs_stays_until_the_process_ends() {
        let root = TempDir::new("os-retired", "held");
        let dir = root.path();
        let system = std::env::var_os("SystemRoot").unwrap();
        let ping = std::path::Path::new(&system)
            .join("System32")
            .join("PING.EXE");
        let held = dir.join("a.exe.old-1");
        install_exe(&ping, &held);
        touch(dir, "a.exe.old-2");
        let mut running = Running::start(&held);

        yagura_os::retired_files::remove_unheld_retired(dir, &["a.exe"])
            .expect("a file still held is left, not a failure");

        assert_eq!(
            entries(dir),
            names(&["a.exe.old-1"]),
            "the one nothing runs goes, the running one stays"
        );
        assert!(
            process_is_running(running.0.id()),
            "the sweep does not touch the process"
        );

        running.end();
        yagura_os::retired_files::remove_unheld_retired(dir, &["a.exe"]).unwrap();
        assert!(
            entries(dir).is_empty(),
            "once the process has ended the file is removed: {:?}",
            entries(dir)
        );
    }
}

#[cfg(unix)]
mod running_executable_is_replaceable {
    use std::process::{Child, Command, Stdio};

    use yagura_test_support::paths::TempDir;
    use yagura_test_support::process::{install_exe, process_is_running};

    use super::{entries, names, touch};

    struct Running(Child);

    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn with_an_executable_running_the_sweep_removes_the_retired_files_and_makes_none() {
        let root = TempDir::new("os-retired", "unix");
        let dir = root.path();
        let running_file = dir.join("a.exe");
        install_exe(std::path::Path::new("/bin/sleep"), &running_file);
        let running = Running(
            Command::new(&running_file)
                .arg("600")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        touch(dir, "a.exe.old-1");
        touch(dir, "a.exe.old-2");

        yagura_os::retired_files::remove_unheld_retired(dir, &["a.exe"]).unwrap();

        assert_eq!(
            entries(dir),
            names(&["a.exe"]),
            "a running executable can be replaced in place, so nothing is moved aside; \
             what was left over goes"
        );
        assert!(process_is_running(running.0.id()));
    }
}
