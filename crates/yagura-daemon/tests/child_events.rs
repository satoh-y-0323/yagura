#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Integration test: what the window a window reports to is told when that
//! window stops for its user -- it waits for approval, or it exits with no
//! report of its latest work -- through a real `Harness`: whom it is told,
//! when it is not, and that it comes either in the answer of a waiting
//! `wait_for_report` or as one fixed line through the parent's own door.
//!
//! How long a window waits for approval before it is told, and what becomes
//! of a notice whose wait ends, is measured on a paused clock in
//! `ipc/child_watch.rs`.

use std::path::Path;

use crate::common;
use crate::common::bins;
use crate::ipc_report::{
    approver_close, approver_connection, approver_nominate, base_config, call_send_report,
    call_wait_for_report, close_window, create_ok, expect_report_sent, expect_task_window_opened,
    open_task_window, park_wait_for_report, report_ledger_config, task_with_profile, type_and_sync,
};
use crate::send_message_lifecycle::{entry, register_wait, take_and_print, until};

use common::{
    CONTROL_DETECTION_NAME, Harness, READY_MARKER, attach, call_open_window, detection_config,
    expect_delivery, identify, read_response, report_status, send, unique_temp_dir,
    wait_until_status, write_profile,
};
use yagura_daemon::DaemonConfig;
use yagura_protocol::{
    ClientMessage, DaemonMessage, ReportOutcome, WindowEvent, WindowEventKind, WindowStatus,
};
use yagura_test_support::ipc::Connection;
use yagura_test_support::process::profile_source;

const MARK: &str = "[yagura window]";

/// `config`, telling an approval wait at once, with a detection definition under `dir`:
/// a window without one takes no status reported for it.
fn at_once(dir: &Path, config: DaemonConfig) -> DaemonConfig {
    DaemonConfig {
        approval_wait_notice_secs: 0,
        ..detection_config(dir, config)
    }
}

/// A window its CLI's doors are answered for, and a connection identified as it.
async fn open_parent(h: &Harness) -> (String, Connection) {
    let window_id = h.open_delivering(bins::echo_child_command(), None).await;
    let mut connection = h.connect().await;
    identify(&mut connection, &window_id).await;
    (window_id, connection)
}

fn script_child_command() -> Vec<String> {
    vec![bins::term_script_path().to_string_lossy().into_owned()]
}

/// Opens a script child over `opener`'s connection, and returns once it can be told
/// to exit ([`exit`]).
async fn open_child(h: &Harness, opener: &mut Connection) -> String {
    let window_id = call_open_window(opener, script_child_command()).await;
    h.wait_for_scrollback(&window_id, b"SCRIPT-READY").await;
    window_id
}

/// Has the script child `window_id` exit by itself.
async fn exit(h: &Harness, window_id: &str) {
    h.write_input(window_id, b"!").await;
    h.wait_until_child_exited(window_id).await;
}

async fn report_as(h: &Harness, window_id: &str) {
    let mut connection = h.connect().await;
    identify(&mut connection, window_id).await;
    let (delivered_to, _) = expect_report_sent(
        call_send_report(&mut connection, ReportOutcome::Succeeded, "done", None).await,
    );
    assert!(delivered_to.is_some(), "{window_id}'s report has a reader");
}

async fn until_noticed(h: &Harness, parent: &str) {
    until("a notice to reach the parent's inbox", || {
        entry(h, parent).inbox().pending_count() > 0
    })
    .await;
}

/// Ends one more child of `opener`, which `parent` is always told of, and returns the
/// lines `parent` was told up to and with it. Every window that ended before has been
/// followed by then.
async fn told_up_to_a_last_exit(h: &Harness, parent: &str, opener: &mut Connection) -> Vec<String> {
    let last = open_child(h, opener).await;
    exit(h, &last).await;
    let mut lines = Vec::new();
    while !lines.iter().any(|line: &String| line.contains(&last)) {
        until_noticed(h, parent).await;
        let printed = take_and_print(h, parent).await;
        lines.extend(
            printed
                .lines()
                .filter(|line| line.starts_with(MARK))
                .map(str::to_string),
        );
    }
    lines.retain(|line| !line.contains(&last));
    lines
}

fn event(window_id: &str, event: WindowEventKind) -> WindowEvent {
    WindowEvent {
        window_id: window_id.to_string(),
        event,
    }
}

/// The events of an answer that carries no report, and the windows it still awaits.
fn events_and_awaited(answer: DaemonMessage) -> (Vec<WindowEvent>, Vec<String>) {
    match answer {
        DaemonMessage::Reports {
            reports,
            awaiting: Some(awaiting),
            window_events: Some(window_events),
        } if reports.is_empty() => (
            window_events,
            awaiting.into_iter().map(|w| w.window_id).collect(),
        ),
        other => panic!("expected an answer without a report, got {other:?}"),
    }
}

// --- The notice -----------------------------------------------------------------

#[tokio::test]
async fn an_approval_wait_is_told_in_one_line_that_names_only_the_window() {
    let h = Harness::start(
        "child-approval",
        at_once(&unique_temp_dir("child-approval"), base_config()),
    )
    .await;
    let (parent, mut client) = open_parent(&h).await;
    send(
        &mut client,
        &ClientMessage::OpenWindow {
            command: bins::echo_child_command(),
            cwd: None,
            name: Some("CHILD-NAME-5T".to_string()),
            vendor: None,
            detection: None,
            on_name_taken: Default::default(),
        },
    )
    .await;
    let child = match read_response(&mut client).await {
        DaemonMessage::WindowOpened { window_id, .. } => window_id,
        other => panic!("expected window_opened, got {other:?}"),
    };
    h.write_input(&child, b"CHILD-SCREEN-5T\r\n").await;
    h.wait_for_scrollback(&child, b"CHILD-SCREEN-5T").await;
    let typed = entry(&h, &parent).write_seq();

    report_status(&mut client, &child, WindowStatus::WaitingApproval).await;
    until_noticed(&h, &parent).await;
    let notice = take_and_print(&h, &parent).await;
    let notice = notice.trim_end();
    assert!(
        notice.starts_with(MARK) && notice.lines().count() == 1,
        "{notice:?}"
    );
    assert!(
        notice.contains(&child) && notice.contains("approval"),
        "{notice:?}"
    );
    assert!(!notice.contains("5T"), "{notice:?}");
    assert_eq!(
        entry(&h, &parent).write_seq(),
        typed,
        "nothing is typed into the parent"
    );
}

/// A window with no parent, and one whose parent has no door, are followed without a
/// word and without harm: the daemon tells the next window that has one.
#[tokio::test]
async fn a_window_with_nobody_to_tell_is_passed_over() {
    let h = Harness::start(
        "child-nobody",
        at_once(&unique_temp_dir("child-nobody"), base_config()),
    )
    .await;
    let (parent, mut client) = open_parent(&h).await;
    let mut external = h.connect().await;
    let orphan = open_child(&h, &mut external).await;
    let doorless = h.open(bins::echo_child_command(), None).await;
    let mut doorless_client = h.connect().await;
    identify(&mut doorless_client, &doorless).await;
    let unheard = open_child(&h, &mut doorless_client).await;

    for window_id in [&orphan, &unheard] {
        report_status(&mut client, window_id, WindowStatus::WaitingApproval).await;
        exit(&h, window_id).await;
    }
    assert!(
        told_up_to_a_last_exit(&h, &parent, &mut client)
            .await
            .is_empty()
    );
    assert_eq!(entry(&h, &doorless).inbox().pending_count(), 0);
    let (events, _) = events_and_awaited(call_wait_for_report(&mut doorless_client, 0).await);
    assert!(events.is_empty(), "{events:?}");
}

/// A push to the parent waits until its status is known, as for whatever else it is sent.
#[tokio::test]
async fn a_notice_is_not_pushed_to_a_parent_whose_status_is_unknown() {
    let dir = unique_temp_dir("child-unknown-parent");
    let h = Harness::start(
        "child-unknown-parent",
        detection_config(&dir, base_config()),
    )
    .await;
    let mut client = h.connect().await;
    let parent = crate::send_message_lifecycle::open_wake_window(
        &h,
        &dir,
        "p",
        CONTROL_DETECTION_NAME,
        false,
    )
    .await;
    identify(&mut client, &parent).await;
    let mut door = register_wait(&h, &parent).await;
    let child = open_child(&h, &mut client).await;
    exit(&h, &child).await;
    until_noticed(&h, &parent).await;
    assert!(entry(&h, &parent).inbox().has_waiter(), "not answered yet");

    h.write_input(&parent, READY_MARKER).await;
    wait_until_status(&mut client, &parent, WindowStatus::Idle).await;
    let (output, _, _) = expect_delivery(read_response(&mut door).await);
    assert!(
        output.starts_with(MARK) && output.contains(&child),
        "{output:?}"
    );
}

// --- Which ends are told --------------------------------------------------------

#[tokio::test]
async fn a_child_that_exits_without_a_report_is_told_however_it_ended() {
    let h = Harness::start("child-exit", base_config()).await;
    let (parent, mut client) = open_parent(&h).await;
    let finished = open_child(&h, &mut client).await;
    exit(&h, &finished).await;
    let failed = common::open_exited_window_via_ipc(&mut client).await;

    let told = told_up_to_a_last_exit(&h, &parent, &mut client).await;
    assert_eq!(told.len(), 2, "{told:?}");
    for window_id in [&finished, &failed] {
        assert!(
            told.iter()
                .any(|line| line.contains(window_id.as_str()) && line.contains("exited")),
            "{window_id}: {told:?}"
        );
    }
}

#[tokio::test]
async fn a_child_that_reported_is_told_only_when_it_was_instructed_again() {
    let h = Harness::start("child-reported", base_config()).await;
    let (parent, mut client) = open_parent(&h).await;
    let reported = open_child(&h, &mut client).await;
    let again = open_child(&h, &mut client).await;
    for window_id in [&reported, &again] {
        let mut typist = h.connect().await;
        attach(&mut typist, window_id).await;
        type_and_sync(&mut typist, "first work\r").await;
        report_as(&h, window_id).await;
    }
    let mut typist = h.connect().await;
    attach(&mut typist, &again).await;
    type_and_sync(&mut typist, "more work\r").await;

    for window_id in [&reported, &again] {
        exit(&h, window_id).await;
    }
    let told = told_up_to_a_last_exit(&h, &parent, &mut client).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains(&again), "{told:?}");
}

#[tokio::test]
async fn a_child_its_parent_closed_is_not_told_and_one_anybody_else_closed_is() {
    let h = Harness::start("child-closed", base_config()).await;
    let (parent, mut client) = open_parent(&h).await;
    let (_, mut other) = open_parent(&h).await;
    let mut user = approver_connection(&h).await;

    let by_parent = open_child(&h, &mut client).await;
    let by_user = open_child(&h, &mut client).await;
    let by_other = open_child(&h, &mut client).await;
    let reported = open_child(&h, &mut client).await;
    // Its end is known to the parent before the line that tells it is read.
    let exited = open_child(&h, &mut client).await;
    exit(&h, &exited).await;
    until_noticed(&h, &parent).await;
    report_as(&h, &reported).await;

    close_window(&mut client, &by_parent).await;
    close_window(&mut client, &exited).await;
    approver_close(&mut user, &by_user).await;
    approver_close(&mut user, &reported).await;
    close_window(&mut other, &by_other).await;

    let told = told_up_to_a_last_exit(&h, &parent, &mut client).await;
    assert_eq!(told.len(), 2, "{told:?}");
    for window_id in [&by_user, &by_other] {
        assert!(
            told.iter().any(|line| line.contains(window_id.as_str())),
            "{window_id}: {told:?}"
        );
    }
}

/// A window that reads what became of the window it opened was handed no work by it: its
/// own report still stands for its latest work.
#[tokio::test]
async fn a_child_that_reported_and_then_read_of_its_own_child_is_not_told() {
    let h = Harness::start("child-of-child", base_config()).await;
    let (parent, mut client) = open_parent(&h).await;
    // Opened as the parent's child, with doors of its own.
    let middle = h
        .registry
        .open_with_extra_env(
            yagura_daemon::OpenWindowRequest {
                command: script_child_command(),
                cwd: None,
                name: None,
                vendor: None,
                detection: None,
                on_name_taken: Default::default(),
            },
            Vec::new(),
            Vec::new(),
            yagura_daemon::window::WindowProvenance {
                opener: Some(parent.clone()),
                delivery: Some(common::wake_none_delivery()),
                ..Default::default()
            },
        )
        .await
        .expect("the middle window opens")
        .window_id;
    h.wait_for_scrollback(&middle, b"SCRIPT-READY").await;
    let mut middle_client = h.connect().await;
    identify(&mut middle_client, &middle).await;
    let inner = open_child(&h, &mut middle_client).await;
    report_as(&h, &middle).await;

    exit(&h, &inner).await;
    until_noticed(&h, &middle).await;
    assert!(take_and_print(&h, &middle).await.contains(&inner));
    exit(&h, &middle).await;
    let told = told_up_to_a_last_exit(&h, &parent, &mut client).await;
    assert!(told.is_empty(), "{told:?}");
}

/// A task's window tells the owner its plan has now, never the window that opened it:
/// the same rule its reports follow.
#[tokio::test]
async fn a_tasks_window_tells_its_plans_owner() {
    let dir = unique_temp_dir("child-task-owner");
    let profiles_dir = dir.join("profiles");
    std::fs::create_dir_all(&profiles_dir).expect("create profiles dir");
    write_profile(
        &profiles_dir,
        "child-task",
        &profile_source("Child Task", &script_child_command()),
    );
    let (h, _locks) = Harness::start_with_ledger(
        "child-task-owner",
        at_once(
            &dir,
            report_ledger_config(&dir, profiles_dir, &["close_window"]),
        ),
    )
    .await;
    let (opener, mut opener_client) = open_parent(&h).await;
    let (owner, mut owner_client) = open_parent(&h).await;
    let plan = create_ok(
        &mut opener_client,
        "plan",
        vec![task_with_profile("t1", "child-task")],
    )
    .await;
    let (_, _, child, _) =
        expect_task_window_opened(open_task_window(&mut opener_client, &plan.plan_id, "t1").await);
    let mut user = approver_connection(&h).await;
    approver_nominate(&mut user, &plan.plan_id, &owner).await;

    report_status(&mut owner_client, &child, WindowStatus::WaitingApproval).await;
    until_noticed(&h, &owner).await;
    let waits = take_and_print(&h, &owner).await;
    assert!(
        waits.contains(&child) && waits.contains("approval"),
        "{waits:?}"
    );

    approver_close(&mut user, &child).await;
    until_noticed(&h, &owner).await;
    let ended = take_and_print(&h, &owner).await;
    assert!(
        ended.contains(&child) && ended.contains("exited"),
        "{ended:?}"
    );
    assert_eq!(entry(&h, &opener).inbox().pending_count(), 0);
}

// --- A parent that waits --------------------------------------------------------

#[tokio::test]
async fn a_waiting_parent_is_answered_with_what_happened_and_told_it_nowhere_else() {
    let h = Harness::start(
        "child-wait",
        at_once(&unique_temp_dir("child-wait"), base_config()),
    )
    .await;
    let (parent, mut client) = open_parent(&h).await;
    let mut observer = h.connect().await;
    let child = open_child(&h, &mut client).await;

    park_wait_for_report(&mut client, 600).await;
    report_status(&mut observer, &child, WindowStatus::WaitingApproval).await;
    let (events, awaited) = events_and_awaited(read_response(&mut client).await);
    assert_eq!(events, [event(&child, WindowEventKind::WaitingApproval)]);
    assert_eq!(awaited, [child.as_str()]);
    assert_eq!(entry(&h, &parent).inbox().pending_count(), 0);
    // Still waiting for approval, which was told: a next wait goes on waiting.
    park_wait_for_report(&mut client, 600).await;

    exit(&h, &child).await;
    let (events, awaited) = events_and_awaited(read_response(&mut client).await);
    assert_eq!(events, [event(&child, WindowEventKind::Exited)]);
    assert!(awaited.is_empty(), "{awaited:?}");
    assert_eq!(entry(&h, &parent).inbox().pending_count(), 0);
    let (events, _) = events_and_awaited(call_wait_for_report(&mut client, 0).await);
    assert!(events.is_empty(), "{events:?}");
}

/// What happened while the parent did not wait is told by its next wait, whose answer
/// takes the line back.
#[tokio::test]
async fn a_wait_that_comes_later_takes_the_place_of_the_notice() {
    let h = Harness::start("child-wait-later", base_config()).await;
    let (parent, mut client) = open_parent(&h).await;
    let child = open_child(&h, &mut client).await;
    exit(&h, &child).await;
    until_noticed(&h, &parent).await;

    let (events, _) = events_and_awaited(call_wait_for_report(&mut client, 600).await);
    assert_eq!(events, [event(&child, WindowEventKind::Exited)]);
    assert_eq!(entry(&h, &parent).inbox().pending_count(), 0);
}

#[tokio::test]
async fn an_exit_after_the_waiting_connection_broke_comes_as_a_notice() {
    let h = Harness::start("child-wait-broken", base_config()).await;
    let (parent, mut client) = open_parent(&h).await;
    let child = open_child(&h, &mut client).await;
    park_wait_for_report(&mut client, 600).await;
    drop(client);
    common::wait_until_no_connection_claims(&h.registry, &parent).await;

    exit(&h, &child).await;
    until_noticed(&h, &parent).await;
    let notice = take_and_print(&h, &parent).await;
    assert!(notice.contains(&child), "{notice:?}");
}
