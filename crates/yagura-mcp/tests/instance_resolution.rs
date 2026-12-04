#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The two refusal cases run the compiled relay with `std::process::Command`
// to read its exit status and both streams; no window spawn of yagura-os
// applies to a CLI's MCP server.
#![allow(clippy::disallowed_methods)]

//! `yagura-mcp`'s side of instance namespacing: which instance the relay
//! serves or steps down for, and that an invalid or empty `YAGURA_INSTANCE` refuses to start rather than
//! falling back to the default instance.
//!
//! `yagura-os` owns identifier validation and namespace composition
//! (`crates/yagura-os/tests/instance.rs`) and `yagura-daemon` its own dispatch
//! (`crates/yagura-daemon/tests/instance_resolution.rs`). Which instance the
//! relay serves is measured on `decide_service` without binding anything; that
//! the compiled relay dials that instance, steps down, and refuses invalid
//! values is measured from outside the binary.
//!
//! ## Safety: never touching a real daemon
//!
//! An earlier incident terminated a real running `yagura-daemon.exe` by
//! assuming a non-default instance identifier was isolated from the default
//! endpoint before the resolution behind it existed. The cases avoid that
//! structurally:
//!
//! - A connecting case binds the stand-in daemon at the endpoint the instance
//!   under test resolves to before it starts the relay. Binding claims the name
//!   exclusively, so the relay can never reach anything else listening under
//!   it; a failed bind panics instead of falling through.
//! - Named instances use identifiers reserved for this file.
//! - No case binds or dials the default instance's endpoint: the default is
//!   measured on `decide_service` alone.
//! - The two refusal cases bind nothing: the relay must refuse before it
//!   computes an endpoint to dial.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::Stdio as StdStdio;

use serde_json::json;
use yagura_os::InstanceNamespace;
use yagura_test_support::paths::TempDir;
use yagura_test_support::window_env::AMBIENT_WINDOW_ENV;

use crate::common;

use common::{FakeConn, FakeDaemon, RelayProcess, initialize_line, spawn_relay};
use yagura_protocol::{
    FOR_INSTANCE_FLAG, STATUS_TOKEN_ENV, WINDOW_HOST_ENV, WINDOW_ID_ENV, WINDOW_SERVER_ENV,
};

/// Path of the `yagura-mcp` binary cargo built for this test run.
fn mcp_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_yagura-mcp"))
}

/// The default instance's namespace, obtained the only public way.
fn default_namespace() -> InstanceNamespace {
    yagura_os::resolve_instance_from(None).expect("None must resolve to the default instance")
}

/// Reserved, non-default instance identifiers of this file, distinct from the
/// daemon suite's own.
const SCOPED_INSTANCE_ID_NAMED: &str = "mcpnamedtest";
const SCOPED_INSTANCE_ID_OVERRIDE: &str = "mcpovertest";
const SCOPED_INSTANCE_ID_DOWN_WINDOW: &str = "mcpdownwin";
const SCOPED_INSTANCE_ID_DOWN_FOR: &str = "mcpdownfor";
const SCOPED_INSTANCE_ID_FOR_BOUND: &str = "mcpforbound";
const SCOPED_INSTANCE_ID_FOR_UNBOUND: &str = "mcpforunbound";

/// A `YAGURA_INSTANCE` value whose rejection is unambiguous (it holds an
/// uppercase letter) and recognizable, so the "never echoed" assertions have
/// something distinctive to search for.
const REJECTED_INSTANCE_CANARY: &str = "BadCanaryXYZ";

/// Opens the CLI's session through `relay` against the stand-in bound for its
/// instance: the relay's `relay_hello` and the `initialize` it carries reach
/// that endpoint, and the stand-in's answer comes back on stdout.
async fn assert_reaches(daemon: &mut FakeDaemon, relay: &mut RelayProcess) {
    relay.send(&initialize_line(1)).await;
    let conn = daemon.accept().await;
    assert_carries(conn, relay).await;
}

/// The rest of [`assert_reaches`] once `initialize` was sent and the relay's
/// attempt `conn` accepted.
async fn assert_carries(mut conn: FakeConn, relay: &mut RelayProcess) {
    conn.hello().await;
    conn.welcome("tools-1").await;
    let (request, seq) = conn.request().await;
    assert_eq!(request, initialize_line(1));
    let answer = conn.answer(&request, seq, false).await;
    assert_eq!(
        relay.answer(&json!(1)).await,
        answer,
        "the stand-in bound for the instance answers through the relay"
    );
}

// --- Whether the relay serves, and as which instance: one row per rule ----

#[test]
fn relay_decides_to_serve_or_step_down_by_its_registration_and_window() {
    use yagura_mcp::{RelayContext, Service, StepDown, decide_service};
    use yagura_os::program::Platform;
    use yagura_protocol::ForInstanceArg;

    fn os(value: &str) -> Option<&OsStr> {
        Some(OsStr::new(value))
    }
    fn context<'a>(
        for_instance: ForInstanceArg<'a>,
        window_server: Option<&'a OsStr>,
        instance: Option<&'a OsStr>,
        bridge: Option<&'a OsStr>,
        window_credentials: bool,
    ) -> RelayContext<'a> {
        RelayContext {
            for_instance,
            window_server,
            instance,
            bridge,
            window_credentials,
            window_host: None,
        }
    }
    fn on_side<'a>(context: RelayContext<'a>, window_host: &'a str) -> RelayContext<'a> {
        RelayContext {
            window_host: Some(OsStr::new(window_host)),
            ..context
        }
    }

    const OWN: &str = "mcptableown";
    const OTHER: &str = "mcptableother";
    const BRIDGE: &str = "/path/to/yagura-mcp";
    let own = yagura_os::bridge_server_name(Some(OWN));
    let other = yagura_os::bridge_server_name(Some(OTHER));
    let default = yagura_os::bridge_server_name(None);
    let for_own = ForInstanceArg::Named(&own);
    let for_default = ForInstanceArg::Named(&default);
    let absent = ForInstanceArg::Absent;

    let serve_own = || {
        Ok(Service::Serve(
            yagura_os::resolve_instance_from(os(OWN)).expect("a valid instance id"),
        ))
    };
    let serve_default = || Ok(Service::Serve(default_namespace()));
    let other_window = |window: &str| {
        Ok(Service::StepDown(StepDown::OtherInstance {
            own: own.clone(),
            window: window.to_owned(),
        }))
    };
    let invalid_for = || Ok(Service::StepDown(StepDown::InvalidForInstance));
    let invalid_window = || Ok(Service::StepDown(StepDown::InvalidWindow));
    let own_side = Platform::host();
    let (own_side_mark, other_side, other_side_mark) = match own_side {
        Platform::Windows => ("windows", Platform::Unix, "unix"),
        Platform::Unix => ("unix", Platform::Windows, "windows"),
    };
    let other_side_window = || {
        Ok(Service::StepDown(StepDown::OtherSide {
            window: Some(other_side),
        }))
    };
    let unreadable_side = || Ok(Service::StepDown(StepDown::OtherSide { window: None }));

    let rows: Vec<(
        &str,
        RelayContext<'_>,
        Result<Service, yagura_os::InstanceIdError>,
    )> = vec![
        (
            "1: a --for-instance that is no registration name",
            context(
                ForInstanceArg::Named("not-a-bridge"),
                None,
                os(OWN),
                None,
                false,
            ),
            invalid_for(),
        ),
        (
            "1: a --for-instance naming an invalid instance id",
            context(
                ForInstanceArg::Named("yagura-Bad"),
                None,
                os(OWN),
                None,
                false,
            ),
            invalid_for(),
        ),
        (
            "1: --for-instance given twice or without its value",
            context(ForInstanceArg::Malformed, None, os(OWN), None, false),
            invalid_for(),
        ),
        (
            "1 before 2: a malformed --for-instance in the other side's window",
            on_side(
                context(ForInstanceArg::Malformed, os(&own), os(OWN), None, true),
                other_side_mark,
            ),
            invalid_for(),
        ),
        (
            "2: the other side's window steps down though everything names the own instance",
            on_side(
                context(for_own, os(&own), os(OWN), os(BRIDGE), true),
                other_side_mark,
            ),
            other_side_window(),
        ),
        (
            "2: the other side's window steps down a relay without --for-instance",
            on_side(
                context(absent, os(&own), os(OWN), os(BRIDGE), true),
                other_side_mark,
            ),
            other_side_window(),
        ),
        (
            "2: the other side's default-instance window steps the default registration down",
            on_side(
                context(for_default, os(&default), None, os(BRIDGE), false),
                other_side_mark,
            ),
            other_side_window(),
        ),
        (
            "2 before 3: the side mark alone is the other side's window",
            on_side(
                context(for_own, None, os(OTHER), None, false),
                other_side_mark,
            ),
            other_side_window(),
        ),
        (
            "2 before the instance: an invalid YAGURA_INSTANCE in the other side's window",
            on_side(
                context(absent, None, os("Bad"), os(BRIDGE), false),
                other_side_mark,
            ),
            other_side_window(),
        ),
        (
            "2: a side mark that names neither side steps down",
            on_side(context(for_own, os(&own), os(OWN), None, true), "linux"),
            unreadable_side(),
        ),
        (
            "2: a side mark that names neither side steps down without --for-instance",
            on_side(context(absent, os(&own), os(OWN), None, false), "win32"),
            unreadable_side(),
        ),
        (
            "2: the own side's window goes on to the rows below and serves",
            on_side(
                context(for_own, os(&own), os(OWN), None, true),
                own_side_mark,
            ),
            serve_own(),
        ),
        (
            "2: the own side's window goes on to the rows below and steps down there",
            on_side(
                context(absent, os(&other), os(OWN), None, false),
                own_side_mark,
            ),
            other_window(&other),
        ),
        (
            "2: an empty side mark reads as absent",
            on_side(context(for_own, os(&own), os(OWN), None, true), ""),
            serve_own(),
        ),
        (
            "2: an empty side mark reads as absent outside a window",
            on_side(context(for_own, None, os(OTHER), None, false), ""),
            serve_own(),
        ),
        (
            "2: no --for-instance and an invalid YAGURA_INSTANCE is refused as today",
            context(absent, None, os("Bad"), os(BRIDGE), false),
            Err(yagura_os::resolve_instance_from(os("Bad")).unwrap_err()),
        ),
        (
            "2: no --for-instance and no YAGURA_INSTANCE serves the default instance",
            context(absent, None, None, None, false),
            serve_default(),
        ),
        (
            "3: --for-instance alone serves outside a window, whatever YAGURA_INSTANCE says",
            context(for_own, None, os(OTHER), None, false),
            serve_own(),
        ),
        (
            "3: empty window variables read as absent",
            context(for_own, os(""), os(OTHER), os(""), false),
            serve_own(),
        ),
        (
            "4: the mark and the window's own YAGURA_INSTANCE serve",
            context(for_own, os(&own), os(OWN), None, false),
            serve_own(),
        ),
        (
            "4: the mark and another instance's YAGURA_INSTANCE step down",
            context(for_own, os(&other), os(OTHER), None, false),
            other_window(&other),
        ),
        (
            "4: a mark inherited from an outer window is not read; YAGURA_INSTANCE matches",
            context(for_own, os(&other), os(OWN), None, false),
            serve_own(),
        ),
        (
            "4: a mark that is no registration name is not read; YAGURA_INSTANCE matches",
            context(for_own, os("tmp-dev"), os(OWN), None, false),
            serve_own(),
        ),
        (
            "4: the bridge variable without YAGURA_INSTANCE is the default's window",
            context(for_default, None, None, os(BRIDGE), false),
            serve_default(),
        ),
        (
            "4: a named registration steps down in the default's window",
            context(for_own, None, None, os(BRIDGE), false),
            other_window(&default),
        ),
        (
            "4: window credentials and the window's own YAGURA_INSTANCE serve",
            context(for_own, None, os(OWN), None, true),
            serve_own(),
        ),
        (
            "4: window credentials and another instance's YAGURA_INSTANCE step down",
            context(for_own, None, os(OTHER), None, true),
            other_window(&other),
        ),
        (
            "4: the bridge variable and an invalid YAGURA_INSTANCE step down",
            context(for_own, None, os("Bad"), os(BRIDGE), false),
            invalid_window(),
        ),
        (
            "4: an empty YAGURA_INSTANCE (an unset reference) is the default's window",
            context(for_default, os(&default), os(""), None, false),
            serve_default(),
        ),
        (
            "4: an empty YAGURA_INSTANCE steps a named registration down",
            context(for_own, os(&default), os(""), None, false),
            other_window(&default),
        ),
        (
            "5: without --for-instance, a mark naming the relay's own instance serves",
            context(absent, os(&own), os(OWN), None, false),
            serve_own(),
        ),
        (
            "5: without --for-instance, a mark naming another instance steps down",
            context(absent, os(&other), os(OWN), None, false),
            other_window(&other),
        ),
        (
            "5: without --for-instance, a mark that is no registration name steps down",
            context(absent, os("tmp-dev"), os(OWN), None, false),
            invalid_window(),
        ),
        (
            "6: neither --for-instance nor the mark serves YAGURA_INSTANCE as today",
            context(absent, None, os(OWN), os(BRIDGE), true),
            serve_own(),
        ),
        (
            "6: an empty mark reads as absent",
            context(absent, os(""), os(OWN), os(BRIDGE), false),
            serve_own(),
        ),
    ];
    for (rule, context, expected) in rows {
        assert_eq!(decide_service(&context), expected, "rule {rule}");
    }
}

// --- The compiled relay dials the instance it decides to serve -----------

#[tokio::test]
async fn the_windows_own_registration_serves_and_reaches_its_instance() {
    let mut daemon = FakeDaemon::bind(SCOPED_INSTANCE_ID_NAMED).await;
    // The registration of the window's own instance, started in that window:
    // it serves.
    let own = yagura_os::bridge_server_name(Some(SCOPED_INSTANCE_ID_NAMED));
    let mut relay = spawn_relay(
        SCOPED_INSTANCE_ID_NAMED,
        &[(WINDOW_SERVER_ENV, own.as_str())],
        &[OsStr::new(FOR_INSTANCE_FLAG), OsStr::new(&own)],
    );
    assert_reaches(&mut daemon, &mut relay).await;
}

// --- A relay registered for another instance steps down in a window, and a
//     relay registered for an instance reaches that instance's daemon ------

#[tokio::test]
async fn relay_for_another_instance_steps_down_in_a_window_without_dialing() {
    let mut window_daemon = FakeDaemon::bind(SCOPED_INSTANCE_ID_DOWN_WINDOW).await;
    let mut for_daemon = FakeDaemon::bind(SCOPED_INSTANCE_ID_DOWN_FOR).await;
    let window = yagura_os::bridge_server_name(Some(SCOPED_INSTANCE_ID_DOWN_WINDOW));
    let other = yagura_os::bridge_server_name(Some(SCOPED_INSTANCE_ID_DOWN_FOR));
    // Window credentials make a relay dial at start, so a relay that does not
    // step down shows itself without any line on its stdin.
    let mut relay = spawn_relay(
        SCOPED_INSTANCE_ID_DOWN_WINDOW,
        &[
            (WINDOW_SERVER_ENV, window.as_str()),
            (WINDOW_ID_ENV, "window-of-another-instance"),
            (STATUS_TOKEN_ENV, "token-of-another-instance"),
        ],
        &[OsStr::new(FOR_INSTANCE_FLAG), OsStr::new(&other)],
    );

    let status = tokio::select! {
        status = relay.exited() => status,
        _ = window_daemon.accept() => {
            panic!("the relay registered for {other} dialed the window's instance {window}")
        }
        _ = for_daemon.accept() => {
            panic!("the relay registered for {other} served inside a window of {window}")
        }
    };
    assert!(
        !status.success(),
        "stepping down is a failed start for the CLI, got {status:?}"
    );
    let stderr = relay.stderr_text().await;
    assert!(!stderr.is_empty(), "the relay says why it stepped down");
    assert_eq!(
        relay.next_line_or_closed().await,
        None,
        "a relay stepping down answers nothing on stdout"
    );

    // The window's own registration, its mark and credentials all match, but
    // the window belongs to the daemon of the other side: no daemon of this
    // side is the window's, so the relay dials none.
    let other_side = other_side_spelling();
    let mut relay = spawn_relay(
        SCOPED_INSTANCE_ID_DOWN_WINDOW,
        &[
            (WINDOW_SERVER_ENV, window.as_str()),
            (WINDOW_ID_ENV, "window-of-the-other-side"),
            (STATUS_TOKEN_ENV, "token-of-the-other-side"),
            (WINDOW_HOST_ENV, other_side),
        ],
        &[OsStr::new(FOR_INSTANCE_FLAG), OsStr::new(&window)],
    );
    let status = tokio::select! {
        status = relay.exited() => status,
        _ = window_daemon.accept() => {
            panic!("the relay {window} dialed its instance from a window of the {other_side} side")
        }
        _ = for_daemon.accept() => {
            panic!("the relay {window} dialed {other} from a window of the {other_side} side")
        }
    };
    assert!(
        !status.success(),
        "stepping down in the other side's window is a failed start, got {status:?}"
    );
    assert!(
        !relay.stderr_text().await.is_empty(),
        "the relay says why it stepped down"
    );
    assert_eq!(
        relay.next_line_or_closed().await,
        None,
        "a relay stepping down answers nothing on stdout"
    );
}

/// The side mark of the daemons of the side this test does not run on.
fn other_side_spelling() -> &'static str {
    if cfg!(windows) { "unix" } else { "windows" }
}

#[tokio::test]
async fn relay_reaches_the_instance_named_by_for_instance_not_yagura_instance() {
    let mut daemon = FakeDaemon::bind(SCOPED_INSTANCE_ID_FOR_BOUND).await;
    let named = yagura_os::bridge_server_name(Some(SCOPED_INSTANCE_ID_FOR_BOUND));
    let mut relay = spawn_relay(
        SCOPED_INSTANCE_ID_FOR_UNBOUND,
        &[],
        &[OsStr::new(FOR_INSTANCE_FLAG), OsStr::new(&named)],
    );
    relay.send(&initialize_line(1)).await;

    let conn = tokio::select! {
        conn = daemon.accept() => conn,
        line = relay.next_line_or_closed() => panic!(
            "the relay answered before reaching {named}'s daemon: {line:?}"
        ),
    };
    assert_carries(conn, &mut relay).await;
}

// --- The relay never opens the store, so the daemon's store-override
//     conflict check does not apply to it ------------------------------------

#[tokio::test]
async fn store_override_does_not_block_a_named_instance_from_connecting() {
    let mut daemon = FakeDaemon::bind(SCOPED_INSTANCE_ID_OVERRIDE).await;
    let store_dir = TempDir::new("yagura-mcp-store-override", "test");
    let store_override = store_dir.path().join("store.db");
    let store_override = store_override
        .to_str()
        .expect("temp dir path must be valid UTF-8 on this platform");
    let mut relay = spawn_relay(
        SCOPED_INSTANCE_ID_OVERRIDE,
        &[("YAGURA_STORE_DB", store_override)],
        &[],
    );
    assert_reaches(&mut daemon, &mut relay).await;
}

// --- An invalid or empty YAGURA_INSTANCE refuses to start, never falls
//     back to the default instance, and never echoes the rejected value ---

#[test]
fn invalid_instance_identifier_is_rejected_and_never_echoed() {
    let mut command = std::process::Command::new(mcp_bin());
    for name in AMBIENT_WINDOW_ENV {
        command.env_remove(name);
    }
    let output = command
        .env("YAGURA_INSTANCE", REJECTED_INSTANCE_CANARY)
        .stdin(StdStdio::null())
        .stdout(StdStdio::piped())
        .stderr(StdStdio::piped())
        .output()
        .expect("failed to spawn the yagura-mcp binary under test");
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        !output.status.success(),
        "an invalid YAGURA_INSTANCE must make yagura-mcp exit non-zero rather than fall back \
         to the default instance; stderr: {stderr}"
    );
    assert!(
        output.stdout.is_empty(),
        "an invalid YAGURA_INSTANCE must be refused before yagura-mcp starts serving MCP \
         stdio, so nothing should reach stdout; got: {:?}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        !stderr.is_empty(),
        "the refusal must explain itself on stderr"
    );
    assert!(
        !stderr.contains(REJECTED_INSTANCE_CANARY),
        "the rejected identifier itself must never be echoed back on stderr; stderr: {stderr}"
    );
}

#[test]
fn empty_instance_identifier_is_rejected_not_rounded_to_the_default_instance() {
    let mut command = std::process::Command::new(mcp_bin());
    for name in AMBIENT_WINDOW_ENV {
        command.env_remove(name);
    }
    let output = command
        .env("YAGURA_INSTANCE", "")
        .stdin(StdStdio::null())
        .stdout(StdStdio::piped())
        .stderr(StdStdio::piped())
        .output()
        .expect("failed to spawn the yagura-mcp binary under test");
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(
        !output.status.success(),
        "an empty YAGURA_INSTANCE must be rejected, not rounded to the default instance (the \
         same asymmetry yagura-daemon's cli::resolve_instance_id documents relative to \
         resolve_playbook); stderr: {stderr}"
    );
    assert!(
        output.stdout.is_empty(),
        "an empty YAGURA_INSTANCE must be refused before yagura-mcp starts serving MCP stdio, \
         so nothing should reach stdout; got: {:?}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        !stderr.is_empty(),
        "the refusal must explain itself on stderr"
    );
}
