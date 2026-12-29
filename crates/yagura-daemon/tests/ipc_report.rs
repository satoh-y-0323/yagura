#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Integration test: the daemon's task-report path over IPC (`send_report` /
//! `wait_for_report`) -- opener and `task_origin` recording, `resolve_parent`,
//! the per-window inbox and its lifetime, and `wait_for_report`'s wait /
//! direct-hand-off behavior. Driven through a real `Harness`, never a real
//! vendor CLI. The notice text this same inbox eventually triggers is
//! measured in `ipc_report_notice.rs`, not here.

use crate::common;
use crate::common::bins::{echo_child_command, ready_child_profile_source};
use crate::common::open_request::OpenRequest;

use std::path::{Path, PathBuf};

use crate::send_message_lifecycle::{
    entry, note_of, open_wait_window, state_of, take_and_print, until,
};
use common::{
    CONTROL_DETECTION_NAME, Harness, approver_base_config, attach, call_open_window,
    detection_config, empty_lookup, expect_error, expect_handoff_sent, expect_reads,
    expect_unreadable, handoff_profile_config, identify, launch_prompt_profile_source, policy,
    read_frame, read_response, register_approver, send, unique_temp_dir, wait_until_status,
    write_attachment, write_interactive_input, write_profile,
};

use yagura_daemon::DaemonConfig;
use yagura_daemon::fault_point::{FaultPoint, FaultPoints};
use yagura_daemon::ipc::report::REPORT_INBOX_MAX;
use yagura_daemon::store;
use yagura_protocol::{
    ClientMessage, DaemonMessage, PlanInfo, PlanTaskSpec, REPORT_SUMMARY_MAX_BYTES, ReceivedReport,
    ReportOutcome, ReportState, ReportTaskRef, TaskReportMark, WindowStatus,
};
use yagura_test_support::detection::CONTROL_READY_LINE;
use yagura_test_support::ipc::Connection;
use yagura_test_support::paths::TempDir;

// --- config builders ---------------------------------------------------------

/// A window-opening/closing/handoff-capable config, no plan ledger wired in:
/// the baseline for every non-task case, none of which needs a plan.
pub(crate) fn base_config() -> DaemonConfig {
    DaemonConfig {
        approval_policy: Some(common::policy_opening(&["close_window", "send_handoff"])),
        ..approver_base_config()
    }
}

/// [`base_config`] plus a resolved `profiles_dir`, for the profile-addressed
/// opener case.
fn profile_open_config(profiles_dir: PathBuf) -> DaemonConfig {
    DaemonConfig {
        profiles_dir: Some(profiles_dir),
        ..base_config()
    }
}

/// A plan-ledger config for the task-binding cases,
/// mirroring `ipc_plan_assign.rs`'s own `assign_config`. `plan_approval_required`
/// is off: this file measures the report path, not the review gate, so a
/// task-binding case's `open_task_window` must not be refused.
pub(crate) fn report_ledger_config(
    dir: &Path,
    profiles_dir: PathBuf,
    auto_approve: &[&str],
) -> DaemonConfig {
    let mut config = approver_base_config();
    config.approval_policy = Some(common::policy_opening(auto_approve));
    config.store_db_path_resolved = Some(dir.join("plan.db"));
    config.profiles_dir = Some(profiles_dir);
    config.plan_approval_required = false;
    config
}

/// `config` with a store, for the cases that point a report or a handoff at an
/// attachment.
fn with_store(config: DaemonConfig, dir: &Path) -> DaemonConfig {
    DaemonConfig {
        store_db_path_resolved: Some(dir.join("yagura.db")),
        ..config
    }
}

// --- plan/task fixtures -------------------------------------------------------

fn task(task_id: &str) -> PlanTaskSpec {
    PlanTaskSpec {
        task_id: task_id.to_string(),
        title: "do the thing".to_string(),
        role: None,
        profile: None,
        model: None,
        effort: None,
        depends_on: Vec::new(),
        writes: vec![format!("{task_id}.txt")],
        instruction: None,
        instruction_attachment_id: None,
    }
}

pub(crate) fn task_with_profile(task_id: &str, profile: &str) -> PlanTaskSpec {
    PlanTaskSpec {
        profile: Some(profile.to_string()),
        ..task(task_id)
    }
}

/// A launch profile whose `[command]` is `ready_child`, absolute-pathed (no
/// program-lookup resolution needed) and never self-exiting, so a task
/// window bound to it stays alive for the whole test.
fn write_plain_profile(dir: &Path, id: &str, display_name: &str) {
    write_profile(dir, id, &ready_child_profile_source(display_name));
}

// --- connection/window helpers -------------------------------------------------

/// Opens a plain `echo_child` window through the registry directly (bypassing
/// IPC, like `Harness::open`) and identifies `client` as it. Used wherever a
/// window's own `opener` does not matter to the case (an owner, an
/// already-open nomination target, ...).
pub(crate) async fn open_and_identify(h: &Harness, client: &mut Connection) -> String {
    let window_id = h.open(echo_child_command(), None).await;
    identify(client, &window_id).await;
    window_id
}

pub(crate) async fn approver_connection(h: &Harness) -> Connection {
    let mut client = h.connect().await;
    register_approver(&mut client).await;
    client
}

/// Reads the next *response* frame, skipping `plan_changed` pushes the same
/// way `ipc_plan_assign.rs`'s own helper does: a connection that is also a
/// registered approver may be pushed to while its own request is in flight.
async fn read_ledger_reply(client: &mut Connection) -> DaemonMessage {
    let deadline = tokio::time::Instant::now() + yagura_test_support::HANG_GUARD;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        assert!(!remaining.is_zero(), "timed out waiting for a reply");
        let frame = read_response(client).await;
        if !matches!(frame, DaemonMessage::PlanChanged { .. }) {
            return frame;
        }
    }
}

async fn create_plan(
    client: &mut Connection,
    title: &str,
    plan_tasks: Vec<PlanTaskSpec>,
) -> DaemonMessage {
    send(
        client,
        &ClientMessage::CreatePlan {
            title: title.to_string(),
            tasks: plan_tasks,
            ticket_ref: None,
        },
    )
    .await;
    read_ledger_reply(client).await
}

async fn get_plan(client: &mut Connection, plan_id: &str) -> DaemonMessage {
    send(
        client,
        &ClientMessage::GetPlan {
            plan_id: plan_id.to_string(),
        },
    )
    .await;
    read_ledger_reply(client).await
}

async fn update_plan(
    client: &mut Connection,
    plan_id: &str,
    plan_tasks: Vec<PlanTaskSpec>,
) -> DaemonMessage {
    send(
        client,
        &ClientMessage::UpdatePlan {
            plan_id: plan_id.to_string(),
            title: None,
            tasks: plan_tasks,
        },
    )
    .await;
    read_ledger_reply(client).await
}

async fn delete_plan(client: &mut Connection, plan_id: &str) -> DaemonMessage {
    send(
        client,
        &ClientMessage::DeletePlan {
            plan_id: plan_id.to_string(),
        },
    )
    .await;
    read_ledger_reply(client).await
}

async fn set_plan_owner(client: &mut Connection, plan_id: &str, window_id: &str) -> DaemonMessage {
    send(
        client,
        &ClientMessage::SetPlanOwner {
            plan_id: plan_id.to_string(),
            window_id: window_id.to_string(),
        },
    )
    .await;
    read_ledger_reply(client).await
}

pub(crate) async fn open_task_window(
    client: &mut Connection,
    plan_id: &str,
    task_id: &str,
) -> DaemonMessage {
    send(
        client,
        &ClientMessage::OpenTaskWindow {
            plan_id: plan_id.to_string(),
            task_id: task_id.to_string(),
            name: None,
        },
    )
    .await;
    read_ledger_reply(client).await
}

pub(crate) fn expect_plan_detail(msg: DaemonMessage) -> PlanInfo {
    match msg {
        DaemonMessage::PlanDetail { plan } => plan,
        other => panic!("expected plan_detail, got {other:?}"),
    }
}

#[allow(clippy::type_complexity)]
pub(crate) fn expect_task_window_opened(
    msg: DaemonMessage,
) -> (String, String, String, yagura_protocol::ResolvedAssignment) {
    match msg {
        DaemonMessage::TaskWindowOpened {
            plan_id,
            task_id,
            window_id,
            assignment,
            ..
        } => (plan_id, task_id, window_id, assignment),
        other => panic!("expected task_window_opened, got {other:?}"),
    }
}

fn task_info<'a>(plan: &'a PlanInfo, task_id: &str) -> &'a yagura_protocol::PlanTaskInfo {
    plan.tasks
        .iter()
        .find(|t| t.task_id == task_id)
        .unwrap_or_else(|| panic!("task {task_id:?} not found in plan {plan:?}"))
}

pub(crate) async fn create_ok(
    client: &mut Connection,
    title: &str,
    plan_tasks: Vec<PlanTaskSpec>,
) -> PlanInfo {
    expect_plan_detail(create_plan(client, title, plan_tasks).await)
}

async fn expect_plan_changed(client: &mut Connection, plan_id: &str) {
    match read_response(client).await {
        DaemonMessage::PlanChanged { plan_id: pushed } => assert_eq!(pushed, plan_id),
        other => panic!("expected plan_changed, got {other:?}"),
    }
}

pub(crate) async fn close_window(closer: &mut Connection, window_id: &str) {
    send(
        closer,
        &ClientMessage::CloseWindow {
            window_id: window_id.to_string(),
            force: None,
        },
    )
    .await;
    match read_response(closer).await {
        DaemonMessage::WindowClosed { window_id: closed } => assert_eq!(closed, window_id),
        other => panic!("expected window_closed, got {other:?}"),
    }
}

// --- report wire round trips ---------------------------------------------------

pub(crate) async fn call_send_report(
    client: &mut Connection,
    outcome: ReportOutcome,
    summary: &str,
    attachment_id: Option<&str>,
) -> DaemonMessage {
    send(
        client,
        &ClientMessage::SendReport {
            outcome,
            summary: summary.to_string(),
            attachment_id: attachment_id.map(str::to_string),
        },
    )
    .await;
    read_response(client).await
}

pub(crate) async fn call_wait_for_report(
    client: &mut Connection,
    timeout_sec: u64,
) -> DaemonMessage {
    send(client, &ClientMessage::WaitForReport { timeout_sec }).await;
    read_response(client).await
}

/// Sends `wait_for_report` and returns once the wait is parked: frames on one
/// connection are handled in order, so the pong after it proves the handler
/// already registered the waiter.
pub(crate) async fn park_wait_for_report(client: &mut Connection, timeout_sec: u64) {
    send(client, &ClientMessage::WaitForReport { timeout_sec }).await;
    send(client, &ClientMessage::Ping).await;
    match read_response(client).await {
        DaemonMessage::Pong => {}
        other => panic!("expected pong, got {other:?}"),
    }
}

pub(crate) fn expect_report_sent(msg: DaemonMessage) -> (Option<String>, Option<ReportTaskRef>) {
    match msg {
        DaemonMessage::ReportSent {
            delivered_to, task, ..
        } => (delivered_to, task),
        other => panic!("expected report_sent, got {other:?}"),
    }
}

fn expect_reports(msg: DaemonMessage) -> Vec<ReceivedReport> {
    match msg {
        DaemonMessage::Reports { reports, .. } => reports,
        other => panic!("expected reports, got {other:?}"),
    }
}

fn unix_ms_now() -> u64 {
    let elapsed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("the clock is after the Unix epoch");
    u64::try_from(elapsed.as_millis()).expect("milliseconds fit in u64")
}

// --- the standing-report fact a window list carries --------------------------------

fn mark(seq: u64, state: ReportState) -> Option<TaskReportMark> {
    Some(TaskReportMark { seq, state })
}

/// Reads the next answer on a connection that may also be pushed `plan_changed`,
/// `status_changed` or view frames at any moment (`read_response` skips every one
/// of those but `plan_changed`).
async fn read_answer(client: &mut Connection) -> DaemonMessage {
    loop {
        match read_frame(client).await {
            DaemonMessage::PlanChanged { .. }
            | DaemonMessage::StatusChanged { .. }
            | DaemonMessage::Frame(_)
            | DaemonMessage::ChatChanged { .. }
            | DaemonMessage::ChatParticipantsChanged => continue,
            other => return other,
        }
    }
}

/// The `task_report` the daemon's window list carries for `window_id`.
async fn task_mark(client: &mut Connection, window_id: &str) -> Option<TaskReportMark> {
    send(client, &ClientMessage::ListWindows).await;
    match read_answer(client).await {
        DaemonMessage::WindowList { windows } => {
            windows
                .into_iter()
                .find(|window| window.window_id == window_id)
                .unwrap_or_else(|| panic!("{window_id} is not in the window list"))
                .task_report
        }
        other => panic!("expected window_list, got {other:?}"),
    }
}

/// Attaches `client` to `window_id` and returns the `task_report` the first
/// `status_changed` after the attach carries.
async fn task_mark_on_attach(client: &mut Connection, window_id: &str) -> Option<TaskReportMark> {
    send(
        client,
        &ClientMessage::AttachView {
            window_id: window_id.to_string(),
            size: None,
        },
    )
    .await;
    let mut attached = false;
    let mut first_status = None;
    loop {
        match read_frame(client).await {
            DaemonMessage::Attached { .. } => attached = true,
            DaemonMessage::StatusChanged {
                window_id: pushed,
                task_report,
                ..
            } if pushed == window_id && first_status.is_none() => first_status = Some(task_report),
            _ => {}
        }
        if attached && let Some(task_report) = first_status {
            return task_report;
        }
    }
}

/// Writes `text` as the user's keystrokes on an attached connection and returns once
/// the daemon has taken the write: frames on one connection are handled in order, so
/// the pong after it proves the write went through the window's input.
pub(crate) async fn type_and_sync(typist: &mut Connection, text: &str) {
    write_interactive_input(typist, text).await;
    send(typist, &ClientMessage::Ping).await;
    match read_response(typist).await {
        DaemonMessage::Pong => {}
        other => panic!("expected pong, got {other:?}"),
    }
}

/// Brings a window whose input was just typed into back to a confirmed `Idle`: the
/// ready line is what its detection definition reads as `idle`.
async fn settle_idle(typist: &mut Connection, observer: &mut Connection, window_id: &str) {
    type_and_sync(typist, CONTROL_READY_LINE).await;
    wait_until_status(observer, window_id, WindowStatus::Idle).await;
}

/// `interrupt_window` from a registered approver, whose connection is also pushed
/// `plan_changed`: the answer's `outcome`, or the error code it was refused with.
async fn approver_interrupt(client: &mut Connection, window_id: &str) -> Result<String, String> {
    send(
        client,
        &ClientMessage::InterruptWindow {
            window_id: window_id.to_string(),
        },
    )
    .await;
    match read_answer(client).await {
        DaemonMessage::Error { code, .. } => Err(code),
        answer @ DaemonMessage::WindowInterrupted { .. } => {
            let encoded = serde_json::to_value(&answer).expect("an answer encodes");
            Ok(encoded["outcome"].as_str().unwrap_or_default().to_string())
        }
        other => panic!("expected window_interrupted or an error, got {other:?}"),
    }
}

/// `close_window` from a registered approver (see [`approver_interrupt`]).
pub(crate) async fn approver_close(client: &mut Connection, window_id: &str) {
    send(
        client,
        &ClientMessage::CloseWindow {
            window_id: window_id.to_string(),
            force: None,
        },
    )
    .await;
    match read_answer(client).await {
        DaemonMessage::WindowClosed { window_id: closed } => assert_eq!(closed, window_id),
        other => panic!("expected window_closed, got {other:?}"),
    }
}

/// `set_plan_owner` from a registered approver (see [`approver_interrupt`]).
pub(crate) async fn approver_nominate(client: &mut Connection, plan_id: &str, window_id: &str) {
    send(
        client,
        &ClientMessage::SetPlanOwner {
            plan_id: plan_id.to_string(),
            window_id: window_id.to_string(),
        },
    )
    .await;
    match read_answer(client).await {
        DaemonMessage::PlanDetail { .. } => {}
        other => panic!("expected plan_detail, got {other:?}"),
    }
}

// --- Who becomes a window's opener ---------------------------------------

#[tokio::test]
async fn a_window_opened_by_an_identified_connection_becomes_its_opener_and_receives_its_report() {
    let dir = unique_temp_dir("report-opener-basic");
    let h = Harness::start_with_attachments("report-opener-basic", with_store(base_config(), &dir))
        .await;

    let window_a = h.open(echo_child_command(), None).await;
    let mut a = h.connect().await;
    identify(&mut a, &window_a).await;
    let window_b = call_open_window(&mut a, echo_child_command()).await;
    let mut b = h.connect().await;
    identify(&mut b, &window_b).await;

    let result = write_attachment(&mut b, "the long result").await;
    let mut outsider = h.connect().await;
    open_and_identify(&h, &mut outsider).await;
    expect_unreadable(&mut a, &result).await;

    let sent_after = unix_ms_now();
    let reply = call_send_report(
        &mut b,
        ReportOutcome::Succeeded,
        "build finished",
        Some(&result),
    )
    .await;
    let answered_before = unix_ms_now();
    let (delivered_to, task) = expect_report_sent(reply);
    assert_eq!(delivered_to.as_deref(), Some(window_a.as_str()));
    assert_eq!(task, None);

    let reports = expect_reports(call_wait_for_report(&mut a, 0).await);
    assert_eq!(reports.len(), 1);
    let report = &reports[0];
    assert_eq!(report.from_window_id, window_b);
    assert_eq!(report.outcome, ReportOutcome::Succeeded);
    assert_eq!(report.summary, "build finished");
    assert_eq!(report.attachment_id.as_deref(), Some(result.as_str()));
    expect_reads(&mut a, &result, "the long result").await;
    expect_unreadable(&mut outsider, &result).await;
    assert_eq!(report.task, None);
    assert!(
        (sent_after..=answered_before).contains(&report.at_ms),
        "at_ms {} must be the wall-clock time the report was received",
        report.at_ms
    );

    assert_eq!(
        task_mark(&mut b, &window_b).await,
        None,
        "a window bound to no task leaves no standing-report fact"
    );
}

/// A report no `wait_for_report` takes waits in its parent's inbox: the answer says
/// so and when the parent hears of it, and the notice the parent's door hands over
/// tells it to read the reports without waiting (a notice can arrive after they were
/// read, and a waiting call would then block on nothing).
#[tokio::test]
async fn a_report_no_wait_takes_is_answered_queued_and_its_notice_says_to_read_with_timeout_sec_0()
{
    let dir = unique_temp_dir("report-queued-notice");
    let h = Harness::start(
        "report-queued-notice",
        detection_config(&dir, base_config()),
    )
    .await;
    let mut a = h.connect().await;
    let window_a = open_wait_window(&h, &mut a, CONTROL_DETECTION_NAME).await;
    identify(&mut a, &window_a).await;
    let window_b = call_open_window(&mut a, echo_child_command()).await;
    let mut b = h.connect().await;
    identify(&mut b, &window_b).await;

    let reply = call_send_report(&mut b, ReportOutcome::Succeeded, "queued report", None).await;
    assert_eq!(state_of(&reply).as_deref(), Some("queued"), "{reply:?}");
    let note = note_of(&reply)
        .unwrap_or_else(|| panic!("a waiting report's answer says when it is handed over"));
    assert!(!note.is_empty());
    let (delivered_to, _) = expect_report_sent(reply);
    assert_eq!(delivered_to.as_deref(), Some(window_a.as_str()));

    until("the report notice to reach the parent's inbox", || {
        entry(&h, &window_a).inbox().pending_count() > 0
    })
    .await;
    let notice = take_and_print(&h, &window_a).await;
    assert!(notice.contains("[yagura report]"), "{notice:?}");
    assert!(
        notice.contains("timeout_sec: 0"),
        "the notice must say to call wait_for_report with timeout_sec: 0: {notice:?}"
    );
}

#[tokio::test]
async fn a_window_opened_from_a_profile_by_an_identified_connection_becomes_its_opener() {
    let dir = unique_temp_dir("report-opener-profile-open");
    let profiles_dir = dir.join("profiles");
    std::fs::create_dir_all(&profiles_dir).expect("create profiles dir");
    write_plain_profile(&profiles_dir, "report-profile", "Report Profile");
    let h = Harness::start(
        "report-opener-profile-open",
        profile_open_config(profiles_dir),
    )
    .await;

    let window_a = h.open(echo_child_command(), None).await;
    let mut a = h.connect().await;
    identify(&mut a, &window_a).await;

    send(&mut a, &OpenRequest::profile("report-profile").message()).await;
    let window_b = match read_response(&mut a).await {
        DaemonMessage::WindowOpened { window_id, .. } => window_id,
        other => panic!("expected window_opened, got {other:?}"),
    };

    let mut b = h.connect().await;
    identify(&mut b, &window_b).await;
    let reply = call_send_report(&mut b, ReportOutcome::Succeeded, "profile-opened", None).await;
    let (delivered_to, _) = expect_report_sent(reply);
    assert_eq!(delivered_to.as_deref(), Some(window_a.as_str()));
}

#[tokio::test]
async fn a_window_opened_via_a_profile_addressed_send_handoff_becomes_its_opener() {
    let tree = TempDir::new("yagura-cli-test", "report-opener-handoff-profile");
    let profiles_dir = tree.make_dir("profiles");
    let detection_dir = tree.make_dir("detection");
    write_profile(
        &profiles_dir,
        "report-handoff-profile",
        &launch_prompt_profile_source("Report Handoff Profile", None, ""),
    );
    let config = handoff_profile_config(
        Some(profiles_dir),
        empty_lookup(),
        &detection_dir,
        None,
        Some(policy(&["send_handoff"])),
        30,
    );
    let dir = unique_temp_dir("report-opener-handoff-profile");
    let h =
        Harness::start_with_attachments("report-opener-handoff-profile", with_store(config, &dir))
            .await;

    let window_a = h.open(echo_child_command(), None).await;
    let mut a = h.connect().await;
    identify(&mut a, &window_a).await;
    let brief = write_attachment(&mut a, "the long brief").await;

    send(
        &mut a,
        &ClientMessage::SendHandoff {
            window_id: None,
            profile: Some("report-handoff-profile".to_string()),
            cwd: None,
            name: None,
            model: None,
            effort: None,
            reference: "src/foo.rs".to_string(),
            note: "look here".to_string(),
            attachment_id: Some(brief.clone()),
        },
    )
    .await;
    let (window_b, _opened, _delivery) = expect_handoff_sent(read_response(&mut a).await);

    let mut b = h.connect().await;
    identify(&mut b, &window_b).await;
    expect_reads(&mut b, &brief, "the long brief").await;
    let reply = call_send_report(&mut b, ReportOutcome::Succeeded, "handoff-opened", None).await;
    let (delivered_to, _) = expect_report_sent(reply);
    assert_eq!(delivered_to.as_deref(), Some(window_a.as_str()));

    h.registry.terminate_all().await;
}

#[tokio::test]
async fn a_window_opened_by_an_approver_or_external_connection_has_no_parent() {
    let h = Harness::start("report-opener-scope", base_config()).await;

    let mut approver = approver_connection(&h).await;
    let window_by_approver = call_open_window(&mut approver, echo_child_command()).await;
    let mut b1 = h.connect().await;
    identify(&mut b1, &window_by_approver).await;
    let reply = call_send_report(&mut b1, ReportOutcome::Succeeded, "no parent", None).await;
    expect_error(reply, "invalid_state");

    let mut external = h.connect().await;
    let window_by_external = call_open_window(&mut external, echo_child_command()).await;
    let mut b2 = h.connect().await;
    identify(&mut b2, &window_by_external).await;
    let reply = call_send_report(&mut b2, ReportOutcome::Succeeded, "no parent", None).await;
    expect_error(reply, "invalid_state");
}

// --- Authorization scope ------------------------------------------------

#[tokio::test]
async fn send_report_and_wait_for_report_are_refused_for_external_and_approver_connections() {
    let h = Harness::start("report-authz-scope", base_config()).await;

    let mut external = h.connect().await;
    expect_error(
        call_send_report(
            &mut external,
            ReportOutcome::Succeeded,
            "not a window",
            None,
        )
        .await,
        "auth_failed",
    );
    expect_error(call_wait_for_report(&mut external, 0).await, "auth_failed");

    let mut approver = approver_connection(&h).await;
    expect_error(
        call_send_report(
            &mut approver,
            ReportOutcome::Succeeded,
            "not a window",
            None,
        )
        .await,
        "auth_failed",
    );
    expect_error(call_wait_for_report(&mut approver, 0).await, "auth_failed");
}

// --- Argument validation -------------------------------------------------

#[tokio::test]
async fn send_report_rejects_a_malformed_summary_or_attachment_before_ever_delivering_it() {
    let dir = unique_temp_dir("report-validation");
    let h =
        Harness::start_with_attachments("report-validation", with_store(base_config(), &dir)).await;
    let window_a = h.open(echo_child_command(), None).await;
    let mut a = h.connect().await;
    identify(&mut a, &window_a).await;
    let window_b = call_open_window(&mut a, echo_child_command()).await;
    let mut b = h.connect().await;
    identify(&mut b, &window_b).await;

    let too_long_summary = "x".repeat(REPORT_SUMMARY_MAX_BYTES + 1);
    let bad_summaries: [&str; 4] = [
        "",
        "line one\nline two",
        "poison-\u{7}-value",
        &too_long_summary,
    ];
    for summary in bad_summaries {
        let message = expect_error(
            call_send_report(&mut b, ReportOutcome::Succeeded, summary, None).await,
            "invalid_argument",
        );
        assert!(
            !message.contains("poison-"),
            "a rejected summary must never be echoed back, got {message:?}"
        );
    }

    let own = write_attachment(&mut a, "the parent's own").await;
    for (attachment_id, code) in [
        ("poison-value", "invalid_argument"),
        (own.as_str(), "attachment_not_found"),
    ] {
        let reply = call_send_report(
            &mut b,
            ReportOutcome::Succeeded,
            "done",
            Some(attachment_id),
        )
        .await;
        assert!(!expect_error(reply, code).contains(attachment_id));
    }
    assert!(expect_reports(call_wait_for_report(&mut a, 0).await).is_empty());
}

// --- Opener closed, non-task window --------------------------------------

#[tokio::test]
async fn a_non_task_windows_report_is_refused_once_its_opener_has_closed() {
    let h = Harness::start("report-opener-closed", base_config()).await;
    let window_a = h.open(echo_child_command(), None).await;
    let mut a = h.connect().await;
    identify(&mut a, &window_a).await;
    let window_b = call_open_window(&mut a, echo_child_command()).await;
    let mut b = h.connect().await;
    identify(&mut b, &window_b).await;

    let mut approver = approver_connection(&h).await;
    close_window(&mut approver, &window_a).await;

    let reply = call_send_report(&mut b, ReportOutcome::Succeeded, "opener is gone", None).await;
    expect_error(reply, "invalid_state");
}

// --- Task-bound windows report to the plan's owner --------------------------

#[tokio::test]
async fn a_bound_windows_report_reaches_the_plans_alive_owner_and_lands_on_the_task() {
    let dir = unique_temp_dir("report-task-basic");
    let profiles_dir = dir.join("profiles");
    std::fs::create_dir_all(&profiles_dir).expect("create profiles dir");
    write_plain_profile(&profiles_dir, "report-task-profile", "Report Task Profile");
    // `0x03` would end the `ready_child` task window on Windows.
    let config = DaemonConfig {
        interrupt_bytes: b"REPORT-INTERRUPT-KEY\r\n".to_vec(),
        ..detection_config(
            &dir,
            report_ledger_config(&dir, profiles_dir, &["close_window"]),
        )
    };
    let (h, _locks) = Harness::start_with_ledger("report-task-basic", config).await;
    store::wire_into(&h.registry, Some(dir.join("plan.db")));

    let mut owner = h.connect().await;
    let owner_window = open_and_identify(&h, &mut owner).await;
    let plan = create_ok(
        &mut owner,
        "plan",
        vec![
            task_with_profile("t1", "report-task-profile"),
            task_with_profile("t2", "report-task-profile"),
        ],
    )
    .await;
    let (_, _, bound_window, _) =
        expect_task_window_opened(open_task_window(&mut owner, &plan.plan_id, "t1").await);
    let mut bound = h.connect().await;
    identify(&mut bound, &bound_window).await;
    let (_, _, sibling_window, _) =
        expect_task_window_opened(open_task_window(&mut owner, &plan.plan_id, "t2").await);
    let mut sibling = h.connect().await;
    identify(&mut sibling, &sibling_window).await;
    let result = write_attachment(&mut bound, "the long result").await;

    let mut approver = approver_connection(&h).await;
    wait_until_status(&mut owner, &bound_window, WindowStatus::Idle).await;

    let reply = call_send_report(
        &mut bound,
        ReportOutcome::Succeeded,
        "the build passed",
        Some(&result),
    )
    .await;
    let (delivered_to, task) = expect_report_sent(reply);
    assert_eq!(delivered_to.as_deref(), Some(owner_window.as_str()));
    assert_eq!(
        task,
        Some(ReportTaskRef {
            plan_id: plan.plan_id.clone(),
            task_id: "t1".to_string(),
        })
    );

    expect_plan_changed(&mut approver, &plan.plan_id).await;

    let reports = expect_reports(call_wait_for_report(&mut owner, 0).await);
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].from_window_id, bound_window);
    assert_eq!(reports[0].outcome, ReportOutcome::Succeeded);
    assert_eq!(reports[0].summary, "the build passed");
    assert_eq!(reports[0].attachment_id.as_deref(), Some(result.as_str()));
    expect_reads(&mut owner, &result, "the long result").await;
    expect_unreadable(&mut sibling, &result).await;
    let seen = expect_plan_detail(get_plan(&mut sibling, &plan.plan_id).await);
    assert_eq!(
        task_info(&seen, "t1").report,
        None,
        "another task's window is not shown the report"
    );
    assert_eq!(
        reports[0].task,
        Some(ReportTaskRef {
            plan_id: plan.plan_id.clone(),
            task_id: "t1".to_string(),
        })
    );
    assert!(reports[0].at_ms > 0);

    let detail = expect_plan_detail(get_plan(&mut owner, &plan.plan_id).await);
    let report = task_info(&detail, "t1")
        .report
        .as_ref()
        .expect("t1 must carry the recorded report");
    assert_eq!(report.outcome, ReportOutcome::Succeeded);
    assert_eq!(report.summary, "the build passed");
    assert_eq!(report.attachment_id.as_deref(), Some(result.as_str()));
    assert!(report.reported_at > 0);

    // The window now waits on its owner: the report stands until a new
    // instruction reaches the window.
    assert_eq!(
        task_mark(&mut owner, &bound_window).await,
        mark(1, ReportState::Standing)
    );
    let mut late = h.connect().await;
    assert_eq!(
        task_mark_on_attach(&mut late, &bound_window).await,
        mark(1, ReportState::Standing),
        "the first status an attaching view receives carries the same fact"
    );

    let mut typist = h.connect().await;
    attach(&mut typist, &bound_window).await;
    type_and_sync(&mut typist, "draft without enter").await;
    type_and_sync(&mut typist, "\x1b").await;
    assert_eq!(
        task_mark(&mut owner, &bound_window).await,
        mark(1, ReportState::Standing),
        "typing with no Enter is not a new instruction"
    );
    type_and_sync(&mut typist, "go on\r").await;
    assert_eq!(
        task_mark(&mut owner, &bound_window).await,
        mark(1, ReportState::Instruction),
        "a submitted line is a new instruction"
    );

    // A report sent once the window is confirmed idle again stands again,
    // under the next seq.
    settle_idle(&mut typist, &mut owner, &bound_window).await;
    let reply = call_send_report(&mut bound, ReportOutcome::Succeeded, "second", None).await;
    expect_report_sent(reply);
    assert_eq!(
        expect_reports(call_wait_for_report(&mut owner, 0).await).len(),
        1
    );
    assert_eq!(
        task_mark(&mut owner, &bound_window).await,
        mark(2, ReportState::Standing)
    );

    // An interrupt hands the CLI no work, whoever sends it and however it reaches the
    // window: the report still stands.
    assert_eq!(
        approver_interrupt(&mut approver, &bound_window).await,
        Ok("interrupted".to_string())
    );
    assert_eq!(
        task_mark(&mut owner, &bound_window).await,
        mark(2, ReportState::Standing),
        "an interrupt is not a new instruction"
    );

    // A submitted line after it is.
    type_and_sync(&mut typist, "carry on\r").await;
    assert_eq!(
        task_mark(&mut owner, &bound_window).await,
        mark(2, ReportState::Instruction),
        "a submitted line after the interrupt is a new instruction"
    );

    // A report a new instruction released no longer waits on its owner, so the owner
    // closing afterwards leaves the reason as it was.
    approver_close(&mut approver, &owner_window).await;
    assert_eq!(
        task_mark(&mut typist, &bound_window).await,
        mark(2, ReportState::Instruction),
        "an owner closing after an instruction does not turn it into a missing reader"
    );
}

#[tokio::test]
async fn a_bound_windows_report_still_lands_on_the_task_once_its_owner_has_closed() {
    let dir = unique_temp_dir("report-task-dead-owner");
    let profiles_dir = dir.join("profiles");
    std::fs::create_dir_all(&profiles_dir).expect("create profiles dir");
    write_plain_profile(&profiles_dir, "report-task-profile", "Report Task Profile");
    let (h, _locks) = Harness::start_with_ledger(
        "report-task-dead-owner",
        detection_config(
            &dir,
            report_ledger_config(&dir, profiles_dir, &["close_window"]),
        ),
    )
    .await;

    let mut owner = h.connect().await;
    let owner_window = open_and_identify(&h, &mut owner).await;
    let plan = create_ok(
        &mut owner,
        "plan",
        vec![task_with_profile("t1", "report-task-profile")],
    )
    .await;
    let (_, _, bound_window, _) =
        expect_task_window_opened(open_task_window(&mut owner, &plan.plan_id, "t1").await);
    let mut bound = h.connect().await;
    identify(&mut bound, &bound_window).await;

    wait_until_status(&mut bound, &bound_window, WindowStatus::Idle).await;
    let mut approver = approver_connection(&h).await;
    close_window(&mut approver, &owner_window).await;

    let reply =
        call_send_report(&mut bound, ReportOutcome::Failed, "the owner is gone", None).await;
    let (delivered_to, task) = expect_report_sent(reply);
    assert_eq!(delivered_to, None);
    assert_eq!(task.map(|t| t.task_id), Some("t1".to_string()));
    assert_eq!(
        task_mark(&mut bound, &bound_window).await,
        mark(1, ReportState::NoReader),
        "a report nobody was alive to hear is born with no reader"
    );

    let detail = expect_plan_detail(get_plan(&mut bound, &plan.plan_id).await);
    let report = task_info(&detail, "t1")
        .report
        .as_ref()
        .expect("the report must still be recorded even with no live owner to deliver to");
    assert_eq!(report.outcome, ReportOutcome::Failed);
    assert_eq!(report.summary, "the owner is gone");
}

#[tokio::test]
async fn a_bound_windows_report_follows_an_owner_nomination_not_the_windows_own_opener() {
    let dir = unique_temp_dir("report-task-renominate");
    let profiles_dir = dir.join("profiles");
    std::fs::create_dir_all(&profiles_dir).expect("create profiles dir");
    write_plain_profile(&profiles_dir, "report-task-profile", "Report Task Profile");
    let (h, _locks) = Harness::start_with_ledger(
        "report-task-renominate",
        report_ledger_config(&dir, profiles_dir, &[]),
    )
    .await;

    let mut owner_a = h.connect().await;
    open_and_identify(&h, &mut owner_a).await;
    let plan = create_ok(
        &mut owner_a,
        "plan",
        vec![task_with_profile("t1", "report-task-profile")],
    )
    .await;
    let (_, _, bound_window, _) =
        expect_task_window_opened(open_task_window(&mut owner_a, &plan.plan_id, "t1").await);
    let mut bound = h.connect().await;
    identify(&mut bound, &bound_window).await;

    let mut owner_b = h.connect().await;
    let window_b = open_and_identify(&h, &mut owner_b).await;

    let mut approver = approver_connection(&h).await;
    expect_plan_detail(set_plan_owner(&mut approver, &plan.plan_id, &window_b).await);

    let reply = call_send_report(
        &mut bound,
        ReportOutcome::Succeeded,
        "after nomination",
        None,
    )
    .await;
    let (delivered_to, _) = expect_report_sent(reply);
    assert_eq!(delivered_to.as_deref(), Some(window_b.as_str()));

    let reports = expect_reports(call_wait_for_report(&mut owner_b, 0).await);
    assert_eq!(reports.len(), 1);
    let leftover = expect_reports(call_wait_for_report(&mut owner_a, 0).await);
    assert!(
        leftover.is_empty(),
        "the superseded owner must not have received the report"
    );
}

/// The fact is read against the plan's owner now, not the one the report was
/// sent to: nominating another owner moves the report with it. The owner is
/// nominated after the report, the opposite order of the test above.
#[tokio::test]
async fn a_standing_report_follows_a_later_owner_nomination_and_ends_with_the_new_owner() {
    let dir = unique_temp_dir("report-task-renominate-standing");
    let profiles_dir = dir.join("profiles");
    std::fs::create_dir_all(&profiles_dir).expect("create profiles dir");
    write_plain_profile(&profiles_dir, "report-task-profile", "Report Task Profile");
    let (h, _locks) = Harness::start_with_ledger(
        "report-task-renominate-standing",
        detection_config(
            &dir,
            report_ledger_config(&dir, profiles_dir, &["close_window"]),
        ),
    )
    .await;
    store::wire_into(&h.registry, Some(dir.join("plan.db")));

    let mut owner_a = h.connect().await;
    let window_a = open_and_identify(&h, &mut owner_a).await;
    let plan = create_ok(
        &mut owner_a,
        "plan",
        vec![task_with_profile("t1", "report-task-profile")],
    )
    .await;
    let (_, _, bound_window, _) =
        expect_task_window_opened(open_task_window(&mut owner_a, &plan.plan_id, "t1").await);
    let mut bound = h.connect().await;
    identify(&mut bound, &bound_window).await;
    let mut owner_b = h.connect().await;
    let window_b = open_and_identify(&h, &mut owner_b).await;
    let mut owner_c = h.connect().await;
    let window_c = open_and_identify(&h, &mut owner_c).await;

    wait_until_status(&mut owner_a, &bound_window, WindowStatus::Idle).await;
    let result = write_attachment(&mut bound, "the long result").await;
    let reply =
        call_send_report(&mut bound, ReportOutcome::Succeeded, "first", Some(&result)).await;
    let (delivered_to, _) = expect_report_sent(reply);
    assert_eq!(delivered_to.as_deref(), Some(window_a.as_str()));
    assert_eq!(
        expect_reports(call_wait_for_report(&mut owner_a, 0).await).len(),
        1
    );
    assert_eq!(
        task_mark(&mut owner_a, &bound_window).await,
        mark(1, ReportState::Standing)
    );

    let mut approver = approver_connection(&h).await;
    expect_unreadable(&mut owner_b, &result).await;
    approver_nominate(&mut approver, &plan.plan_id, &window_b).await;
    expect_reads(&mut owner_b, &result, "the long result").await;
    assert_eq!(
        task_mark(&mut owner_a, &bound_window).await,
        mark(1, ReportState::Standing),
        "nominating does not release a report"
    );
    approver_close(&mut approver, &window_a).await;
    assert_eq!(
        task_mark(&mut owner_b, &bound_window).await,
        mark(1, ReportState::Standing),
        "the superseded owner closing is no reason to call the user"
    );
    approver_close(&mut approver, &window_b).await;
    assert_eq!(
        task_mark(&mut owner_c, &bound_window).await,
        mark(1, ReportState::NoReader),
        "the current owner is gone"
    );

    approver_nominate(&mut approver, &plan.plan_id, &window_c).await;
    assert_eq!(
        task_mark(&mut owner_c, &bound_window).await,
        mark(2, ReportState::Standing),
        "a live owner stands again, under the next seq so a reader that saw it released accepts it"
    );
}

#[tokio::test]
async fn a_reports_stale_window_identity_is_refused_once_its_task_has_been_rebound() {
    let dir = unique_temp_dir("report-task-rebind-stale");
    let profiles_dir = dir.join("profiles");
    std::fs::create_dir_all(&profiles_dir).expect("create profiles dir");
    write_plain_profile(&profiles_dir, "report-task-profile", "Report Task Profile");
    let (h, _locks) = Harness::start_with_ledger(
        "report-task-rebind-stale",
        report_ledger_config(&dir, profiles_dir, &["close_window"]),
    )
    .await;

    let mut owner = h.connect().await;
    open_and_identify(&h, &mut owner).await;
    let plan = create_ok(
        &mut owner,
        "plan",
        vec![task_with_profile("t1", "report-task-profile")],
    )
    .await;
    let (_, _, window_1, _) =
        expect_task_window_opened(open_task_window(&mut owner, &plan.plan_id, "t1").await);

    let mut approver = approver_connection(&h).await;
    close_window(&mut approver, &window_1).await;

    let (_, _, window_2, _) =
        expect_task_window_opened(open_task_window(&mut owner, &plan.plan_id, "t1").await);
    assert_ne!(window_1, window_2);

    let mut stale = h.connect().await;
    identify(&mut stale, &window_1).await;
    let reply = call_send_report(&mut stale, ReportOutcome::Failed, "stale attempt", None).await;
    expect_error(reply, "invalid_state");

    let detail = expect_plan_detail(get_plan(&mut owner, &plan.plan_id).await);
    assert!(task_info(&detail, "t1").report.is_none());

    let reports = expect_reports(call_wait_for_report(&mut owner, 0).await);
    assert!(reports.is_empty());
}

#[tokio::test]
async fn a_bound_windows_report_is_refused_once_its_task_was_dropped_from_the_plan() {
    let dir = unique_temp_dir("report-task-dropped");
    let profiles_dir = dir.join("profiles");
    std::fs::create_dir_all(&profiles_dir).expect("create profiles dir");
    write_plain_profile(&profiles_dir, "report-task-profile", "Report Task Profile");
    let (h, _locks) = Harness::start_with_ledger(
        "report-task-dropped",
        detection_config(&dir, report_ledger_config(&dir, profiles_dir, &[])),
    )
    .await;

    let mut owner = h.connect().await;
    open_and_identify(&h, &mut owner).await;
    let plan = create_ok(
        &mut owner,
        "plan",
        vec![task_with_profile("t1", "report-task-profile")],
    )
    .await;
    let (_, _, bound_window, _) =
        expect_task_window_opened(open_task_window(&mut owner, &plan.plan_id, "t1").await);
    let mut bound = h.connect().await;
    identify(&mut bound, &bound_window).await;

    wait_until_status(&mut owner, &bound_window, WindowStatus::Idle).await;
    let reply = call_send_report(&mut bound, ReportOutcome::Succeeded, "before", None).await;
    expect_report_sent(reply);
    assert_eq!(
        expect_reports(call_wait_for_report(&mut owner, 0).await).len(),
        1
    );
    assert_eq!(
        task_mark(&mut owner, &bound_window).await,
        mark(1, ReportState::Standing)
    );

    expect_plan_detail(update_plan(&mut owner, &plan.plan_id, vec![task("t2")]).await);
    assert_eq!(
        task_mark(&mut owner, &bound_window).await,
        mark(1, ReportState::NoReader),
        "dropping the task unbinds the window, which leaves its report no reader"
    );

    let reply = call_send_report(&mut bound, ReportOutcome::Succeeded, "orphaned", None).await;
    expect_error(reply, "invalid_state");

    let reports = expect_reports(call_wait_for_report(&mut owner, 0).await);
    assert!(reports.is_empty());
}

#[tokio::test]
async fn a_bound_windows_report_is_refused_once_the_plan_is_deleted_and_leaves_no_lock_table_entry()
{
    let dir = unique_temp_dir("report-task-plan-deleted");
    let profiles_dir = dir.join("profiles");
    std::fs::create_dir_all(&profiles_dir).expect("create profiles dir");
    write_plain_profile(&profiles_dir, "report-task-profile", "Report Task Profile");
    let (h, locks) = Harness::start_with_ledger(
        "report-task-plan-deleted",
        detection_config(&dir, report_ledger_config(&dir, profiles_dir, &[])),
    )
    .await;

    let mut owner = h.connect().await;
    open_and_identify(&h, &mut owner).await;
    let plan = create_ok(
        &mut owner,
        "plan",
        vec![task_with_profile("t1", "report-task-profile")],
    )
    .await;
    let (_, _, bound_window, _) =
        expect_task_window_opened(open_task_window(&mut owner, &plan.plan_id, "t1").await);
    let mut bound = h.connect().await;
    identify(&mut bound, &bound_window).await;

    wait_until_status(&mut owner, &bound_window, WindowStatus::Idle).await;
    let reply = call_send_report(&mut bound, ReportOutcome::Succeeded, "before", None).await;
    expect_report_sent(reply);
    assert_eq!(
        expect_reports(call_wait_for_report(&mut owner, 0).await).len(),
        1
    );
    assert_eq!(
        task_mark(&mut owner, &bound_window).await,
        mark(1, ReportState::Standing)
    );

    let reply = delete_plan(&mut owner, &plan.plan_id).await;
    assert!(matches!(reply, DaemonMessage::PlanDeleted { .. }));
    assert_eq!(
        task_mark(&mut owner, &bound_window).await,
        mark(1, ReportState::NoReader),
        "deleting the plan unbinds the window, which leaves its report no reader"
    );
    let after_delete = locks.len();

    let reply = call_send_report(&mut bound, ReportOutcome::Succeeded, "too late", None).await;
    expect_error(reply, "invalid_state");
    assert_eq!(
        locks.len(),
        after_delete,
        "a report against a deleted plan must not leave a fresh lock-table entry behind"
    );
}

fn awaited_window_ids(msg: DaemonMessage) -> Vec<String> {
    match msg {
        DaemonMessage::Reports {
            reports,
            awaiting: Some(awaiting),
            ..
        } if reports.is_empty() => awaiting.into_iter().map(|w| w.window_id).collect(),
        other => panic!("expected an empty reports answer carrying awaiting, got {other:?}"),
    }
}

#[tokio::test]
async fn a_task_window_whose_plan_was_deleted_is_no_longer_awaited_by_the_window_that_opened_it() {
    let dir = unique_temp_dir("report-task-plan-deleted-awaiting");
    let profiles_dir = dir.join("profiles");
    std::fs::create_dir_all(&profiles_dir).expect("create profiles dir");
    write_plain_profile(&profiles_dir, "report-task-profile", "Report Task Profile");
    let (h, _locks) = Harness::start_with_ledger(
        "report-task-plan-deleted-awaiting",
        report_ledger_config(&dir, profiles_dir, &[]),
    )
    .await;

    // The owner is also the task window's opener, the window it would wrongly
    // fall back to.
    let mut owner = h.connect().await;
    open_and_identify(&h, &mut owner).await;
    let plan = create_ok(
        &mut owner,
        "plan",
        vec![task_with_profile("t1", "report-task-profile")],
    )
    .await;
    let (_, _, bound_window, _) =
        expect_task_window_opened(open_task_window(&mut owner, &plan.plan_id, "t1").await);
    assert_eq!(
        awaited_window_ids(call_wait_for_report(&mut owner, 0).await),
        vec![bound_window.clone()]
    );

    let reply = delete_plan(&mut owner, &plan.plan_id).await;
    assert!(matches!(reply, DaemonMessage::PlanDeleted { .. }));

    assert!(
        !awaited_window_ids(call_wait_for_report(&mut owner, 0).await).contains(&bound_window),
        "a task window whose report is refused must not be listed as one still to report"
    );
}

// --- Inbox size cap ---------------------------------------------------------

#[tokio::test]
async fn a_full_inbox_refuses_the_next_report_after_accepting_every_report_up_to_the_cap() {
    let h = Harness::start("report-inbox-full", base_config()).await;

    let window_a = h.open(echo_child_command(), None).await;
    let mut a = h.connect().await;
    identify(&mut a, &window_a).await;
    let window_b = call_open_window(&mut a, echo_child_command()).await;
    let mut b = h.connect().await;
    identify(&mut b, &window_b).await;

    for i in 0..REPORT_INBOX_MAX {
        let reply = call_send_report(
            &mut b,
            ReportOutcome::Succeeded,
            &format!("report {i}"),
            None,
        )
        .await;
        let (delivered_to, _) = expect_report_sent(reply);
        assert_eq!(delivered_to.as_deref(), Some(window_a.as_str()));
    }

    let reply = call_send_report(&mut b, ReportOutcome::Succeeded, "one too many", None).await;
    expect_error(reply, "resource_exhausted");
}

#[tokio::test]
async fn a_full_inbox_refuses_a_bound_windows_report_too_and_never_writes_it_to_the_ledger() {
    let dir = unique_temp_dir("report-inbox-full-task");
    let profiles_dir = dir.join("profiles");
    std::fs::create_dir_all(&profiles_dir).expect("create profiles dir");
    write_plain_profile(&profiles_dir, "report-task-profile", "Report Task Profile");
    let (h, _locks) = Harness::start_with_ledger(
        "report-inbox-full-task",
        report_ledger_config(&dir, profiles_dir, &[]),
    )
    .await;
    store::wire_into(&h.registry, Some(dir.join("plan.db")));

    let mut owner = h.connect().await;
    open_and_identify(&h, &mut owner).await;
    let plan = create_ok(
        &mut owner,
        "plan",
        vec![task_with_profile("t1", "report-task-profile")],
    )
    .await;
    let (_, _, bound_window, _) =
        expect_task_window_opened(open_task_window(&mut owner, &plan.plan_id, "t1").await);
    let mut bound = h.connect().await;
    identify(&mut bound, &bound_window).await;

    let filler_window = call_open_window(&mut owner, echo_child_command()).await;
    let mut filler = h.connect().await;
    identify(&mut filler, &filler_window).await;
    for i in 0..REPORT_INBOX_MAX {
        expect_report_sent(
            call_send_report(
                &mut filler,
                ReportOutcome::Succeeded,
                &format!("filler {i}"),
                None,
            )
            .await,
        );
    }

    let result = write_attachment(&mut bound, "the long result").await;
    let reply = call_send_report(
        &mut bound,
        ReportOutcome::Succeeded,
        "task done",
        Some(&result),
    )
    .await;
    expect_error(reply, "resource_exhausted");
    expect_unreadable(&mut owner, &result).await;

    let detail = expect_plan_detail(get_plan(&mut bound, &plan.plan_id).await);
    assert!(
        task_info(&detail, "t1").report.is_none(),
        "a report refused for a full inbox must not be written to the ledger either"
    );
}

// --- wait_for_report --------------------------------------------------------

#[tokio::test]
async fn wait_for_report_drains_every_waiting_report_and_leaves_the_inbox_empty() {
    let h = Harness::start("report-wait-drain", base_config()).await;
    let window_a = h.open(echo_child_command(), None).await;
    let mut a = h.connect().await;
    identify(&mut a, &window_a).await;
    let window_b = call_open_window(&mut a, echo_child_command()).await;
    let mut b = h.connect().await;
    identify(&mut b, &window_b).await;

    expect_report_sent(call_send_report(&mut b, ReportOutcome::Succeeded, "first", None).await);
    expect_report_sent(call_send_report(&mut b, ReportOutcome::Failed, "second", None).await);

    let reports = expect_reports(call_wait_for_report(&mut a, 0).await);
    assert_eq!(reports.len(), 2);
    assert_eq!(reports[0].summary, "first");
    assert_eq!(reports[1].summary, "second");

    let reports = expect_reports(call_wait_for_report(&mut a, 0).await);
    assert!(reports.is_empty());
}

#[tokio::test]
async fn wait_for_report_returns_as_soon_as_a_report_arrives_and_empty_on_a_bare_timeout() {
    let h = Harness::start("report-wait-arrival", base_config()).await;
    let window_a = h.open(echo_child_command(), None).await;

    let mut idle = h.connect().await;
    identify(&mut idle, &window_a).await;
    let empty = expect_reports(call_wait_for_report(&mut idle, 1).await);
    assert!(empty.is_empty());

    let window_b = call_open_window(&mut idle, echo_child_command()).await;
    let mut b = h.connect().await;
    identify(&mut b, &window_b).await;

    let mut waiter = h.connect().await;
    identify(&mut waiter, &window_a).await;
    park_wait_for_report(&mut waiter, 10).await;
    expect_report_sent(
        call_send_report(
            &mut b,
            ReportOutcome::Succeeded,
            "arrived while waiting",
            None,
        )
        .await,
    );

    let reports = expect_reports(read_response(&mut waiter).await);
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].summary, "arrived while waiting");
}

#[tokio::test]
async fn wait_for_report_rejects_a_timeout_over_the_configured_maximum_and_accepts_one_exactly_at_it()
 {
    let mut config = base_config();
    config.wait_timeout_max_secs = 5;
    let h = Harness::start("report-wait-timeout-cap", config).await;
    let window_a = h.open(echo_child_command(), None).await;
    let mut a = h.connect().await;
    identify(&mut a, &window_a).await;
    let window_b = call_open_window(&mut a, echo_child_command()).await;
    let mut b = h.connect().await;
    identify(&mut b, &window_b).await;
    expect_report_sent(
        call_send_report(&mut b, ReportOutcome::Succeeded, "at the cap", None).await,
    );

    let reply = call_wait_for_report(&mut a, 6).await;
    expect_error(reply, "invalid_argument");

    // The report is already queued, so the call returns without waiting.
    let reports = expect_reports(call_wait_for_report(&mut a, 5).await);
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].summary, "at the cap");
}

#[tokio::test]
async fn wait_for_report_shares_its_connections_waiter_budget_with_wait_for_status() {
    let mut config = base_config();
    config.max_waiters_per_conn = 1;
    let h = Harness::start("report-wait-shared-budget", config).await;
    let window_a = h.open(echo_child_command(), None).await;
    let mut a = h.connect().await;
    identify(&mut a, &window_a).await;

    let unknown_window = h.open_unknown_window().await;
    send(
        &mut a,
        &ClientMessage::WaitForStatus {
            window_id: unknown_window,
            target_status: WindowStatus::WaitingInput,
            timeout_sec: 60,
        },
    )
    .await;
    // Frames on one connection are handled in order, so the pong proves the
    // wait above is already parked.
    send(&mut a, &ClientMessage::Ping).await;
    match read_response(&mut a).await {
        DaemonMessage::Pong => {}
        other => panic!("expected pong, got {other:?}"),
    }

    let reply = call_wait_for_report(&mut a, 1).await;
    expect_error(reply, "resource_exhausted");

    // A zero timeout never parks a wait, so it needs no budget.
    let reports = expect_reports(call_wait_for_report(&mut a, 0).await);
    assert!(reports.is_empty());
}

#[tokio::test]
async fn a_report_that_arrives_after_its_waiting_connection_disconnects_is_not_lost() {
    let h = Harness::start("report-wait-disconnect", base_config()).await;
    let window_a = h.open(echo_child_command(), None).await;
    let mut a1 = h.connect().await;
    identify(&mut a1, &window_a).await;
    let window_b = call_open_window(&mut a1, echo_child_command()).await;

    park_wait_for_report(&mut a1, 30).await;
    drop(a1);
    common::wait_until_no_connection_claims(&h.registry, &window_a).await;

    let mut b = h.connect().await;
    identify(&mut b, &window_b).await;
    let (delivered_to, _) = expect_report_sent(
        call_send_report(&mut b, ReportOutcome::Succeeded, "after disconnect", None).await,
    );
    assert_eq!(delivered_to.as_deref(), Some(window_a.as_str()));

    let mut a2 = h.connect().await;
    identify(&mut a2, &window_a).await;
    let reports = expect_reports(call_wait_for_report(&mut a2, 0).await);
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].summary, "after disconnect");
}

#[tokio::test]
async fn a_report_handed_directly_to_a_waiter_never_also_sits_in_the_inbox() {
    let h = Harness::start("report-wait-direct-handoff", base_config()).await;
    let window_a = h.open(echo_child_command(), None).await;
    let mut a1 = h.connect().await;
    identify(&mut a1, &window_a).await;
    let window_b = call_open_window(&mut a1, echo_child_command()).await;

    park_wait_for_report(&mut a1, 10).await;

    let mut b = h.connect().await;
    identify(&mut b, &window_b).await;
    expect_report_sent(
        call_send_report(&mut b, ReportOutcome::Succeeded, "direct handoff", None).await,
    );

    let reports = expect_reports(read_response(&mut a1).await);
    assert_eq!(reports.len(), 1);

    let mut a2 = h.connect().await;
    identify(&mut a2, &window_a).await;
    let leftover = expect_reports(call_wait_for_report(&mut a2, 0).await);
    assert!(
        leftover.is_empty(),
        "a report handed directly to a waiter must not also sit in the inbox"
    );
}

/// Every parcel write fails until the returned handle releases it; the daemon's kept
/// parcels are wired to a database under `dir`.
async fn start_with_failing_writes(tag: &str) -> (Harness, FaultPoints) {
    let dir = unique_temp_dir(tag);
    let faults = FaultPoints::arm(FaultPoint::WriteFails);
    let mut config = with_store(base_config(), &dir);
    config.faults = faults.clone();
    let h = Harness::start_with_attachments(tag, config).await;
    (h, faults)
}

/// A report whose row cannot be written is not accepted: its sender is told so, and
/// neither the parent's `wait_for_report` nor the parent's doors show it. Once writes
/// work again the same sender's next report is accepted and is the only one shown.
#[tokio::test]
async fn a_report_that_cannot_be_written_is_refused_and_never_shown() {
    let (h, faults) = start_with_failing_writes("report-write-fails").await;
    let window_a = h.open(echo_child_command(), None).await;
    let mut a = h.connect().await;
    identify(&mut a, &window_a).await;
    let window_b = call_open_window(&mut a, echo_child_command()).await;
    let mut b = h.connect().await;
    identify(&mut b, &window_b).await;

    let result = write_attachment(&mut b, "the long result").await;
    expect_error(
        call_send_report(
            &mut b,
            ReportOutcome::Succeeded,
            "never written",
            Some(&result),
        )
        .await,
        "internal",
    );
    expect_unreadable(&mut a, &result).await;
    let shown = expect_reports(call_wait_for_report(&mut a, 0).await);
    assert!(
        shown.is_empty(),
        "a report that was not written must not be read: {shown:?}"
    );
    let parent = h.registry.get(&window_a).expect("the parent window exists");
    assert_eq!(
        parent.inbox().pending_count(),
        0,
        "a report that was not written must leave nothing at the parent's doors"
    );

    faults.release();
    let (delivered_to, _) = expect_report_sent(
        call_send_report(&mut b, ReportOutcome::Succeeded, "written", None).await,
    );
    assert_eq!(delivered_to.as_deref(), Some(window_a.as_str()));
    let shown = expect_reports(call_wait_for_report(&mut a, 0).await);
    let summaries: Vec<&str> = shown.iter().map(|report| report.summary.as_str()).collect();
    assert_eq!(summaries, ["written"]);
}

/// The summaries of the reports the store keeps for `window_id`'s inbox, in their
/// order: what the next daemon hands that window.
#[allow(clippy::disallowed_methods)] // a test reads the table with fixed text of its own
fn kept_report_summaries(db: &Path, window_id: &str) -> Vec<String> {
    let conn = store::open_readonly(db).expect("open the store");
    let mut statement = conn
        .prepare("SELECT report_json FROM report_parcels WHERE window_id = ?1 ORDER BY seq")
        .expect("prepare the report rows");
    statement
        .query_map([window_id], |row| row.get::<_, String>(0))
        .expect("read the report rows")
        .map(|json| {
            let report: ReceivedReport =
                serde_json::from_str(&json.expect("a report row")).expect("a kept report");
            report.summary
        })
        .collect()
}

/// A task window's report taken and committed by its plan's owner is forgotten in the
/// store, while the parcel writer is held back from that forgetting, and another task's
/// report reaches the owner in the meantime: once the writer goes on, the store still
/// keeps the second report for the next daemon, and not the first.
#[tokio::test]
async fn a_task_report_sent_while_the_writer_forgets_a_taken_one_is_still_kept_for_the_next_daemon()
{
    let dir = unique_temp_dir("report-seq-kept");
    let profiles_dir = dir.join("profiles");
    std::fs::create_dir_all(&profiles_dir).expect("create profiles dir");
    write_plain_profile(&profiles_dir, "report-task-profile", "Report Task Profile");
    let faults = FaultPoints::arm(FaultPoint::WriterPaused);
    let mut config = report_ledger_config(&dir, profiles_dir, &[]);
    config.faults = faults.clone();
    let db = dir.join("plan.db");
    let (h, _locks) = Harness::start_with_ledger("report-seq-kept", config).await;
    store::wire_into(&h.registry, Some(db.clone()));

    let mut owner = h.connect().await;
    let owner_window = open_and_identify(&h, &mut owner).await;
    let plan = create_ok(
        &mut owner,
        "plan",
        vec![
            task_with_profile("t1", "report-task-profile"),
            task_with_profile("t2", "report-task-profile"),
        ],
    )
    .await;
    let mut bound = Vec::new();
    for task_id in ["t1", "t2"] {
        let (_, _, window, _) =
            expect_task_window_opened(open_task_window(&mut owner, &plan.plan_id, task_id).await);
        let mut client = h.connect().await;
        identify(&mut client, &window).await;
        bound.push(client);
    }

    let (delivered_to, _) = expect_report_sent(
        call_send_report(&mut bound[0], ReportOutcome::Succeeded, "report A", None).await,
    );
    assert_eq!(delivered_to.as_deref(), Some(owner_window.as_str()));
    let taken = expect_reports(call_wait_for_report(&mut owner, 0).await);
    let summaries: Vec<&str> = taken.iter().map(|report| report.summary.as_str()).collect();
    assert_eq!(summaries, ["report A"]);
    tokio::time::timeout(yagura_test_support::HANG_GUARD, faults.reached())
        .await
        .expect("the writer must be handed the forgetting of the taken report");

    let (delivered_to, _) = expect_report_sent(
        call_send_report(&mut bound[1], ReportOutcome::Succeeded, "report B", None).await,
    );
    assert_eq!(delivered_to.as_deref(), Some(owner_window.as_str()));

    faults.release();
    // A report from another child goes through the same writer behind the forgetting,
    // so its answer comes once the forgetting is done.
    let mut parent = h.connect().await;
    let parent_window = open_and_identify(&h, &mut parent).await;
    let child_window = call_open_window(&mut parent, echo_child_command()).await;
    let mut child = h.connect().await;
    identify(&mut child, &child_window).await;
    let (delivered_to, _) = expect_report_sent(
        call_send_report(&mut child, ReportOutcome::Succeeded, "report C", None).await,
    );
    assert_eq!(delivered_to.as_deref(), Some(parent_window.as_str()));

    assert_eq!(
        kept_report_summaries(&db, &owner_window),
        ["report B"],
        "the store must keep the report the owner has not read, and not the one it took"
    );
}

// --- an AI's interrupt of the window waiting for reports ---------------------------------

/// Sends `wait_for_report` on `client`; frames on one connection are handled in order, so
/// the pong proves the wait is registered.
async fn start_report_wait(client: &mut Connection, timeout_sec: u64) {
    send(client, &ClientMessage::WaitForReport { timeout_sec }).await;
    send(client, &ClientMessage::Ping).await;
    match read_response(client).await {
        DaemonMessage::Pong => {}
        other => panic!("expected pong, got {other:?}"),
    }
}

fn summaries(answer: DaemonMessage) -> Vec<String> {
    match answer {
        DaemonMessage::Reports { reports, .. } => {
            reports.into_iter().map(|report| report.summary).collect()
        }
        other => panic!("expected a reports answer, got {other:?}"),
    }
}

/// An AI's interrupt of a window ends that window's `wait_for_report` at once, as the end
/// of its turn would. A report that arrives as the interrupt does is never lost: the wait
/// carries it, or it stays for the next call.
#[tokio::test]
async fn an_ais_interrupt_ends_the_windows_wait_for_report_and_loses_no_report() {
    let dir = unique_temp_dir("report-interrupted");
    let config = DaemonConfig {
        approval_policy: Some(common::policy_opening(&["interrupt_window"])),
        // `0x03` would end the `echo_child` requester on Windows.
        interrupt_bytes: b"REPORT-INTERRUPT-KEY\r\n".to_vec(),
        wait_timeout_max_secs: 7200,
        ..detection_config(&dir, approver_base_config())
    };
    let h = Harness::start("report-interrupted", config).await;
    let mut observer = h.connect().await;
    let requester = h.open_idle_window(&mut observer).await;
    let mut waiting = h.connect().await;
    identify(&mut waiting, &requester).await;
    let child = call_open_window(&mut waiting, echo_child_command()).await;

    start_report_wait(&mut waiting, 7200).await;
    assert_eq!(
        crate::hook_events_door::interrupt_from(&mut observer, &requester).await,
        Ok("interrupted".to_string()),
        "the key was written"
    );
    assert_eq!(
        summaries(read_response(&mut waiting).await),
        Vec::<String>::new(),
        "the interrupt ended the wait, with nothing taken"
    );

    start_report_wait(&mut waiting, 7200).await;
    let mut reporter = h.connect().await;
    identify(&mut reporter, &child).await;
    send(
        &mut reporter,
        &ClientMessage::SendReport {
            outcome: ReportOutcome::Succeeded,
            summary: "AS-THE-INTERRUPT".to_string(),
            attachment_id: None,
        },
    )
    .await;
    let interrupted = crate::hook_events_door::interrupt_from(&mut observer, &requester).await;
    assert_eq!(interrupted, Ok("interrupted".to_string()));
    let mut seen = summaries(read_response(&mut waiting).await);
    match read_response(&mut reporter).await {
        DaemonMessage::ReportSent { .. } => {}
        other => panic!("expected report_sent, got {other:?}"),
    }
    send(
        &mut waiting,
        &ClientMessage::WaitForReport { timeout_sec: 0 },
    )
    .await;
    seen.extend(summaries(read_response(&mut waiting).await));
    assert_eq!(
        seen,
        ["AS-THE-INTERRUPT"],
        "the report reaches the requester exactly once"
    );
}
