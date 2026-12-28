//! How `reply_for` classifies the plan-ledger daemon messages.
//!
//! `plan_detail` answers six different requests (create / update / get /
//! set_task_assignment / clear_task_assignment / set_plan_owner) but is one
//! wire message, so classifying it once here covers all of them; `reply_for`
//! itself cannot distinguish which request produced a given `PlanDetail`
//! frame, since the protocol carries no correlation id. `plan_changed` is a
//! push rather than a reply to a request this client ever sends.

use yagura_protocol::{
    AssignmentSource, DaemonMessage, PlanInfo, PlanSummary, PlanTaskInfo, ResolvedAssignment,
    RoleEntry, RoleListEntry, RolePromptDetail, RolePromptSummary, RolePromptUnreadableReason,
    TaskAssignment,
};

use crate::commands::{PlanListReply, RoleListReply, TaskWindowOpenedReply};
use crate::ipc_client::{PendingKind, Reply};

use super::reply_for;

fn sample_task_assignment() -> TaskAssignment {
    TaskAssignment {
        profile: "claude-code".to_owned(),
        model: None,
        effort: None,
    }
}

fn sample_resolved_assignment() -> ResolvedAssignment {
    ResolvedAssignment {
        source: AssignmentSource::Role,
        assignment: Some(sample_task_assignment()),
    }
}

fn sample_plan_task_info() -> PlanTaskInfo {
    PlanTaskInfo {
        task_id: "investigate".to_owned(),
        title: "Investigate".to_owned(),
        role: Some("review".to_owned()),
        depends_on: Vec::new(),
        writes: vec!["gui/src/App.svelte".to_owned()],
        wave: 0,
        parent: Some(sample_task_assignment()),
        user: None,
        resolved: sample_resolved_assignment(),
        window_id: Some("window-a".to_owned()),
        window_opened: true,
        report: None,
        instruction: None,
        instruction_attachment_id: None,
        instruction_notice: None,
        review_mark: None,
    }
}

fn sample_plan_info() -> PlanInfo {
    PlanInfo {
        plan_id: "p-abc123".to_owned(),
        title: "Plan window launcher".to_owned(),
        cwd: "C:\\repo".to_owned(),
        owner_window: Some("window-a".to_owned()),
        waves: vec![vec!["investigate".to_owned()]],
        tasks: vec![sample_plan_task_info()],
        roles_warning: None,
        // Same note as `sample_plan_task_info` above.
        review: None,
        version: 0,
        ticket_ref: None,
    }
}

fn sample_plan_summary() -> PlanSummary {
    PlanSummary {
        plan_id: "p-abc123".to_owned(),
        title: "Plan window launcher".to_owned(),
        owner_window: Some("window-a".to_owned()),
        task_count: 1,
        // Same note as `sample_plan_task_info` above.
        review: None,
        unseen_changes: false,
        ticket_ref: None,
    }
}

fn sample_role_entry() -> RoleEntry {
    RoleEntry {
        name: "review".to_owned(),
        profile: "codex-cli".to_owned(),
        model: None,
        effort: None,
    }
}

fn listed(prompt: RolePromptSummary) -> RoleListEntry {
    RoleListEntry {
        role: sample_role_entry(),
        prompt,
    }
}

#[test]
fn reply_for_classifies_plan_detail_as_a_plan_detail_reply() {
    let plan = sample_plan_info();
    let result = reply_for(DaemonMessage::PlanDetail { plan: plan.clone() });
    match result {
        Some((PendingKind::PlanDetail, Reply::PlanDetail(got))) => assert_eq!(got, plan),
        other => panic!("expected a PlanDetail reply, got {other:?}"),
    }
}

#[test]
fn reply_for_classifies_plan_list_as_a_plan_list_reply() {
    let mut referenced = sample_plan_summary();
    referenced.ticket_ref = Some("owner/repo#123".to_owned());
    let plans = vec![referenced, sample_plan_summary()];
    let result = reply_for(DaemonMessage::PlanList {
        plans: plans.clone(),
    });
    match result {
        Some((PendingKind::PlanList, Reply::PlanList(got))) => {
            assert_eq!(got, plans);
            let reply = serde_json::to_value(PlanListReply { plans: got }).expect("serialize");
            assert_eq!(reply["plans"][0]["ticket_ref"], "owner/repo#123");
            assert!(
                reply["plans"][1].get("ticket_ref").is_none(),
                "a plan made from no ticket carries no key: {reply}"
            );
        }
        other => panic!("expected a PlanList reply, got {other:?}"),
    }
}

#[test]
fn reply_for_classifies_plan_deleted_as_a_plan_deleted_reply() {
    let result = reply_for(DaemonMessage::PlanDeleted {
        plan_id: "p-abc123".to_owned(),
    });
    match result {
        Some((PendingKind::PlanDeleted, Reply::PlanDeleted(got))) => {
            assert_eq!(got, "p-abc123");
        }
        other => panic!("expected a PlanDeleted reply, got {other:?}"),
    }
}

#[test]
fn reply_for_classifies_role_list_as_a_role_list_reply() {
    let roles = vec![
        listed(RolePromptSummary::Absent),
        listed(RolePromptSummary::Present { bytes: 1842 }),
        listed(RolePromptSummary::Unreadable {
            reason: RolePromptUnreadableReason::NotUtf8,
        }),
        listed(RolePromptSummary::Waiting),
    ];
    let result = reply_for(DaemonMessage::RoleList {
        roles: roles.clone(),
        default_role: None,
    });
    match result {
        Some((PendingKind::RoleList, Reply::RoleList(got))) => {
            let got: RoleListReply = got;
            assert_eq!(got.roles, roles);
            // The WebView reads each row flat, with the prompt state beside
            // the role's own keys.
            let reply = serde_json::to_value(got).expect("serialize");
            assert_eq!(reply["roles"][0]["name"], "review");
            assert_eq!(reply["roles"][0]["profile"], "codex-cli");
            assert_eq!(
                reply["roles"][0]["prompt"],
                serde_json::json!({ "state": "absent" })
            );
            assert_eq!(
                reply["roles"][1]["prompt"],
                serde_json::json!({ "state": "present", "bytes": 1842 })
            );
            assert_eq!(
                reply["roles"][2]["prompt"],
                serde_json::json!({ "state": "unreadable", "reason": "not_utf8" })
            );
            assert_eq!(
                reply["roles"][3]["prompt"],
                serde_json::json!({ "state": "waiting" })
            );
        }
        other => panic!("expected a RoleList reply, got {other:?}"),
    }
}

#[test]
fn reply_for_keeps_the_default_role_of_a_role_list() {
    let roles = vec![listed(RolePromptSummary::Absent)];
    let result = reply_for(DaemonMessage::RoleList {
        roles: roles.clone(),
        default_role: Some("review".to_owned()),
    });
    match result {
        Some((PendingKind::RoleList, Reply::RoleList(got))) => {
            let got: RoleListReply = got;
            assert_eq!(got.roles, roles);
            assert_eq!(got.default_role.as_deref(), Some("review"));
        }
        other => panic!("expected a RoleList reply, got {other:?}"),
    }
}

#[test]
fn reply_for_reports_no_default_role_when_the_table_has_none() {
    let result = reply_for(DaemonMessage::RoleList {
        roles: vec![listed(RolePromptSummary::Absent)],
        default_role: None,
    });
    match result {
        Some((PendingKind::RoleList, Reply::RoleList(got))) => {
            let got: RoleListReply = got;
            assert_eq!(got.default_role, None);
        }
        other => panic!("expected a RoleList reply, got {other:?}"),
    }
}

#[test]
fn reply_for_classifies_role_detail_and_hands_each_prompt_state_to_the_webview() {
    let mut cases = vec![
        (
            RolePromptDetail::Absent,
            serde_json::json!({ "state": "absent" }),
        ),
        (
            RolePromptDetail::Present {
                text: "Done when the tests pass.
"
                .to_owned(),
            },
            serde_json::json!({ "state": "present", "text": "Done when the tests pass.
" }),
        ),
    ];
    for (reason, wire) in [
        (RolePromptUnreadableReason::Io, "io"),
        (RolePromptUnreadableReason::TooLarge, "too_large"),
        (RolePromptUnreadableReason::NotUtf8, "not_utf8"),
        (RolePromptUnreadableReason::Empty, "empty"),
        (RolePromptUnreadableReason::ForbiddenChar, "forbidden_char"),
    ] {
        cases.push((
            RolePromptDetail::Unreadable { reason },
            serde_json::json!({ "state": "unreadable", "reason": wire }),
        ));
    }
    for (prompt, wire) in cases {
        let result = reply_for(DaemonMessage::RoleDetail {
            role: sample_role_entry(),
            prompt,
            moved_aside: false,
        });
        match result {
            Some((PendingKind::RoleDetail, Reply::RoleDetail(got))) => {
                let reply = serde_json::to_value(got).expect("serialize");
                assert_eq!(reply["role"]["name"], "review");
                assert_eq!(reply["prompt"], wire);
                assert_eq!(
                    reply["moved_aside"], false,
                    "a plain answer must carry no move"
                );
            }
            other => panic!("expected a RoleDetail reply, got {other:?}"),
        }
    }

    let moved = reply_for(DaemonMessage::RoleDetail {
        role: sample_role_entry(),
        prompt: RolePromptDetail::Absent,
        moved_aside: true,
    });
    match moved {
        Some((PendingKind::RoleDetail, Reply::RoleDetail(got))) => {
            let reply = serde_json::to_value(got).expect("serialize");
            assert_eq!(
                reply["moved_aside"], true,
                "an answer that set a file aside must hand that to the GUI"
            );
        }
        other => panic!("expected a RoleDetail reply, got {other:?}"),
    }
}

#[test]
fn reply_for_classifies_task_window_opened_as_a_task_window_opened_reply() {
    let assignment = sample_resolved_assignment();
    let result = reply_for(DaemonMessage::TaskWindowOpened {
        plan_id: "p-abc123".to_owned(),
        task_id: "investigate".to_owned(),
        window_id: "window-b".to_owned(),
        name: None,
        assignment: assignment.clone(),
    });
    match result {
        Some((PendingKind::TaskWindowOpened, Reply::TaskWindowOpened(got))) => {
            let got: TaskWindowOpenedReply = got;
            assert_eq!(got.plan_id, "p-abc123");
            assert_eq!(got.task_id, "investigate");
            assert_eq!(got.window_id, "window-b");
            assert_eq!(got.assignment, assignment);
        }
        other => panic!("expected a TaskWindowOpened reply, got {other:?}"),
    }
}

#[test]
fn reply_for_classifies_plan_changed_as_answering_no_request_of_this_client() {
    // `PlanChanged` is a push sent to every approver, not an answer to a
    // request this client made, so it must complete nothing.
    let result = reply_for(DaemonMessage::PlanChanged {
        plan_id: "p-abc123".to_owned(),
    });
    assert!(result.is_none());
}
