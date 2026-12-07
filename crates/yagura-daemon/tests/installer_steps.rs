#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The steps run as processes of their own, beside stand-in processes the test starts
// and ends itself; none of them is a window of a daemon.
#![allow(clippy::disallowed_methods)]

//! Integration test: `yagura-daemon --installer-step`, the command the installer
//! runs to find, stop and move aside what stands in the way of its files, and to
//! take the app's registrations out of the CLIs once it is gone.
//!
//! Every property is measured through the real daemon executable. A step runs in an
//! environment of its own: the base directories are redirected into the test's temp
//! tree (as `redirect_base_dirs` does for a daemon), `HOME` and `USERPROFILE` point
//! there, and `PATH` names one empty directory, so a bundled profile's row finds no
//! CLI and starts none. The test process's own environment is never changed.
//!
//! The stand-in processes are copies of a long-lived fixture placed under a shipped
//! name; a step chooses a process by the file its image is, not by what it does.
#![cfg(windows)]

use crate::common;

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use common::bins::{
    echo_child_command, echo_child_path, install_window_runtime, mcp_cli_stub_path,
};
use common::real_daemon::{Sandbox, daemon_bin, wait_for_end};
use common::{
    McpCliStubFixture, canonical_lower, image_path, mcp_cli_stub_profile_source, process_table,
    read_response, send, write_profile,
};
use yagura_os::install_dir::{INSTALLER_MARK_ENV, SHIPPED_FILE_NAMES};
use yagura_protocol::{ClientMessage, DaemonMessage};
use yagura_test_support::paths::{TempDir, redirect_base_dirs, strip_extended_length_prefix};
use yagura_test_support::process::{install_exe, profile_source};

// --- fixtures --------------------------------------------------------------

const DAEMON_EXE: &str = "yagura-daemon.exe";
const GUI_EXE: &str = "yagura-gui.exe";
const MCP_EXE: &str = "yagura-mcp.exe";
const HOLDER_EXE: &str = "yagura-holder.exe";

/// The upper bounds the installer hands a stop step, in the order of the flags.
const GRACES: [&str; 6] = [
    "--daemon-grace-ms",
    "5000",
    "--holder-grace-ms",
    "3000",
    "--image-grace-ms",
    "3000",
];

/// The TOML settings file, relative to the home, the fixture CLI keeps a row's
/// timeout in and the profile's owned entries are written to.
const SETTINGS_FILE: &str = ".stub/config.toml";

const CONFIRM_LINE: &str = "confirm = { tool_timeout_sec = \"/tool_timeout_sec\" }\n";

/// Entries a row owns in the settings file. A status read that rewrote them would
/// leave `hooks.state` there.
const OWNED_ENTRIES: &str = "\n[mcp_registration.toml_set.entries]\n\
                             under = [\"hooks\", \"state\"]\n\n\
                             [mcp_registration.toml_set.entries.default]\n\
                             'yagura-hook' = { trusted_hash = \"sha256:0\" }\n";

/// Variables of the test process's environment a step must not inherit: they name
/// an instance, a store or a mark of the user's own.
const NOT_INHERITED: [&str; 12] = [
    "YAGURA_INSTANCE",
    "YAGURA_STORE_DB",
    "YAGURA_PLAYBOOK",
    "YAGURA_PROFILES_DIR",
    "YAGURA_DETECTION_DIR",
    "YAGURA_ROLES",
    "YAGURA_WINDOW_ID",
    "YAGURA_STATUS_TOKEN",
    "YAGURA_STATUS_TOKEN_OVERRIDE",
    "YAGURA_MCP_BRIDGE",
    "YAGURA_LOG",
    "YAGURA_INSTALLER_PLUGINSDIR",
];

static STEP_COUNTER: AtomicU32 = AtomicU32::new(0);

/// How a step ended and what it wrote.
struct Outcome {
    code: Option<i32>,
    /// The lines of the result file; empty when none was written.
    lines: Vec<String>,
    stderr: String,
}

impl Outcome {
    /// The value of the first `key=value` line.
    fn value(&self, key: &str) -> Option<&str> {
        self.values(key).into_iter().next()
    }

    /// The values of every `key=value` line.
    fn values(&self, key: &str) -> Vec<&str> {
        self.lines
            .iter()
            .filter_map(|line| line.split_once('='))
            .filter(|(name, _)| *name == key)
            .map(|(_, value)| value)
            .collect()
    }

    fn describe(&self) -> String {
        format!(
            "exit {:?}; result {:?}; stderr {:?}",
            self.code, self.lines, self.stderr
        )
    }
}

/// A process kept alive by the stdin it holds open, ended when dropped.
struct StandIn(Child);

impl StandIn {
    fn run(image: &Path) -> Self {
        let child = Command::new(image)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("the stand-in process must start");
        Self(child)
    }

    fn is_running(&mut self) -> bool {
        self.0.try_wait().unwrap().is_none()
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn namespace_of(instance: &str) -> yagura_os::InstanceNamespace {
    yagura_os::resolve_instance_from(Some(OsStr::new(instance)))
        .expect("the instance identifier must be valid")
}

fn server_of(instance: &str) -> String {
    yagura_os::bridge_server_name(Some(instance))
}

/// `path` without the extended-length prefix canonicalizing adds, as a step is given it.
fn plain(path: &Path) -> PathBuf {
    strip_extended_length_prefix(&std::fs::canonicalize(path).unwrap())
}

fn lower(path: &Path) -> String {
    strip_extended_length_prefix(path)
        .to_string_lossy()
        .to_lowercase()
}

/// The processes running an image named `name` that lies in `dir`.
fn processes_running_from(dir: &Path, name: &str) -> Vec<u32> {
    let prefix = format!("{}\\", canonical_lower(dir));
    process_table()
        .into_iter()
        .filter(|row| row.image.eq_ignore_ascii_case(name))
        .filter(|row| image_path(row.pid).is_some_and(|path| lower(&path).starts_with(&prefix)))
        .map(|row| row.pid)
        .collect()
}

/// Every path below `root`, relative to it.
fn listing(root: &Path) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            found.insert(
                path.strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
            );
            if path.is_dir() {
                pending.push(path);
            }
        }
    }
    found
}

/// The names in `dir` that are `name` moved aside.
fn retired_copies(dir: &Path, name: &str) -> Vec<String> {
    let prefix = format!("{name}.old-");
    let mut found: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|entry| entry.starts_with(&prefix))
        .collect();
    found.sort();
    found
}

/// One temp tree: the world a step runs in, with the instances, install folders and
/// fixture CLI registry the cases place in it.
struct World {
    sandbox: Sandbox,
    /// Where the steps' result files and error output go, outside the tree a case
    /// lists.
    out: TempDir,
}

impl World {
    fn new(tag: &str) -> Self {
        let world = Self {
            sandbox: Sandbox::new(tag),
            out: TempDir::new("yagura-step-out", tag),
        };
        // Makes every base directory the steps' environment names, so that the
        // environment alone never changes a listing taken before a step.
        let _ = world.base_command();
        world
    }

    fn home(&self) -> PathBuf {
        self.sandbox.tree.make_dir("home")
    }

    fn base_command(&self) -> Command {
        let mut command = Command::new(daemon_bin());
        for name in NOT_INHERITED {
            command.env_remove(name);
        }
        command.env_remove(INSTALLER_MARK_ENV);
        redirect_base_dirs(&mut command, &self.sandbox.tree);
        let home = self.home();
        command
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("Path", self.sandbox.tree.make_dir("stub-bin"));
        command
    }

    /// Runs `step` against `dir` and reads what it wrote.
    async fn run_step(&self, step: &str, dir: &Path, extra: &[&str]) -> Outcome {
        self.run_step_with(step, dir, extra, |_| {}).await
    }

    /// [`World::run_step`] with `adjust` applied to the command before it starts.
    async fn run_step_with(
        &self,
        step: &str,
        dir: &Path,
        extra: &[&str],
        adjust: impl FnOnce(&mut Command),
    ) -> Outcome {
        let number = STEP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let result = self.out.path().join(format!("{step}-{number}.result"));
        let errors = self.out.path().join(format!("{step}-{number}.stderr"));
        let mut command = self.base_command();
        command
            .arg("--installer-step")
            .arg(step)
            .arg("--install-dir")
            .arg(dir)
            .arg("--result")
            .arg(&result)
            .args(extra)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(File::create(&errors).unwrap());
        adjust(&mut command);
        let mut child = command.spawn().expect("the daemon executable must start");
        let status = wait_for_end(&mut child, "the installer step").await;
        Outcome {
            code: status.code(),
            lines: std::fs::read_to_string(&result)
                .map(|text| text.lines().map(|line| line.trim().to_string()).collect())
                .unwrap_or_default(),
            stderr: std::fs::read_to_string(&errors).unwrap_or_default(),
        }
    }

    /// A folder in the tree holding the given files, each a copy of the executable.
    fn folder_with(&self, name: &str, files: &[(&str, PathBuf)]) -> PathBuf {
        let dir = plain(&self.sandbox.tree.make_dir(name));
        for (file, source) in files {
            install_exe(source, &dir.join(file));
        }
        dir
    }

    /// An install folder holding the built daemon beside what it needs to open a
    /// window.
    fn install_dir_with_daemon(&self, name: &str) -> PathBuf {
        let dir = self.folder_with(name, &[(DAEMON_EXE, daemon_bin())]);
        install_window_runtime(&dir);
        dir
    }

    fn write_echo_profile(&self) {
        write_profile(
            &self.sandbox.profiles_dir,
            "echo",
            &profile_source("Echo", &echo_child_command()),
        );
    }

    fn base_of(&self, base: impl Fn(Option<&OsStr>, Option<&OsStr>) -> Option<PathBuf>) -> PathBuf {
        base(
            Some(self.sandbox.state_home.as_os_str()),
            Some(self.home().as_os_str()),
        )
        .expect("the redirected base must resolve")
    }

    fn config_root_of(&self, instance: &str) -> PathBuf {
        let base = self.base_of(yagura_os::config_base_dir_from);
        yagura_os::instance_dir(&base, &namespace_of(instance))
    }

    fn report_dir_of(&self, instance: &str) -> PathBuf {
        let base = self.base_of(yagura_os::report_base_dir_from);
        yagura_daemon::config::report_dir(&base, &namespace_of(instance))
    }

    // --- the fixture CLI ---------------------------------------------------

    fn stub_state(&self) -> PathBuf {
        self.sandbox.tree.make_dir("stub-state")
    }

    /// Runs the fixture CLI against the registry; whether it exited 0.
    fn stub(&self, args: &[&str]) -> bool {
        Command::new(mcp_cli_stub_path())
            .args(args)
            .env("MCP_CLI_STUB_STATE_DIR", self.stub_state())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    }

    /// Whether the fixture CLI has a registration for `instance`'s server.
    fn is_registered(&self, instance: &str) -> bool {
        self.stub(&["mcp", "get", &server_of(instance)])
    }

    /// Registers `instance`'s server against `bridge` the way the CLI would: in its
    /// registry and in the settings file that holds the row's timeout.
    fn register(&self, instance: &str, bridge: &Path) {
        self.register_with_timeout(instance, bridge, 86400);
    }

    /// [`World::register`] with the settings file holding `timeout` seconds for
    /// the row's tool timeout instead of the value the row sets.
    fn register_with_timeout(&self, instance: &str, bridge: &Path, timeout: u64) {
        let server = server_of(instance);
        let bridge = bridge.to_str().unwrap();
        assert!(
            self.stub(&[
                "mcp",
                "add",
                &server,
                "--",
                bridge,
                "--for-instance",
                &server
            ]),
            "the fixture CLI must register {server}"
        );
        let settings = self.home().join(SETTINGS_FILE);
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
        let mut text = std::fs::read_to_string(&settings).unwrap_or_default();
        text.push_str(&format!(
            "[mcp_servers.{server}]\ncommand = '{bridge}'\ntool_timeout_sec = {timeout}\n\n"
        ));
        std::fs::write(&settings, text).unwrap();
    }

    /// Puts the fixture CLI's row in `instance`'s config root, where its own
    /// profiles are read from.
    fn give_row(&self, instance: &str) {
        let state = self.stub_state();
        let home = self.home();
        let fixture = McpCliStubFixture {
            state_dir: &state,
            toml_table_path: Some(SETTINGS_FILE),
            on_duplicate: None,
            log_path: None,
            home_dir: Some(&home),
        };
        let source = mcp_cli_stub_profile_source("Step row", &fixture)
            .replace(CONFIRM_LINE, &format!("{CONFIRM_LINE}{OWNED_ENTRIES}"));
        assert!(
            source.contains(OWNED_ENTRIES),
            "the row must carry its owned entries: {source}"
        );
        let profiles = self.config_root_of(instance).join("profiles");
        std::fs::create_dir_all(&profiles).unwrap();
        write_profile(&profiles, "step-row", &source);
    }
}

// =============================================================================
// Stopping what runs from the install folder
// =============================================================================

#[tokio::test]
async fn stop_install_ends_a_daemon_run_from_the_install_folder_with_its_window() {
    let world = World::new("step-stop-daemon");
    let dir = world.install_dir_with_daemon("install");
    world.write_echo_profile();
    let mut daemon = world.sandbox.start_bin(&dir.join(DAEMON_EXE)).await;
    daemon.open_profile_window(&world.sandbox, "echo").await;
    assert!(
        !processes_running_from(&dir, HOLDER_EXE).is_empty(),
        "control: the window runs in the holder installed beside the daemon"
    );

    let survey = world.run_step("survey", &dir, &[]).await;
    assert_eq!(survey.code, Some(0), "{}", survey.describe());
    assert_eq!(survey.value("servers"), Some("1"), "{}", survey.describe());
    assert_eq!(survey.value("windows"), Some("1"), "{}", survey.describe());
    assert_eq!(survey.value("gui"), Some("0"), "{}", survey.describe());

    let stopped = world.run_step("stop-install", &dir, &GRACES).await;

    assert_eq!(stopped.code, Some(0), "{}", stopped.describe());
    assert!(
        daemon.has_ended(),
        "the daemon run from the install folder must have been stopped; {}",
        stopped.describe()
    );
    for name in [DAEMON_EXE, HOLDER_EXE, "OpenConsole.exe"] {
        assert!(
            processes_running_from(&dir, name).is_empty(),
            "no {name} may still run from the install folder"
        );
    }
}

#[tokio::test]
async fn stop_install_leaves_a_daemon_run_from_another_folder_running() {
    let world = World::new("step-stop-other");
    let dir = world.install_dir_with_daemon("install");
    let other = world.install_dir_with_daemon("elsewhere");
    let mut daemon = world.sandbox.start_bin(&other.join(DAEMON_EXE)).await;

    let survey = world.run_step("survey", &dir, &[]).await;
    assert_eq!(survey.code, Some(0), "{}", survey.describe());
    assert_eq!(survey.value("servers"), Some("0"), "{}", survey.describe());
    let stopped = world.run_step("stop-install", &dir, &GRACES).await;

    assert_eq!(stopped.code, Some(0), "{}", stopped.describe());
    assert!(
        !daemon.has_ended(),
        "a daemon of another folder must not be stopped"
    );
    send(&mut daemon.client, &ClientMessage::GetDaemonHealth).await;
    assert!(
        matches!(
            read_response(&mut daemon.client).await,
            DaemonMessage::DaemonHealth { .. }
        ),
        "the daemon of another folder must still answer"
    );
}

#[tokio::test]
async fn an_image_of_the_daemon_that_serves_nothing_and_does_not_end_stays_and_is_named() {
    let world = World::new("step-stop-left");
    let dir = world.folder_with("install", &[(DAEMON_EXE, echo_child_path())]);
    let other = world.sandbox.tree.make_dir("elsewhere");
    let link = other.join(DAEMON_EXE);
    std::fs::hard_link(dir.join(DAEMON_EXE), &link).unwrap();
    let mut stand_in = StandIn::run(&link);
    let limited = [
        "--daemon-grace-ms",
        "5000",
        "--holder-grace-ms",
        "3000",
        "--image-grace-ms",
        "300",
    ];

    let outcome = world.run_step("stop-install", &dir, &limited).await;

    assert_eq!(outcome.code, Some(2), "{}", outcome.describe());
    assert!(
        outcome.values("left").contains(&DAEMON_EXE),
        "the file still run must be named: {}",
        outcome.describe()
    );
    assert!(
        stand_in.is_running(),
        "a process that is no server is never killed"
    );

    drop(stand_in);
    let after = world.run_step("stop-install", &dir, &limited).await;
    assert_eq!(
        after.code,
        Some(0),
        "control: with the process gone nothing is left; {}",
        after.describe()
    );
}

#[tokio::test]
async fn stop_install_moves_a_running_relay_aside_and_stop_uninstall_then_ends_it() {
    let world = World::new("step-relay");
    let dir = world.folder_with(
        "install",
        &[
            (DAEMON_EXE, echo_child_path()),
            (MCP_EXE, echo_child_path()),
        ],
    );
    let original = std::fs::read(dir.join(MCP_EXE)).unwrap();
    let mut relay = StandIn::run(&dir.join(MCP_EXE));

    let install = world.run_step("stop-install", &dir, &GRACES).await;

    assert_eq!(install.code, Some(0), "{}", install.describe());
    assert_eq!(
        std::fs::read(dir.join(MCP_EXE)).unwrap(),
        original,
        "the relay's name must stand again, with its content"
    );
    let retired = retired_copies(&dir, MCP_EXE);
    assert_eq!(
        retired.len(),
        1,
        "the running image is moved aside: {retired:?}"
    );
    assert!(relay.is_running(), "installing does not end a relay");

    let uninstall = world.run_step("stop-uninstall", &dir, &GRACES).await;

    assert_eq!(uninstall.code, Some(0), "{}", uninstall.describe());
    assert!(
        !relay.is_running(),
        "uninstalling ends the relay, run from the name it was moved aside to"
    );
    for entry in std::fs::read_dir(&dir).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let shipped = SHIPPED_FILE_NAMES
            .iter()
            .any(|shipped| name == *shipped || name.starts_with(&format!("{shipped}.old-")));
        if shipped {
            std::fs::remove_file(entry.path())
                .unwrap_or_else(|error| panic!("{name} must be deletable now: {error}"));
        }
    }
}

#[tokio::test]
async fn stop_update_moves_a_running_relay_aside_and_leaves_it_running() {
    let world = World::new("step-relay-update");
    let dir = world.folder_with(
        "install",
        &[
            (DAEMON_EXE, echo_child_path()),
            (MCP_EXE, echo_child_path()),
        ],
    );
    let mut relay = StandIn::run(&dir.join(MCP_EXE));

    let update = world.run_step("stop-update", &dir, &GRACES).await;

    assert_eq!(update.code, Some(0), "{}", update.describe());
    assert_eq!(retired_copies(&dir, MCP_EXE).len(), 1);
    assert!(
        relay.is_running(),
        "an update keeps the relay: a new daemon comes for it to reach"
    );
}

#[tokio::test]
async fn the_stop_steps_refuse_a_folder_without_the_daemon() {
    let world = World::new("step-stop-refuse");
    let with = world.folder_with("with-daemon", &[(DAEMON_EXE, echo_child_path())]);
    let without = world.folder_with("without-daemon", &[(MCP_EXE, echo_child_path())]);

    for step in ["stop-install", "stop-update", "stop-uninstall"] {
        let accepted = world.run_step(step, &with, &GRACES).await;
        assert_eq!(accepted.code, Some(0), "{step}: {}", accepted.describe());
        let refused = world.run_step(step, &without, &GRACES).await;
        assert_eq!(refused.code, Some(1), "{step}: {}", refused.describe());
    }
}

// =============================================================================
// The mode, and what a step leaves behind
// =============================================================================

#[tokio::test]
async fn the_mode_step_answers_uninstall_when_no_installer_mark_is_set() {
    let world = World::new("step-mode");
    let dir = world.install_dir_with_daemon("install");

    let outcome = world.run_step("mode", &dir, &[]).await;

    assert_eq!(outcome.code, Some(0), "{}", outcome.describe());
    assert_eq!(
        outcome.value("mode"),
        Some("uninstall"),
        "{}",
        outcome.describe()
    );
}

#[tokio::test]
async fn the_steps_that_only_read_or_find_nothing_create_no_instance_directory() {
    let world = World::new("step-no-directories");
    let dir = world.install_dir_with_daemon("install");
    let roots = [
        world.sandbox.state_home.clone(),
        world.sandbox.tree.make_dir("roaming"),
        world.home(),
    ];
    let before: Vec<BTreeSet<String>> = roots.iter().map(|root| listing(root)).collect();

    for step in ["mode", "survey", "stop-install"] {
        let extra: &[&str] = if step == "stop-install" { &GRACES } else { &[] };
        let outcome = world.run_step(step, &dir, extra).await;
        assert_eq!(outcome.code, Some(0), "{step}: {}", outcome.describe());
        let after: Vec<BTreeSet<String>> = roots.iter().map(|root| listing(root)).collect();
        assert_eq!(before, after, "{step} must not create a directory");
    }
}

// =============================================================================
// Taking the registrations out once the install folder is gone
// =============================================================================

#[tokio::test]
async fn unregister_removes_the_rows_that_point_into_the_install_folder_from_a_copy_of_the_materials()
 {
    let world = World::new("step-unregister");
    let dir = world.folder_with("install", &[(DAEMON_EXE, echo_child_path())]);
    let elsewhere = plain(&world.sandbox.tree.make_dir("elsewhere")).join(MCP_EXE);
    let (here, there, stale) = ("tmp-ua", "tmp-ub", "tmp-uc");
    for instance in [here, there, stale] {
        world.give_row(instance);
    }
    world.register(here, &dir.join(MCP_EXE));
    world.register(there, &elsewhere);
    // Same bridge, but the settings hold a timeout other than the row's.
    world.register_with_timeout(stale, &dir.join(MCP_EXE), 3600);
    let materials = world.out.make_dir("materials");
    let copied = world
        .run_step(
            "copy-materials",
            &dir,
            &["--materials", materials.to_str().unwrap()],
        )
        .await;
    assert_eq!(copied.code, Some(0), "{}", copied.describe());
    // The app's data goes with the uninstall, and so does the install folder's content.
    for instance in [here, there, stale] {
        std::fs::remove_dir_all(world.config_root_of(instance)).unwrap();
    }
    std::fs::remove_file(dir.join(DAEMON_EXE)).unwrap();

    let outcome = world
        .run_step(
            "unregister",
            &dir,
            &["--materials", materials.to_str().unwrap()],
        )
        .await;

    assert_eq!(outcome.code, Some(0), "{}", outcome.describe());
    assert!(
        !world.is_registered(here),
        "the registration that points into the install folder must be removed, under \
         its own instance's name"
    );
    assert!(
        !world.is_registered(stale),
        "a registration that names the install folder's bridge but differs in another \
         value still calls the removed executable, so it must be removed"
    );
    assert!(
        world.is_registered(there),
        "a registration that points somewhere else must stay"
    );
    let settings: toml::Table = std::fs::read_to_string(world.home().join(SETTINGS_FILE))
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        !settings.contains_key("hooks"),
        "reading a row's state must not rewrite the settings it owns: {settings}"
    );
    let servers = settings["mcp_servers"].as_table().unwrap();
    assert!(
        servers.contains_key(&server_of(there))
            && !servers.contains_key(&server_of(here))
            && !servers.contains_key(&server_of(stale)),
        "only the removed row's settings go: {settings}"
    );
}

#[tokio::test]
async fn unregister_does_nothing_while_the_install_folder_still_holds_the_daemon_or_the_gui() {
    let world = World::new("step-unregister-guard");
    let dir = world.folder_with("install", &[(DAEMON_EXE, echo_child_path())]);
    let instance = "tmp-ua";
    world.give_row(instance);
    world.register(instance, &dir.join(MCP_EXE));

    world.run_step("unregister", &dir, &[]).await;
    assert!(
        world.is_registered(instance),
        "the daemon is still installed: nothing may be removed"
    );

    std::fs::remove_file(dir.join(DAEMON_EXE)).unwrap();
    install_exe(&echo_child_path(), &dir.join(GUI_EXE));
    world.run_step("unregister", &dir, &[]).await;
    assert!(
        world.is_registered(instance),
        "the GUI is still installed: nothing may be removed"
    );

    std::fs::remove_file(dir.join(GUI_EXE)).unwrap();
    let outcome = world.run_step("unregister", &dir, &[]).await;
    assert_eq!(outcome.code, Some(0), "{}", outcome.describe());
    assert!(
        !world.is_registered(instance),
        "control: with neither left, the registration is removed from the materials found now"
    );
}

#[tokio::test]
async fn unregister_removes_the_report_copies_of_the_instances_it_unregistered_or_that_were_the_installed_daemon()
 {
    let world = World::new("step-unregister-copies");
    let dir = world.folder_with("install", &[(DAEMON_EXE, daemon_bin())]);
    world.write_echo_profile();
    let mut running = world.sandbox.start().await;
    running.open_profile_window(&world.sandbox, "echo").await;
    let serving = world.sandbox.instance.clone();
    let (unregistered, linked, unrelated) = ("tmp-ua", "tmp-ub", "tmp-uc");

    let own_exe = |instance: &str| world.report_dir_of(instance).join(DAEMON_EXE);
    let place = |instance: &str, name: &str, content: &[u8]| {
        std::fs::create_dir_all(world.report_dir_of(instance)).unwrap();
        std::fs::write(world.report_dir_of(instance).join(name), content).unwrap();
    };
    let old = |number: u32| format!("{DAEMON_EXE}.old-{number}");
    // An instance whose row is removed holds a copy of any content.
    world.give_row(unregistered);
    world.register(unregistered, &dir.join(MCP_EXE));
    place(unregistered, DAEMON_EXE, b"a copy of some version");
    place(unregistered, &old(1), b"moved aside");
    // An instance with no row of its own, whose copy was the installed daemon.
    place(linked, &old(2), b"moved aside");
    std::fs::hard_link(dir.join(DAEMON_EXE), own_exe(linked)).unwrap();
    // An instance whose copy only has the same content, and is another file.
    place(unrelated, &old(1), b"moved aside");
    install_exe(&daemon_bin(), &own_exe(unrelated));
    // An instance a daemon serves, its row pointing into the install folder as well.
    world.give_row(&serving);
    world.register(&serving, &dir.join(MCP_EXE));
    place(&serving, &old(1), b"moved aside");
    assert!(
        own_exe(&serving).exists(),
        "control: the running daemon prepared its own copy"
    );
    let materials = world.out.make_dir("materials");
    let materials_arg = ["--materials", materials.to_str().unwrap()];
    let copied = world.run_step("copy-materials", &dir, &materials_arg).await;
    assert_eq!(copied.code, Some(0), "{}", copied.describe());
    std::fs::remove_file(dir.join(DAEMON_EXE)).unwrap();

    let outcome = world.run_step("unregister", &dir, &materials_arg).await;

    assert_eq!(outcome.code, Some(0), "{}", outcome.describe());
    for gone in [
        own_exe(unregistered),
        world.report_dir_of(unregistered).join(old(1)),
        own_exe(linked),
        world.report_dir_of(linked).join(old(2)),
    ] {
        assert!(!gone.exists(), "{} must be removed", gone.display());
    }
    for kept in [
        own_exe(unrelated),
        world.report_dir_of(unrelated).join(old(1)),
        own_exe(&serving),
        world.report_dir_of(&serving).join(old(1)),
    ] {
        assert!(kept.exists(), "{} must stay", kept.display());
    }
    assert!(!running.has_ended(), "the serving daemon is left alone");
}
