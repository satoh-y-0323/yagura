#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// Starts the compiled `yagura-daemon` binary as a real child process against a daemon
// served in this process: what a CLI's hook sees is its stdout, its stderr and its exit
// code.
#![allow(clippy::disallowed_methods)]

//! Integration test: the `yagura-daemon` commands a CLI's hook runs to read a window's
//! inbox (`--deliver-context`, `--deliver-take`, `--deliver-wait`) and to tell the daemon
//! the CLI's session (`--report-session <pointer>`), and the one that prints what a
//! window's open left beside its credentials file without a daemon (`--print-answer`).
//!
//! Every spawn sets `YAGURA_INSTANCE` to an identifier of this test's own, so the endpoint
//! it connects to is the in-process daemon's and never a running daemon of the user, and
//! points the data, state and config base directories into a temporary directory.

use crate::common;
use crate::common::bins;
use crate::common::door_relay::{
    Printed, SpawnedRelay, claim_endpoint, relay_spawned_door, unique_instance,
};
use crate::common::open_request::OpenRequest;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use yagura_daemon::DaemonConfig;
use yagura_daemon::inbox::Parcel;
use yagura_test_support::paths::{TempDir, redirect_base_dirs, redirected_state_base};
use yagura_test_support::window_env::scrub;

use common::bins::echo_child_path;
use common::{Harness, VALID_TOKEN, approver_base_config, detection_config, unique_temp_dir};

const WINDOW_ID_VAR: &str = "YAGURA_WINDOW_ID";
const STATUS_TOKEN_VAR: &str = "YAGURA_STATUS_TOKEN";

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct Setup {
    h: Harness,
    instance: String,
    bases: TempDir,
    relays: Mutex<HashMap<u32, SpawnedRelay>>,
}

impl Setup {
    async fn start(tweak: impl FnOnce(&mut DaemonConfig)) -> Self {
        let instance = format!(
            "dlv{:x}{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let mut config = detection_config(&unique_temp_dir("deliver-cli"), approver_base_config());
        tweak(&mut config);
        let h = Harness::start_on_instance(&instance, config).await;
        Self {
            h,
            instance,
            bases: TempDir::new("yagura-deliver", "bases"),
            relays: Mutex::new(HashMap::new()),
        }
    }

    // An Unknown window is never pushed to, so the doors are measured on a
    // window whose transition to idle has been observed.
    async fn window(&self) -> String {
        let mut client = self.h.connect().await;
        self.h.open_idle_window(&mut client).await
    }

    fn command(&self, args: &[&str], window_id: Option<&str>, token: Option<&str>) -> Command {
        door_command(&self.instance, &self.bases, args, window_id, token)
    }

    async fn spawn(&self, args: &[&str], window_id: &str, token: &str) -> Child {
        let mut command = self.command(args, Some(window_id), Some(token));
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        self.spawn_command(command).await
    }

    /// Spawns the door `command` so that its connection reaches this daemon through a relay
    /// of the test's own, under an instance of the relay's.
    async fn spawn_command(&self, command: Command) -> Child {
        self.spawn_command_as(command, &unique_instance()).await
    }

    /// [`Self::spawn_command`] under the relay's instance `instance`.
    async fn spawn_command_as(&self, mut command: Command, instance: &str) -> Child {
        let accept = claim_endpoint(instance).await;
        let child = command
            .env("YAGURA_INSTANCE", instance)
            .spawn()
            .expect("spawn the yagura-daemon binary");
        let relay = relay_spawned_door(&self.h, accept, child.id(), Printed::Forward).await;
        self.relays.lock().unwrap().insert(child.id(), relay);
        child
    }

    async fn run(&self, args: &[&str], window_id: &str, token: &str) -> Output {
        let child = self.spawn(args, window_id, token).await;
        self.finish(child).await
    }

    /// Waits for the door's process and then for its relay, so that what the door sent has
    /// reached the daemon and the daemon has seen its connection end.
    async fn finish(&self, child: Child) -> Output {
        let pid = child.id();
        let output = tokio::task::spawn_blocking(move || {
            child.wait_with_output().expect("wait for the child")
        })
        .await
        .expect("join");
        let relay = self.relays.lock().unwrap().remove(&pid);
        if let Some(relay) = relay {
            relay.ended().await;
        }
        output
    }

    fn entry(&self, window_id: &str) -> std::sync::Arc<yagura_daemon::WindowEntry> {
        self.h.registry.get(window_id).expect("window exists")
    }

    fn deposit(&self, window_id: &str, key: &str, text: &str) {
        self.entry(window_id)
            .inbox()
            .deposit(Parcel::new(key, text));
    }

    async fn until(&self, what: &str, mut condition: impl FnMut() -> bool) {
        let deadline = tokio::time::Instant::now() + yagura_test_support::HANG_GUARD;
        while !condition() {
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for {what}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

/// The `yagura-daemon` binary run as a hook of `instance` with `args`, its data, state
/// and config bases under `bases`, and the window credentials in its environment that
/// `window_id` and `token` give.
fn door_command(
    instance: &str,
    bases: &TempDir,
    args: &[&str],
    window_id: Option<&str>,
    token: Option<&str>,
) -> Command {
    let mut command = Command::new(bins::daemon_exe());
    scrub(&mut command);
    command
        .args(args)
        .env("YAGURA_INSTANCE", instance)
        .env("YAGURA_LOG", "trace");
    redirect_base_dirs(&mut command, bases);
    if let Some(window_id) = window_id {
        command.env(WINDOW_ID_VAR, window_id);
    }
    if let Some(token) = token {
        command.env(STATUS_TOKEN_VAR, token);
    }
    command
}

fn out(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn err(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

// --- outside a window ---------------------------------------------------------

#[tokio::test]
async fn every_inbox_command_is_silent_and_succeeds_outside_a_window() {
    let setup = Setup::start(|_| {}).await;
    let token = "00112233445566778899aabbccddeeff";
    for args in [
        &["--deliver-context"][..],
        &["--deliver-take"],
        &["--deliver-wait"],
        &["--report-session", "/session_id"],
        &["--print-answer", "SessionStart"],
    ] {
        for (window_id, token) in [(None, None), (Some("w-1"), None), (None, Some(token))] {
            let output = setup
                .command(args, window_id, token)
                .stdin(Stdio::null())
                .output()
                .expect("spawn");
            assert!(
                output.status.success(),
                "{args:?} {window_id:?}: {:?}",
                output.status
            );
            assert!(
                output.stdout.is_empty() && output.stderr.is_empty(),
                "{args:?} must print nothing: {} / {}",
                out(&output),
                err(&output)
            );
        }
    }
}

// --- take and context through the process --------------------------------------

#[tokio::test]
async fn take_prints_the_parcels_on_stdout_and_exits_zero() {
    let setup = Setup::start(|_| {}).await;
    let id = setup.window().await;
    let deposited = setup
        .entry(&id)
        .inbox()
        .deposit_tracked(Parcel::new("a", "PARCEL-ALPHA"));
    let end = deposited.end.expect("the inbox must take the parcel in");
    let output = setup.run(&["--deliver-take"], &id, VALID_TOKEN).await;
    assert_eq!(output.status.code(), Some(0), "{}", err(&output));
    assert!(out(&output).contains("PARCEL-ALPHA"));
    assert!(output.stderr.is_empty());
    assert_eq!(setup.entry(&id).inbox().pending_count(), 0);
    // The door ended right after saying it printed; that still ends the parcel as taken.
    assert_eq!(
        tokio::time::timeout(yagura_test_support::HANG_GUARD, end)
            .await
            .expect("the depositor learns the end"),
        Ok(yagura_daemon::inbox::ParcelEnd::Taken)
    );

    let again = setup.run(&["--deliver-take"], &id, VALID_TOKEN).await;
    assert_eq!(again.status.code(), Some(0));
    assert!(again.stdout.is_empty() && again.stderr.is_empty());
}

#[tokio::test]
async fn context_prints_the_intro_and_the_pending_parcels() {
    let setup = Setup::start(|config| config.chat_intro = "WELCOME-INTRO".into()).await;
    let id = setup.window().await;
    setup.deposit(&id, "a", "PARCEL-ALPHA");
    let output = setup.run(&["--deliver-context"], &id, VALID_TOKEN).await;
    assert_eq!(output.status.code(), Some(0), "{}", err(&output));
    let text = out(&output);
    assert!(text.contains("WELCOME-INTRO") && text.contains("PARCEL-ALPHA"));
    assert_eq!(setup.entry(&id).inbox().pending_count(), 0);
}

#[tokio::test]
async fn a_wrong_token_prints_no_parcel_and_is_never_the_wake_exit_code() {
    let setup = Setup::start(|_| {}).await;
    let id = setup.window().await;
    setup.deposit(&id, "a", "PARCEL-ALPHA");
    for args in [&["--deliver-context"][..], &["--deliver-take"]] {
        let output = setup
            .run(args, &id, "ffffffffffffffffffffffffffffffff")
            .await;
        assert!(!out(&output).contains("PARCEL-ALPHA"));
        assert!(!err(&output).contains("PARCEL-ALPHA"));
        assert_ne!(output.status.code(), Some(2), "2 means wake in a hook");
    }
    assert_eq!(setup.entry(&id).inbox().pending_count(), 1);
}

// --- registered waits through the process ---------------------------------------

#[tokio::test]
async fn wait_ends_with_the_declared_stream_and_exit_code_when_a_parcel_arrives() {
    let setup = Setup::start(|_| {}).await;
    let id = setup.window().await;
    let child = setup.spawn(&["--deliver-wait"], &id, VALID_TOKEN).await;
    setup
        .until("the wait to be registered", || {
            setup.entry(&id).inbox().has_waiter()
        })
        .await;
    setup.deposit(&id, "a", "PARCEL-ALPHA");
    let output = setup.finish(child).await;
    assert_eq!(output.status.code(), Some(2));
    assert!(err(&output).contains("PARCEL-ALPHA"), "{}", err(&output));
    assert!(
        output.stdout.is_empty(),
        "the text goes to the declared stream only"
    );
}

#[tokio::test]
async fn a_second_wait_ends_the_first_silently_with_zero() {
    let setup = Setup::start(|_| {}).await;
    let id = setup.window().await;
    let first = setup.spawn(&["--deliver-wait"], &id, VALID_TOKEN).await;
    setup
        .until("the first wait", || setup.entry(&id).inbox().has_waiter())
        .await;
    let second = setup.spawn(&["--deliver-wait"], &id, VALID_TOKEN).await;

    let first = setup.finish(first).await;
    assert_eq!(first.status.code(), Some(0));
    assert!(first.stdout.is_empty() && first.stderr.is_empty());
    assert!(setup.entry(&id).inbox().has_waiter(), "the second stays");

    setup.deposit(&id, "a", "PARCEL-ALPHA");
    let second = setup.finish(second).await;
    assert_eq!(second.status.code(), Some(2));
    assert!(err(&second).contains("PARCEL-ALPHA"));
}

#[tokio::test]
async fn a_wait_killed_by_the_cli_is_dropped_by_the_daemon() {
    let setup = Setup::start(|_| {}).await;
    let id = setup.window().await;
    let mut child = setup.spawn(&["--deliver-wait"], &id, VALID_TOKEN).await;
    setup
        .until("the wait to be registered", || {
            setup.entry(&id).inbox().has_waiter()
        })
        .await;
    child.kill().expect("kill the wait");
    let _ = setup.finish(child).await;
    setup
        .until("the killed wait to be dropped", || {
            !setup.entry(&id).inbox().has_waiter()
        })
        .await;
}

#[tokio::test]
async fn a_wait_in_an_unknown_window_prints_nothing_while_the_window_cannot_be_pushed_to() {
    let dir = unique_temp_dir("deliver-cli-unknown");
    let setup = Setup::start({
        let dir = dir.clone();
        move |config| *config = detection_config(&dir, approver_base_config())
    })
    .await;
    // A definition is loaded but nothing matched: the window is Unknown.
    let id = setup
        .h
        .open(
            vec![echo_child_path().to_str().unwrap().into()],
            Some(common::CONTROL_DETECTION_NAME),
        )
        .await;
    setup.deposit(&id, "a", "PARCEL-ALPHA");
    let mut child = setup.spawn(&["--deliver-wait"], &id, VALID_TOKEN).await;
    setup
        .until("the wait to be registered", || {
            setup.entry(&id).inbox().has_waiter()
        })
        .await;
    assert_eq!(setup.entry(&id).inbox().pending_count(), 1);
    assert!(child.try_wait().unwrap().is_none(), "still waiting");
    child.kill().expect("kill the wait");
    let output = setup.finish(child).await;
    assert!(!out(&output).contains("PARCEL-ALPHA"));
    assert!(!err(&output).contains("PARCEL-ALPHA"));
}

// --- the door prints first, then says so -------------------------------------------------

/// A door whose output cannot be written never says it printed: what it took goes back to
/// the inbox, its depositor is not told it was taken, and the next door prints it.
#[tokio::test]
async fn a_take_door_that_cannot_print_puts_the_parcel_back_untold() {
    use yagura_daemon::inbox::ParcelEnd;

    let setup = Setup::start(|_| {}).await;
    let id = setup.window().await;
    let inbox = setup.entry(&id).inbox().clone();
    let deposited = inbox.deposit_tracked(Parcel::new("a", "PARCEL-ALPHA"));
    let mut end = deposited.end.expect("the inbox must take the parcel in");

    // A stdout whose reading end is already gone: the door's write fails.
    let (reader, writer) = std::io::pipe().expect("create a pipe");
    drop(reader);
    let mut command = setup.command(&["--deliver-take"], Some(&id), Some(VALID_TOKEN));
    command
        .stdin(Stdio::null())
        .stdout(writer)
        .stderr(Stdio::piped());
    let child = setup.spawn_command(command).await;
    let _ = setup.finish(child).await;

    let deadline = tokio::time::Instant::now() + yagura_test_support::HANG_GUARD;
    loop {
        if inbox.holds("a") {
            break;
        }
        match end.try_recv() {
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {}
            told => panic!("a parcel no door printed must not end: {told:?}"),
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the parcel the door could not print never came back"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        matches!(
            end.try_recv(),
            Err(tokio::sync::oneshot::error::TryRecvError::Empty)
        ),
        "its depositor is still waiting"
    );

    let next = setup.run(&["--deliver-take"], &id, VALID_TOKEN).await;
    assert!(out(&next).contains("PARCEL-ALPHA"), "{}", err(&next));
    assert_eq!(
        tokio::time::timeout(yagura_test_support::HANG_GUARD, end)
            .await
            .expect("the depositor learns the end"),
        Ok(ParcelEnd::Taken)
    );
}

/// A door goes on once its input's document has ended: a CLI that keeps stdin open after
/// writing the input does not hold the door back.
#[tokio::test]
async fn a_take_door_goes_on_once_its_input_has_ended_without_waiting_for_eof() {
    let setup = Setup::start(|_| {}).await;
    let id = setup.window().await;
    setup.deposit(&id, "a", "PARCEL-ALPHA");
    let mut command = setup.command(&["--deliver-take"], Some(&id), Some(VALID_TOKEN));
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = setup.spawn_command(command).await;
    let mut stdin = child.stdin.take().expect("stdin");
    stdin
        .write_all(br#"{"session_id":"s-1"}"#)
        .and_then(|()| stdin.flush())
        .expect("write the hook input");
    let output = tokio::time::timeout(yagura_test_support::HANG_GUARD, setup.finish(child))
        .await
        .expect("the door must end while its stdin is still open");
    drop(stdin);
    assert_eq!(output.status.code(), Some(0), "{}", err(&output));
    assert!(out(&output).contains("PARCEL-ALPHA"), "{}", err(&output));
}

// --- report_session through the process ------------------------------------------

/// Runs `--report-session pointer` with `stdin` written from a thread of its own, so a
/// child that stopped reading shows up as a failed write.
async fn report(setup: &Setup, id: &str, pointer: &str, stdin: Vec<u8>) -> Output {
    report_as(setup, id, pointer, stdin, &unique_instance()).await
}

/// [`report`] with the door under the relay's instance `instance`.
async fn report_as(
    setup: &Setup,
    id: &str,
    pointer: &str,
    stdin: Vec<u8>,
    instance: &str,
) -> Output {
    run_reading(setup, id, &["--report-session", pointer], stdin, instance).await
}

/// Runs the door `args` of the window `id` with `stdin`, which it reads whole.
async fn run_reading(
    setup: &Setup,
    id: &str,
    args: &[&str],
    stdin: Vec<u8>,
    instance: &str,
) -> Output {
    let mut command = setup.command(args, Some(id), Some(VALID_TOKEN));
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = setup.spawn_command_as(command, instance).await;
    let mut pipe = child.stdin.take().expect("stdin");
    let writer = std::thread::spawn(move || pipe.write_all(&stdin).and_then(|()| pipe.flush()));
    let output = setup.finish(child).await;
    writer
        .join()
        .expect("writer thread")
        .expect("the hook's CLI must be able to write all of its stdin");
    output
}

#[tokio::test]
async fn report_session_keeps_the_string_at_the_pointer() {
    let setup = Setup::start(|_| {}).await;
    let id = setup.window().await;
    let output = report(
        &setup,
        &id,
        "/session_id",
        br#"{"session_id":"abc-123","x":1}"#.to_vec(),
    )
    .await;
    assert_eq!(output.status.code(), Some(0), "{}", err(&output));
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
    assert_eq!(setup.entry(&id).session_id().as_deref(), Some("abc-123"));

    let output = report(&setup, &id, "/a/b", br#"{"a":{"b":"nested.7"}}"#.to_vec()).await;
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(setup.entry(&id).session_id().as_deref(), Some("nested.7"));
}

#[tokio::test]
async fn report_session_keeps_nothing_for_input_without_a_usable_value() {
    let setup = Setup::start(|_| {}).await;
    let id = setup.window().await;
    let too_long = format!(r#"{{"session_id":"{}"}}"#, "a".repeat(129));
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("not JSON", b"this is not json".to_vec()),
        ("empty", Vec::new()),
        ("no value at the pointer", br#"{"other":"abc"}"#.to_vec()),
        ("a number", br#"{"session_id":12345}"#.to_vec()),
        ("a space", br#"{"session_id":"has space"}"#.to_vec()),
        ("leading dash", br#"{"session_id":"-rf"}"#.to_vec()),
        ("a slash", br#"{"session_id":"a/b"}"#.to_vec()),
        ("too long", too_long.into_bytes()),
        ("empty string", br#"{"session_id":""}"#.to_vec()),
    ];
    for (what, stdin) in cases {
        let output = report(&setup, &id, "/session_id", stdin).await;
        assert_eq!(output.status.code(), Some(0), "{what}: {}", err(&output));
        assert!(
            output.stdout.is_empty() && output.stderr.is_empty(),
            "{what}: a hook prints nothing"
        );
        assert_eq!(setup.entry(&id).session_id(), None, "{what}");
    }
}

#[tokio::test]
async fn report_session_reads_all_of_a_large_stdin() {
    let setup = Setup::start(|_| {}).await;
    let id = setup.window().await;
    let padding = "p".repeat(1024 * 1024);

    let early = format!(r#"{{"session_id":"early-1","pad":"{padding}"}}"#);
    let output = report(&setup, &id, "/session_id", early.into_bytes()).await;
    assert_eq!(output.status.code(), Some(0), "{}", err(&output));
    assert_eq!(setup.entry(&id).session_id().as_deref(), Some("early-1"));
}

/// Makes `instance`'s log directory under `setup`'s state base, as its daemon would: a
/// client command only appends to a log its instance's daemon has made.
fn make_log_dir(setup: &Setup, instance: &str) -> PathBuf {
    let state_base = redirected_state_base(&setup.bases);
    let namespace = yagura_os::resolve_instance_from(Some(std::ffi::OsStr::new(instance)))
        .expect("a valid instance name");
    let log_dir = yagura_daemon::config::log_dir(&state_base, &namespace);
    std::fs::create_dir_all(&log_dir).expect("create the instance's log directory");
    yagura_os::secure_owned_dir(&state_base, &log_dir).expect("narrow the log directory");
    log_dir
}

#[tokio::test]
async fn neither_stdin_nor_the_session_value_nor_the_transcripts_path_is_logged_by_the_command() {
    let setup = Setup::start_with_profile(
        "\n[hook_events]\nStop = { transcript = \"/transcript_path\" }\n",
        |_| {},
    )
    .await;
    let id = setup.window().await;
    let instance = unique_instance();
    make_log_dir(&setup, &instance);
    let stdin =
        br#"{"session_id":"LOGPROBE-SESSION-1","prompt":"LOGPROBE-PROMPT-SECRET"}"#.to_vec();
    let output = report_as(&setup, &id, "/session_id", stdin, &instance).await;
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        setup.entry(&id).session_id().as_deref(),
        Some("LOGPROBE-SESSION-1")
    );
    let stdin = br#"{"transcript_path":"/LOGPROBE-PLACE/s.jsonl"}"#.to_vec();
    let args = ["--hook", PROFILE_ID, "Stop"];
    let output = run_reading(&setup, &id, &args, stdin, &instance).await;
    assert_eq!(output.status.code(), Some(0), "{}", err(&output));
    assert_eq!(
        setup
            .entry(&id)
            .transcript()
            .as_ref()
            .map(|path| path.as_str()),
        Some("/LOGPROBE-PLACE/s.jsonl")
    );
    let mut files = Vec::new();
    collect_files(setup.bases.path(), &mut files);
    assert!(
        files.iter().any(|path| path.ends_with("daemon.log")),
        "the command writes a log at trace level, so the scan below can see one: {files:?}"
    );
    for path in files {
        let mut bytes = Vec::new();
        std::fs::File::open(&path)
            .and_then(|mut file| file.read_to_end(&mut bytes))
            .expect("read a file the command wrote");
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !text.contains("LOGPROBE"),
            "{} logged a hook input",
            path.display()
        );
    }
}

#[tokio::test]
async fn a_door_whose_log_cannot_be_opened_prints_nothing_on_stderr() {
    let setup = Setup::start(|_| {}).await;
    let id = setup.window().await;
    let instance = unique_instance();
    // The log is a directory, so the door finds its instance's log place but cannot open it.
    std::fs::create_dir(make_log_dir(&setup, &instance).join("daemon.log"))
        .expect("put a directory where the log goes");
    let stdin = br#"{"session_id":"unlogged-1"}"#.to_vec();
    let output = report_as(&setup, &id, "/session_id", stdin, &instance).await;
    assert_eq!(output.status.code(), Some(0), "{}", err(&output));
    assert!(
        output.stdout.is_empty() && output.stderr.is_empty(),
        "a hook's output is its CLI's: {}",
        err(&output)
    );
    assert_eq!(setup.entry(&id).session_id().as_deref(), Some("unlogged-1"));
}

fn collect_files(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, found);
        } else {
            found.push(path);
        }
    }
}

// --- the doors answer as the window's profile says ------------------------------------
//
// The same doors, on a window opened from a profile that declares a `[delivery]` table:
// the profile's output form, limit, wake stream and wake exit replace the daemon's own
// defaults, which the windows above are measured against.

const PROFILE_ID: &str = "delivery-test";

impl Setup {
    /// A daemon whose only profile is `delivery-test`: `echo_child` bound to the control
    /// detection, with `delivery_lines` as its `[delivery]` table.
    async fn start_with_profile(
        delivery_lines: &str,
        tweak: impl FnOnce(&mut DaemonConfig),
    ) -> Self {
        let profiles_dir = unique_temp_dir("deliver-cli-profiles");
        std::fs::create_dir_all(&profiles_dir).expect("create the profiles directory");
        common::write_profile(
            &profiles_dir,
            PROFILE_ID,
            &format!(
                "schema = 1\ndisplay_name = \"Delivery Test\"\ndetection = \"{}\"\n\n\
                 [command]\ndefault = ['{}']\n\n[delivery]\n{delivery_lines}",
                common::CONTROL_DETECTION_NAME,
                echo_child_path().display(),
            ),
        );
        Self::start(move |config| {
            config.profiles_dir = Some(profiles_dir);
            config.host_os = yagura_daemon::profile::ProfileOs::host();
            config.program_lookup = common::empty_lookup();
            config.program_is_executable = |path| path.is_file();
            config.default_shell = None;
            tweak(config);
        })
        .await
    }

    /// Opens a window from the profile and returns it once it is idle, so that a push to it
    /// is allowed.
    async fn profile_window(&self) -> String {
        let mut client = self.h.connect().await;
        common::send(&mut client, &OpenRequest::profile(PROFILE_ID).message()).await;
        let id = match common::read_response(&mut client).await {
            yagura_protocol::DaemonMessage::WindowOpened { window_id, .. } => window_id,
            other => panic!("expected window_opened, got {other:?}"),
        };
        self.h.write_input(&id, common::READY_MARKER).await;
        common::wait_until_status(&mut client, &id, yagura_protocol::WindowStatus::Idle).await;
        id
    }
}

fn json_out(output: &Output) -> serde_json::Value {
    serde_json::from_str(out(output).trim())
        .unwrap_or_else(|err| panic!("stdout must be one JSON document ({err}): {}", out(output)))
}

const SYSTEM_MESSAGE_TEMPLATE: &str =
    r#"output = '{"injectSteps":[{"systemMessage":{"systemMessage":{text}}}]}'"#;

#[tokio::test]
async fn a_json_template_in_the_profile_shapes_what_take_prints() {
    let setup = Setup::start_with_profile(SYSTEM_MESSAGE_TEMPLATE, |_| {}).await;
    let id = setup.profile_window().await;
    // Quotes, a backslash, a line break and the template's own slot names: none of it is
    // special to the embedding.
    let text = "say \"hi\"\\ now\nline two {text} {session}";
    setup.deposit(&id, "a", text);

    let output = setup.run(&["--deliver-take"], &id, VALID_TOKEN).await;

    assert_eq!(output.status.code(), Some(0), "{}", err(&output));
    assert_eq!(
        json_out(&output),
        serde_json::json!({"injectSteps": [{"systemMessage": {"systemMessage": text}}]})
    );
    assert!(output.stderr.is_empty());
}

#[tokio::test]
async fn a_json_template_in_the_profile_shapes_what_context_prints() {
    let setup = Setup::start_with_profile(SYSTEM_MESSAGE_TEMPLATE, |config| {
        config.chat_intro = "WELCOME-INTRO".into();
    })
    .await;
    let id = setup.profile_window().await;
    setup.deposit(&id, "a", "PARCEL-ALPHA");

    let output = setup.run(&["--deliver-context"], &id, VALID_TOKEN).await;

    assert_eq!(output.status.code(), Some(0), "{}", err(&output));
    let document = json_out(&output);
    let text = document["injectSteps"][0]["systemMessage"]["systemMessage"]
        .as_str()
        .unwrap_or_else(|| panic!("the text is embedded as a JSON string: {document}"));
    assert!(
        text.starts_with("WELCOME-INTRO") && text.contains("PARCEL-ALPHA"),
        "{text:?}"
    );
}

#[tokio::test]
async fn the_profiles_limit_caps_one_answer_and_the_rest_comes_with_the_next() {
    let setup = Setup::start_with_profile("max_bytes = 20", |config| {
        config.chat_intro = String::new();
    })
    .await;
    let id = setup.profile_window().await;
    setup.deposit(&id, "a", "AAAAAAAAAAAAAAA");
    setup.deposit(&id, "b", "BBBBBBBBBBBBBBB");

    let first = setup.run(&["--deliver-take"], &id, VALID_TOKEN).await;
    assert_eq!(first.status.code(), Some(0), "{}", err(&first));
    assert!(out(&first).contains("AAAAAAAAAAAAAAA"), "{}", out(&first));
    assert!(
        !out(&first).contains('B'),
        "the second parcel does not fit within the profile's 20 bytes: {}",
        out(&first)
    );

    let second = setup.run(&["--deliver-take"], &id, VALID_TOKEN).await;
    assert!(out(&second).contains("BBBBBBBBBBBBBBB"), "{}", out(&second));
    assert!(!out(&second).contains('A'));
}

#[tokio::test]
async fn a_parcel_longer_than_the_profiles_limit_is_turned_away_at_the_inbox() {
    let setup = Setup::start_with_profile("max_bytes = 20", |config| {
        config.chat_intro = String::new();
    })
    .await;
    let id = setup.profile_window().await;

    let turned_away = setup
        .entry(&id)
        .inbox()
        .deposit(Parcel::new("long", "L".repeat(21)));

    assert_eq!(
        turned_away.len(),
        1,
        "the profile's limit, not the daemon's"
    );
    assert_eq!(setup.entry(&id).inbox().pending_count(), 0);
}

#[tokio::test]
async fn the_profiles_wake_stream_and_exit_code_end_a_wait() {
    let setup = Setup::start_with_profile(
        "wake = \"wait\"\nwake_stream = \"stdout\"\nwake_exit = 3\n",
        |_| {},
    )
    .await;
    let id = setup.profile_window().await;
    let child = setup.spawn(&["--deliver-wait"], &id, VALID_TOKEN).await;
    setup
        .until("the wait to be registered", || {
            setup.entry(&id).inbox().has_waiter()
        })
        .await;

    setup.deposit(&id, "a", "PARCEL-ALPHA");

    let output = setup.finish(child).await;
    assert_eq!(output.status.code(), Some(3), "{}", err(&output));
    assert!(out(&output).contains("PARCEL-ALPHA"), "{}", out(&output));
    assert!(
        output.stderr.is_empty(),
        "the text goes to the stream the profile names only: {}",
        err(&output)
    );
}

#[tokio::test]
async fn a_window_the_profile_did_not_open_keeps_the_daemons_defaults() {
    let setup = Setup::start_with_profile("max_bytes = 20\nwake_exit = 3\n", |_| {}).await;
    // Opened by argv, not from the profile: the profile's table does not apply to it.
    let id = setup.window().await;
    setup.deposit(&id, "a", "AAAAAAAAAAAAAAA");
    setup.deposit(&id, "b", "BBBBBBBBBBBBBBB");

    let output = setup.run(&["--deliver-take"], &id, VALID_TOKEN).await;

    assert!(
        out(&output).contains("AAAAAAAAAAAAAAA") && out(&output).contains("BBBBBBBBBBBBBBB"),
        "{}",
        out(&output)
    );
}

// --- the answer door -------------------------------------------------------------

/// What a window's open leaves beside its credentials file for the answer door to print:
/// bytes a shell or a code page would change, so only a copy byte for byte equals them.
const ANSWER: &str = "{\"hookSpecificOutput\":{\"hookEventName\":\"SessionStart\",\
     \"watchPaths\":[\"C:/a b/\\\"q\\\"/yagura_wake\"]}}\n\u{3042}";

/// Runs `command` with `stdin` written to it from a thread of its own, returning what it
/// printed and whether all of `stdin` was taken.
fn run_with_stdin(mut command: Command, stdin: Vec<u8>) -> (Output, std::io::Result<()>) {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn the yagura-daemon binary");
    let mut input = child.stdin.take().expect("piped stdin");
    let writer = std::thread::spawn(move || input.write_all(&stdin));
    let output = child.wait_with_output().expect("wait for the door");
    let written = writer.join().expect("the stdin writer must not panic");
    (output, written)
}

/// `--credentials <file> --print-answer <name>` prints the file `answer-<name>` beside a
/// credentials file that reads as credentials, byte for byte, takes all of its input and
/// ends with 0, while no daemon serves its instance: it asks the daemon nothing. It prints
/// nothing for a name without such a file, for a name failing the check a `--hook` event
/// name passes, or beside a file that does not read as credentials, even when its
/// environment holds credentials; without credentials it is silent and ends with 0.
#[test]
fn the_answer_door_prints_the_answer_beside_its_credentials_file_with_no_daemon_there() {
    let tree = TempDir::new("yagura-deliver", "answer-door");
    let bases = TempDir::new("yagura-deliver", "answer-door-bases");
    // No daemon serves this instance, so a door that asked one would get no answer.
    let instance = format!(
        "ans{:x}{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    let token = "00112233445566778899aabbccddeeff";
    let folder = tree.make_dir("window");
    let credentials = folder.join("credentials.json");
    std::fs::write(
        &credentials,
        format!("{{\"window_id\":\"w-answer\",\"token\":\"{token}\"}}"),
    )
    .unwrap();
    std::fs::write(folder.join("answer-SessionStart"), ANSWER).unwrap();
    // A folder a `..` in a name could step back out through.
    std::fs::create_dir_all(folder.join("answer-x")).unwrap();
    let too_long = "a".repeat(65);
    std::fs::write(folder.join(format!("answer-{too_long}")), ANSWER).unwrap();
    let unread = tree.make_dir("unread");
    let not_credentials = unread.join("credentials.json");
    std::fs::write(&not_credentials, "not credentials").unwrap();
    std::fs::write(unread.join("answer-SessionStart"), ANSWER).unwrap();

    let door = |file: &Path, name: &str, env: bool| {
        let file = file.to_str().expect("a UTF-8 path");
        let args = ["--credentials", file, "--print-answer", name];
        if env {
            door_command(&instance, &bases, &args, Some("w-answer"), Some(token))
        } else {
            door_command(&instance, &bases, &args, None, None)
        }
    };

    let input = vec![b'{'; 1 << 20];
    let (printed, taken) = run_with_stdin(door(&credentials, "SessionStart", false), input);
    assert!(taken.is_ok(), "the door takes all of its input: {taken:?}");
    assert_eq!(printed.status.code(), Some(0), "stderr: {}", err(&printed));
    assert_eq!(
        out(&printed),
        ANSWER,
        "the door prints the answer beside its credentials file byte for byte; stderr: {}",
        err(&printed)
    );

    let (missing, _) = run_with_stdin(door(&credentials, "CwdChanged", false), Vec::new());
    assert_eq!(missing.status.code(), Some(0), "stderr: {}", err(&missing));
    assert!(
        missing.stdout.is_empty(),
        "a name without an answer prints nothing: {}",
        out(&missing)
    );

    for name in [
        "x/../answer-SessionStart",
        "x\\..\\answer-SessionStart",
        too_long.as_str(),
    ] {
        let (stepped, _) = run_with_stdin(door(&credentials, name, false), Vec::new());
        assert!(
            stepped.stdout.is_empty(),
            "{name:?} fails the event-name check and prints nothing: {}",
            out(&stepped)
        );
    }

    let (beside_env, _) = run_with_stdin(door(&not_credentials, "SessionStart", true), Vec::new());
    assert!(
        beside_env.stdout.is_empty(),
        "beside a file that is no credentials file nothing is printed, whatever the \
         environment holds: {}",
        out(&beside_env)
    );
    let (outside, _) = run_with_stdin(door(&not_credentials, "SessionStart", false), Vec::new());
    assert_eq!(
        outside.status.code(),
        Some(0),
        "without credentials the door is a hook outside a window; stderr: {}",
        err(&outside)
    );
    assert!(
        outside.stdout.is_empty() && outside.stderr.is_empty(),
        "outside a window the door prints nothing: {} / {}",
        out(&outside),
        err(&outside)
    );
}
