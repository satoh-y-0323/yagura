// Starts the compiled `yagura-daemon` binary as a real child process: what a window's
// child sees in its environment is decided only by the real startup path.
#![allow(clippy::disallowed_methods)]

//! A real `yagura-daemon` process in a temp tree of its own, and a connection to it.
//!
//! The state root is redirected into the temp tree through the environment variables
//! the daemon resolves it from, and each daemon runs under an instance identifier of its
//! own, so a running daemon of the user is never reached.

use super::open_request::OpenRequest;
use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use yagura_daemon::fault_point::{self, FaultPoint};
use yagura_daemon::terminal_identity::launcher_terminal_names;
use yagura_os::{IpcTransport, PlatformIpc};
use yagura_protocol::{ClientMessage, DaemonMessage, WindowInfo};
use yagura_test_support::HANG_GUARD;
use yagura_test_support::ipc::{Connection, InstanceEndpoint, connect_with_retry};
use yagura_test_support::paths::{
    TempDir, redirect_base_dirs, redirected_state_base, redirected_state_home,
};

use super::bins::env_probe_path;
use super::{read_response, send, write_profile};

/// The `PATH` the daemon process itself is started with: short, so a probe line never
/// wraps far, and naming directories that need not exist.
pub fn daemon_base_dirs() -> Vec<PathBuf> {
    if cfg!(windows) {
        vec![PathBuf::from(r"C:\ypa"), PathBuf::from(r"C:\ypb")]
    } else {
        vec![PathBuf::from("/ypa"), PathBuf::from("/ypb")]
    }
}

pub fn daemon_bin() -> PathBuf {
    super::bins::daemon_exe()
}

pub fn shell_path() -> PathBuf {
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| OsString::from(r"C:\Windows"));
        Path::new(&root).join("System32").join("cmd.exe")
    } else {
        PathBuf::from("/bin/sh")
    }
}

static INSTANCE_COUNTER: AtomicU32 = AtomicU32::new(0);

/// A temp tree holding one daemon's whole world: its state, data and config roots, and
/// the profiles it launches from. Its instance's endpoint files go with it.
pub struct Sandbox {
    pub tree: TempDir,
    pub instance: String,
    pub state_home: PathBuf,
    pub profiles_dir: PathBuf,
    endpoint: InstanceEndpoint,
}

impl Sandbox {
    pub fn new(tag: &str) -> Self {
        let tree = TempDir::new("yagura-cli-test", tag);
        let state_home = redirected_state_home(&tree);
        let profiles_dir = tree.make_dir("profiles");
        let instance = format!(
            "cp{:x}{}",
            std::process::id(),
            INSTANCE_COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        Self {
            tree,
            endpoint: InstanceEndpoint::new(&instance),
            instance,
            state_home,
            profiles_dir,
        }
    }

    pub fn namespace(&self) -> yagura_os::InstanceNamespace {
        yagura_os::resolve_instance_from(Some(std::ffi::OsStr::new(&self.instance)))
            .expect("the generated instance identifier must be valid")
    }

    /// The instance's state root, derived the way the daemon derives it.
    pub fn state_root(&self) -> PathBuf {
        yagura_os::instance_dir(&redirected_state_base(&self.tree), &self.namespace())
    }

    /// The instance's report directory, derived the way the daemon derives it.
    pub fn report_dir(&self) -> PathBuf {
        let base = yagura_os::report_base_dir_from(
            Some(self.state_home.as_os_str()),
            Some(self.tree.make_dir("home").as_os_str()),
        )
        .expect("the redirected report base must resolve");
        yagura_daemon::config::report_dir(&base, &self.namespace())
    }

    /// The instance's data root (the session store's home), derived the way the daemon
    /// derives it from the variables [`Sandbox::start`] sets.
    pub fn data_root(&self) -> PathBuf {
        let primary = if cfg!(windows) {
            self.state_home.clone()
        } else {
            self.tree.make_dir("data")
        };
        let base = yagura_os::data_base_dir_from(
            Some(primary.as_os_str()),
            Some(self.tree.make_dir("home").as_os_str()),
        )
        .expect("the redirected data base must resolve");
        yagura_os::instance_dir(&base, &self.namespace())
    }

    /// The instance's config root, derived the same way as [`Sandbox::data_root`].
    pub fn config_root(&self) -> PathBuf {
        let primary = if cfg!(windows) {
            self.state_home.clone()
        } else {
            self.tree.make_dir("config")
        };
        let base = yagura_os::config_base_dir_from(
            Some(primary.as_os_str()),
            Some(self.tree.make_dir("home").as_os_str()),
        )
        .expect("the redirected config base must resolve");
        yagura_os::instance_dir(&base, &self.namespace())
    }

    /// The instance's holders folder, where each window's holder keeps its record.
    pub fn holders_dir(&self) -> PathBuf {
        self.state_root().join("holders")
    }

    /// The endpoint the instance's daemon serves, for a client to connect to.
    pub fn endpoint(&self) -> &str {
        self.endpoint.endpoint()
    }

    pub fn daemon_log(&self) -> String {
        std::fs::read_to_string(self.state_root().join("logs").join("daemon.log"))
            .unwrap_or_else(|err| format!("<no daemon log: {err}>"))
    }

    /// Starts the daemon `bin` with `args` the way a terminal would, with `launcher_env`
    /// laid over the fixed environment as the variables that terminal sets. Without
    /// `--profiles-dir` (`explicit_profiles` false) the daemon reads its profiles from its
    /// config root.
    fn spawn_daemon(
        &self,
        bin: &Path,
        launcher_env: &[(&str, &str)],
        explicit_profiles: bool,
        args: &[&str],
    ) -> Child {
        let mut command = Command::new(bin);
        if explicit_profiles {
            command.arg("--profiles-dir").arg(&self.profiles_dir);
        }
        command.args(args);
        command
            .env("YAGURA_INSTANCE", &self.instance)
            .env("YAGURA_SHELL", shell_path())
            // A terminal launch: on Unix the daemon then keeps the inherited environment
            // instead of replacing it with the login shell's.
            .env("TERM", "xterm-256color")
            .env(
                if cfg!(windows) { "Path" } else { "PATH" },
                std::env::join_paths(daemon_base_dirs()).expect("base dirs must join"),
            );
        for name in [
            "YAGURA_STORE_DB",
            "YAGURA_PLAYBOOK",
            "YAGURA_PROFILES_DIR",
            "YAGURA_DETECTION_DIR",
            "YAGURA_ROLES",
            "YAGURA_WINDOW_ID",
            "YAGURA_STATUS_TOKEN",
            "YAGURA_STATUS_TOKEN_OVERRIDE",
            "YAGURA_MCP_BRIDGE",
            // The level a case asks for, or the daemon's default.
            "YAGURA_LOG",
            fault_point::POINT_ENV,
            fault_point::SIGNAL_ENV,
            "NoDefaultCurrentDirectoryInExePath",
        ] {
            command.env_remove(name);
        }
        // Windows opened over IPC are what these tests drive, not the approval
        // gate, so the playbook lets them open and close; `--playbook` still overrides it.
        let playbook = self.tree.make_dir("playbook").join("playbook.toml");
        std::fs::write(
            &playbook,
            "[approval]\nauto_approve = [\"open_window\", \"close_window\"]\n",
        )
        .expect("write the sandbox playbook");
        command.env("YAGURA_PLAYBOOK", playbook);
        redirect_base_dirs(&mut command, &self.tree);
        // The terminal running the tests is not the launch under test.
        let runner_env: Vec<OsString> = std::env::vars_os().map(|(name, _)| name).collect();
        for name in launcher_terminal_names(runner_env.iter().map(OsString::as_os_str)) {
            command.env_remove(name);
        }
        command.envs(launcher_env.iter().copied());
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("failed to spawn the yagura-daemon binary")
    }

    pub async fn start(&self) -> RunningDaemon {
        self.start_from(&[]).await
    }

    /// [`Sandbox::start`] from a terminal that sets `launcher_env`.
    pub async fn start_from(&self, launcher_env: &[(&str, &str)]) -> RunningDaemon {
        self.start_from_with_args(launcher_env, &[]).await
    }

    /// [`Sandbox::start_from`] with `args` added to the daemon's command line.
    pub async fn start_from_with_args(
        &self,
        launcher_env: &[(&str, &str)],
        args: &[&str],
    ) -> RunningDaemon {
        self.connect_to(self.spawn_daemon(&daemon_bin(), launcher_env, true, args))
            .await
    }

    /// [`Sandbox::start`] with `point` armed: the daemon ends itself there, or
    /// its parcel writer fails while the file `signal` exists (see
    /// [`fault_point::FaultPoint`]). Without `signal` a failing writer never
    /// recovers.
    // The common module is built whole into the one test binary, whether or not
    // a test arms a fault point.
    #[allow(dead_code)]
    pub async fn start_at_fault(&self, point: FaultPoint, signal: Option<&Path>) -> RunningDaemon {
        let signal = signal.map(|path| {
            path.to_str()
                .expect("the fault signal path must be UTF-8")
                .to_string()
        });
        let mut env = vec![(fault_point::POINT_ENV, point.name())];
        if let Some(signal) = signal.as_deref() {
            env.push((fault_point::SIGNAL_ENV, signal));
        }
        self.start_from(&env).await
    }

    /// Starts the daemon with `point` armed, as [`Sandbox::start_at_fault`] does, and does
    /// not connect to it: for a point at which the daemon ends before it serves anyone, so
    /// no connection can be made to wait on. The process's end is read with
    /// [`UnconnectedDaemon::wait_for_end`].
    // As for `Sandbox::start_at_fault`.
    #[allow(dead_code)]
    pub fn spawn_at_fault(&self, point: FaultPoint, signal: Option<&Path>) -> UnconnectedDaemon {
        let signal = signal.map(|path| {
            path.to_str()
                .expect("the fault signal path must be UTF-8")
                .to_string()
        });
        let mut env = vec![(fault_point::POINT_ENV, point.name())];
        if let Some(signal) = signal.as_deref() {
            env.push((fault_point::SIGNAL_ENV, signal));
        }
        UnconnectedDaemon(self.spawn_daemon(&daemon_bin(), &env, true, &[]))
    }

    /// [`Sandbox::start`] with `args` added to the daemon's command line.
    pub async fn start_with_args(&self, args: &[&str]) -> RunningDaemon {
        self.start_from_with_args(&[], args).await
    }

    /// [`Sandbox::start`] with no `--profiles-dir`, so profiles come from the config root.
    pub async fn start_on_config_root(&self) -> RunningDaemon {
        self.connect_to(self.spawn_daemon(&daemon_bin(), &[], false, &[]))
            .await
    }

    /// [`Sandbox::start`] of the daemon executable at `bin` instead of the built one.
    pub async fn start_bin(&self, bin: &Path) -> RunningDaemon {
        self.connect_to(self.spawn_bin(bin)).await
    }

    /// Starts the daemon executable at `bin` as [`Sandbox::start_bin`] does, without
    /// connecting to it.
    pub fn spawn_bin(&self, bin: &Path) -> Child {
        self.spawn_daemon(bin, &[], true, &[])
    }

    /// Starts the built daemon from a terminal that sets `launcher_env`, without connecting
    /// to it.
    #[cfg(unix)]
    pub fn spawn_from(&self, launcher_env: &[(&str, &str)]) -> Child {
        self.spawn_daemon(&daemon_bin(), launcher_env, true, &[])
    }

    /// Runs the built daemon executable with `args` against this sandbox's instance, as a
    /// command such as `--shutdown` is run, without connecting to it.
    pub fn spawn_with_args(&self, args: &[&str]) -> Child {
        self.spawn_daemon(&daemon_bin(), &[], false, args)
    }

    async fn connect_to(&self, child: Child) -> RunningDaemon {
        let client = connect_with_retry(self.endpoint.endpoint()).await;
        RunningDaemon {
            child,
            client,
            holders: Some((self.holders_dir(), self.instance.clone())),
        }
    }

    pub fn write_probe_profile(&self, id: &str, command: &[&str], env_table: &str) {
        let argv: Vec<String> = command.iter().map(|arg| format!("'{arg}'")).collect();
        write_profile(
            &self.profiles_dir,
            id,
            &format!(
                "schema = 1\ndisplay_name = \"{id}\"\n\n[command]\ndefault = [{}]\n{env_table}",
                argv.join(", ")
            ),
        );
    }

    /// A profile whose window reports the variable `name` through `env_probe`.
    pub fn write_var_probe_profile(&self, id: &str, name: &str, env_table: &str) {
        let probe = env_probe_path();
        let probe = probe.to_str().expect("env_probe path must be UTF-8");
        self.write_probe_profile(id, &[probe, name], env_table);
    }
}

impl Drop for Sandbox {
    // Windows whose holders outlived every daemon of the instance are ended with it.
    fn drop(&mut self) {
        let _ = yagura_test_support::process::end_recorded_holders(
            &self.holders_dir(),
            Some(std::ffi::OsStr::new(&self.instance)),
        );
    }
}

/// A daemon process and a connection to it. Dropping it kills the process and then
/// ends the windows its holders' records name, since a holder may outlive its daemon.
pub struct RunningDaemon {
    child: Child,
    pub client: Connection,
    /// The holders folder and the instance of the windows ended on drop.
    holders: Option<(PathBuf, String)>,
}

impl Drop for RunningDaemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some((dir, instance)) = &self.holders {
            let _ =
                yagura_test_support::process::end_recorded_holders(dir, Some(instance.as_ref()));
        }
    }
}

/// A daemon process nothing is connected to. Dropping it kills the process, which leaves
/// its windows' holders to the sandbox's drop.
pub struct UnconnectedDaemon(Child);

impl Drop for UnconnectedDaemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl UnconnectedDaemon {
    /// Waits for the process to end and returns how it ended; [`HANG_GUARD`] only bounds
    /// the wait (see [`wait_for_end`]).
    #[allow(dead_code)]
    pub async fn wait_for_end(&mut self) -> ExitStatus {
        wait_for_end(&mut self.0, "the daemon started without a connection").await
    }
}

/// Waits for `child` to end and returns how it ended. The wait is for the process's end
/// itself, not a poll; [`HANG_GUARD`] only bounds it, killing `child` (named `what` in
/// the failure) when it runs out.
pub async fn wait_for_end(child: &mut Child, what: &str) -> ExitStatus {
    let pid = child.id();
    let handle = yagura_os::process_start(pid)
        .expect("the process's start must be readable")
        .and_then(|start| {
            yagura_os::ProcessHandle::open(pid, &start)
                .expect("the process must be openable while it runs")
        });
    // `None`: it has already exited, and only its status is left to read.
    if let Some(handle) = handle {
        let handle = std::sync::Arc::new(handle);
        let waiter = std::sync::Arc::clone(&handle);
        let ended = tokio::time::timeout(
            HANG_GUARD,
            tokio::task::spawn_blocking(move || waiter.wait()),
        )
        .await;
        if ended.is_err() {
            let _ = handle.kill();
            panic!("{what} (process {pid}) did not end within {HANG_GUARD:?}");
        }
    }
    child.wait().expect("the ended process must be waitable")
}

/// What a daemon started without a connection came to: it answered a window list, or its
/// process ended.
#[allow(dead_code)]
pub enum ListedOrEnded {
    Listed(Vec<WindowInfo>),
    Ended(ExitStatus),
}

impl Sandbox {
    /// Asks the daemon `daemon`, started without a connection, for its windows until a
    /// list satisfies `ready`, and returns that list; returns how the process ended if it
    /// ends first. A refused connection or one closed before an answer is taken up again
    /// after the process's end is read, so the outcome is what happened to the daemon, never
    /// a verdict from a wait running out: [`HANG_GUARD`] only bounds the whole wait, and
    /// running out of it fails the test.
    // As for `Sandbox::start_at_fault`.
    #[allow(dead_code)]
    pub async fn listed_or_ended(
        &self,
        daemon: &mut UnconnectedDaemon,
        ready: impl Fn(&[WindowInfo]) -> bool,
    ) -> ListedOrEnded {
        let deadline = tokio::time::Instant::now() + HANG_GUARD;
        let mut connection: Option<Connection> = None;
        loop {
            if let Some(status) = daemon
                .0
                .try_wait()
                .expect("the daemon's status must be readable")
            {
                return ListedOrEnded::Ended(status);
            }
            if connection.is_none() {
                connection = PlatformIpc::default()
                    .connect(self.endpoint.endpoint())
                    .await
                    .ok();
            }
            if let Some(open) = connection.as_mut() {
                let answered = tokio::time::timeout_at(deadline, window_list(open))
                    .await
                    .expect("the daemon neither answered a window list nor ended");
                match answered {
                    Some(windows) if ready(&windows) => return ListedOrEnded::Listed(windows),
                    Some(_) => {}
                    None => connection = None,
                }
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "the daemon neither answered a ready window list nor ended within {HANG_GUARD:?}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// The window list `connection` answers to a request, or `None` when the connection
/// closed before an answer.
async fn window_list(connection: &mut Connection) -> Option<Vec<WindowInfo>> {
    let frame = yagura_protocol::frame_encode(&yagura_protocol::encode_client_message(
        &ClientMessage::ListWindows,
    ));
    connection.write_all(&frame).await.ok()?;
    loop {
        let mut length = [0u8; 4];
        connection.read_exact(&mut length).await.ok()?;
        let mut body = vec![0u8; u32::from_le_bytes(length) as usize];
        connection.read_exact(&mut body).await.ok()?;
        if let DaemonMessage::WindowList { windows } =
            yagura_protocol::decode_daemon_message(&body).ok()?
        {
            return Some(windows);
        }
    }
}

impl RunningDaemon {
    /// Kills the daemon process outright and waits for it to be gone, leaving its
    /// windows' holders to whatever they do when their daemon goes away.
    pub fn kill_keeping_windows(mut self) {
        self.holders = None;
    }

    /// Waits for a daemon started by [`Sandbox::start_at_fault`] to end itself
    /// at its point, leaving its windows' holders as
    /// [`RunningDaemon::kill_keeping_windows`] does, and returns how it ended.
    /// The wait is for the process's end itself; [`HANG_GUARD`] only bounds
    /// it, killing the daemon when it runs out.
    // As for `Sandbox::start_at_fault`.
    #[allow(dead_code)]
    pub async fn wait_for_fault_end(mut self) -> ExitStatus {
        self.holders = None;
        wait_for_end(&mut self.child, "the daemon at its fault point").await
    }

    /// Whether the daemon's process has already ended, read without waiting.
    pub fn has_ended(&mut self) -> bool {
        self.child
            .try_wait()
            .expect("the daemon's status must be readable")
            .is_some()
    }

    pub async fn open_profile_window(&mut self, sandbox: &Sandbox, profile: &str) -> String {
        send(&mut self.client, &OpenRequest::profile(profile).message()).await;
        match read_response(&mut self.client).await {
            DaemonMessage::WindowOpened { window_id, .. } => window_id,
            other => panic!(
                "expected window_opened, got {other:?}; daemon log:\n{}",
                sandbox.daemon_log()
            ),
        }
    }

    /// Attaches this connection to `window_id`: its input then goes to that window.
    pub async fn attach(&mut self, window_id: &str) {
        send(
            &mut self.client,
            &ClientMessage::AttachView {
                window_id: window_id.to_string(),
                size: None,
            },
        )
        .await;
        match read_response(&mut self.client).await {
            DaemonMessage::Attached { .. } => {}
            other => panic!("expected attached, got {other:?}"),
        }
    }

    /// Types `command` as a line into the window `window_id`, which runs
    /// `window_client serve` (see [`ClientLog`]). It is attached input, so no
    /// message gate, composer or detection sees it.
    pub async fn type_command(&mut self, window_id: &str, command: &ClientCommand) {
        self.attach(window_id).await;
        send(
            &mut self.client,
            &ClientMessage::Text {
                text: format!("{}\r", command.line),
            },
        )
        .await;
    }

    /// Has the child of `window_id` (a `holder_child script` or an `echo_child
    /// --spawning`) start `window_client once` on `commands` as a child of its own,
    /// which writes to `log`. The request is one line of the child's input.
    pub async fn start_client_once(
        &mut self,
        window_id: &str,
        log: &ClientLog,
        commands: &[ClientCommand],
    ) {
        let commands_file = log.write_once_file(commands);
        let argv = [
            super::bins::window_client_path().display().to_string(),
            "once".to_string(),
            log.path().display().to_string(),
            commands_file.display().to_string(),
        ]
        .join("\n");
        let hex: String = argv.bytes().map(|byte| format!("{byte:02x}")).collect();
        self.attach(window_id).await;
        send(
            &mut self.client,
            &ClientMessage::Text {
                text: format!("{{{hex}}}\r"),
            },
        )
        .await;
    }

    /// Polls the window's output until `done` accepts it, then returns that output; callers
    /// join lines themselves when a long value may have wrapped.
    pub async fn output_until(
        &mut self,
        window_id: &str,
        what: &str,
        done: impl Fn(&str) -> bool,
    ) -> String {
        let deadline = tokio::time::Instant::now() + yagura_test_support::HANG_GUARD;
        let mut last = String::new();
        loop {
            send(
                &mut self.client,
                &ClientMessage::ReadOutput {
                    window_id: window_id.to_string(),
                    lines: Some(500),
                },
            )
            .await;
            if let DaemonMessage::WindowOutput { text, .. } = read_response(&mut self.client).await
            {
                last = text;
                if done(&last) {
                    return last;
                }
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for {what}; last output: {last:?}"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// What the `env_probe` child of `profile` (written by
    /// [`Sandbox::write_var_probe_profile`]) reports for `name`: `None` when unset.
    pub async fn probed_var(
        &mut self,
        sandbox: &Sandbox,
        profile: &str,
        name: &str,
    ) -> Option<String> {
        let window_id = self.open_profile_window(sandbox, profile).await;
        let marker = format!("<<{name}");
        let text = self
            .output_until(&window_id, "the variable report", |text| {
                text.rfind(&marker)
                    .is_some_and(|start| text[start..].contains(">>"))
            })
            .await;
        let start = text.rfind(&marker)? + marker.len();
        text[start..]
            .strip_prefix('=')
            .and_then(|rest| rest.split_once(">>"))
            .map(|(value, _)| value.to_string())
    }
}

/// How a `window_client` reads after it sends (see its `exchange` op); without a read it
/// only sends.
#[derive(Clone, Copy)]
pub enum ClientRead {
    One,
    Pong,
    Delivery,
    Frame,
    /// Sends and reads nothing, for a frame the daemon does not answer.
    Nothing,
}

impl ClientRead {
    fn name(self) -> &'static str {
        match self {
            Self::One => "one",
            Self::Pong => "pong",
            Self::Delivery => "delivery",
            Self::Frame => "frame",
            Self::Nothing => "none",
        }
    }
}

/// One command line for a `window_client` and the id its result lines carry.
pub struct ClientCommand {
    pub id: String,
    line: String,
}

/// The results file of a `window_client` and the commands asked of it. A result
/// is waited for by its command, in the order the client wrote them.
pub struct ClientLog {
    path: PathBuf,
    dir: PathBuf,
    next: u32,
    offset: usize,
    pending: HashMap<String, VecDeque<Value>>,
}

impl ClientLog {
    pub fn new(sandbox: &Sandbox, name: &str) -> Self {
        let dir = sandbox.tree.make_dir(&format!("client-{name}"));
        Self {
            path: dir.join("results.jsonl"),
            dir,
            next: 0,
            offset: 0,
            pending: HashMap::new(),
        }
    }

    /// The file the client appends its results to.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A connection name this log has not used, for the commands of one exchange.
    pub fn new_conn(&mut self) -> String {
        self.next += 1;
        format!("conn{}", self.next)
    }

    fn command(&mut self, mut body: Value) -> ClientCommand {
        self.next += 1;
        let id = format!("c{}", self.next);
        body["id"] = Value::String(id.clone());
        ClientCommand {
            id,
            line: body.to_string(),
        }
    }

    /// Sends `message` on the connection `conn`, then reads as `read` says.
    pub fn exchange(
        &mut self,
        conn: &str,
        message: &ClientMessage,
        read: ClientRead,
    ) -> ClientCommand {
        self.command(json!({
            "op": "exchange",
            "conn": conn,
            "message": serde_json::to_value(message).expect("a client message encodes"),
            "read": read.name(),
        }))
    }

    /// Sends the JSON `frame` as one frame on the connection `conn`, then reads.
    pub fn exchange_frame(&mut self, conn: &str, frame: &Value, read: ClientRead) -> ClientCommand {
        self.command(json!({
            "op": "exchange",
            "conn": conn,
            "frame": frame,
            "read": read.name(),
        }))
    }

    /// Drops the connection `conn`, as a door's process ending does.
    pub fn close(&mut self, conn: &str) -> ClientCommand {
        self.command(json!({ "op": "close", "conn": conn }))
    }

    /// Reads on the connection `conn` without sending.
    pub fn read(&mut self, conn: &str, read: ClientRead) -> ClientCommand {
        self.command(json!({ "op": "exchange", "conn": conn, "read": read.name() }))
    }

    /// Starts `argv` as a child the client keeps; its stdout lines are results
    /// of the returned command. `env` is set and `env_remove` removed first.
    pub fn keep(
        &mut self,
        argv: &[&str],
        env: &[(&str, &str)],
        env_remove: &[&str],
    ) -> ClientCommand {
        self.command(json!({
            "op": "keep",
            "argv": argv,
            "env": env,
            "env_remove": env_remove,
        }))
    }

    /// Writes `line` to the stdin of the child the command `target` kept.
    pub fn write(&mut self, target: &ClientCommand, line: &str) -> ClientCommand {
        self.command(json!({ "op": "write", "target": target.id, "line": line }))
    }

    /// Kills the child the command `target` kept.
    pub fn end(&mut self, target: &ClientCommand) -> ClientCommand {
        self.command(json!({ "op": "end", "target": target.id }))
    }

    /// Runs `argv` to its end as a child of the client.
    pub fn run(&mut self, argv: &[&str], stdin: Option<&str>) -> ClientCommand {
        self.command(json!({ "op": "run", "argv": argv, "stdin": stdin }))
    }

    fn write_once_file(&self, commands: &[ClientCommand]) -> PathBuf {
        let first = commands.first().map_or("", |command| command.id.as_str());
        let path = self.dir.join(format!("once-{first}.jsonl"));
        let text: String = commands
            .iter()
            .map(|command| format!("{}\n", command.line))
            .collect();
        std::fs::write(&path, text).expect("write the commands file");
        path
    }

    fn collect(&mut self) {
        let bytes = std::fs::read(&self.path).unwrap_or_default();
        let fresh = &bytes[self.offset.min(bytes.len())..];
        let Some(end) = fresh.iter().rposition(|&byte| byte == b'\n') else {
            return;
        };
        for line in fresh[..end].split(|&byte| byte == b'\n') {
            let value: Value = serde_json::from_slice(line)
                .unwrap_or_else(|err| panic!("a result line is JSON ({err}): {line:?}"));
            let id = value["id"].as_str().unwrap_or_default().to_owned();
            self.pending.entry(id).or_default().push_back(value);
        }
        self.offset += end + 1;
    }

    /// The next result line of `command`, waiting for it; an error the client
    /// itself reports fails the test.
    pub async fn result(&mut self, command: &ClientCommand) -> Value {
        let deadline = tokio::time::Instant::now() + HANG_GUARD;
        loop {
            self.collect();
            if let Some(value) = self
                .pending
                .get_mut(&command.id)
                .and_then(VecDeque::pop_front)
            {
                assert!(
                    value.get("error").is_none(),
                    "the window client failed {}: {value}",
                    command.line
                );
                return value;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "the window client never answered {}; it wrote {:?}",
                command.line,
                std::fs::read_to_string(&self.path).unwrap_or_default()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// The responses `command` read, as the client wrote them.
    pub async fn messages(&mut self, command: &ClientCommand) -> Vec<DaemonMessage> {
        let result = self.result(command).await;
        serde_json::from_value(result["messages"].clone())
            .unwrap_or_else(|err| panic!("the client's responses decode ({err}): {result}"))
    }

    /// The one response `command` read.
    pub async fn message(&mut self, command: &ClientCommand) -> DaemonMessage {
        let mut messages = self.messages(command).await;
        assert_eq!(messages.len(), 1, "one response was read: {messages:?}");
        messages.remove(0)
    }
}

/// A `window_client serve` the test started itself, as the child a stand-in
/// holder names: commands are lines on its stdin pipe. Killed on drop.
pub struct ClientProcess {
    child: Child,
}

impl ClientProcess {
    pub fn spawn(sandbox: &Sandbox, log: &ClientLog) -> Self {
        let child = Command::new(super::bins::window_client_path())
            .arg("serve")
            .arg(log.path())
            .env("YAGURA_INSTANCE", &sandbox.instance)
            .env_remove("YAGURA_WINDOW_ID")
            .env_remove("YAGURA_STATUS_TOKEN")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start window_client");
        Self { child }
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn command(&mut self, command: &ClientCommand) {
        let stdin = self
            .child
            .stdin
            .as_mut()
            .expect("the client's stdin is piped");
        writeln!(stdin, "{}", command.line).expect("write a command to the client");
        stdin.flush().expect("flush the client's stdin");
    }
}

impl Drop for ClientProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
