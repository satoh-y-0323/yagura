#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Integration test: the reference a plan is made with (`create_plan` with
//! `ticket_ref`), driven through `Harness::start_with_ledger` -- a real
//! `WindowRegistry` + `IpcServer` pair whose plan ledger lives in one temporary
//! SQLite file. The reference is one string the daemon keeps as written and
//! hands back from `create_plan`, `get_plan` and `list_plans`; a reference the
//! rule refuses is refused at the door. The rule itself is measured where it is
//! defined (`yagura-protocol`'s `window_name.rs` and `plan_core.rs`); only the
//! wiring of the door is measured here. Children are `echo_child`, never a real
//! vendor CLI.

use crate::common;
use crate::common::bins::echo_child_path;

use std::collections::BTreeMap;

use common::{Harness, approver_base_config, identify, read_response, send, unique_temp_dir};
use yagura_protocol::{ClientMessage, DaemonMessage, PlanInfo, PlanSummary, PlanTaskSpec};
use yagura_test_support::ipc::Connection;

// --- fixtures ----------------------------------------------------------

/// A value no refusal may repeat.
const REF_MARKER: &str = "SECRET_REF_MARKER";

fn echo_command() -> Vec<String> {
    vec![
        echo_child_path()
            .to_str()
            .expect("echo_child path must be valid UTF-8")
            .to_string(),
    ]
}

/// A harness whose plan ledger lives in a fresh store under a temporary directory.
async fn start(tag: &str) -> Harness {
    let dir = unique_temp_dir(tag);
    let mut config = approver_base_config();
    config.store_db_path_resolved = Some(dir.join("yagura.db"));
    let (h, _locks) = Harness::start_with_ledger(tag, config).await;
    h
}

/// Opens an `echo_child` window and identifies a new connection as it.
async fn window(h: &Harness) -> Connection {
    let window_id = h.open(echo_command(), None).await;
    let mut client = h.connect().await;
    identify(&mut client, &window_id).await;
    client
}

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

async fn request(client: &mut Connection, msg: ClientMessage) -> DaemonMessage {
    send(client, &msg).await;
    read_response(client).await
}

fn create_plan_with(
    title: &str,
    tasks: Vec<PlanTaskSpec>,
    ticket_ref: Option<&str>,
) -> ClientMessage {
    ClientMessage::CreatePlan {
        title: title.to_string(),
        tasks,
        ticket_ref: ticket_ref.map(str::to_string),
    }
}

fn create_plan(title: &str, ticket_ref: Option<&str>) -> ClientMessage {
    create_plan_with(title, vec![task("a")], ticket_ref)
}

fn get_plan(plan_id: &str) -> ClientMessage {
    ClientMessage::GetPlan {
        plan_id: plan_id.to_string(),
    }
}

fn expect_plan(msg: DaemonMessage) -> PlanInfo {
    match msg {
        DaemonMessage::PlanDetail { plan } => plan,
        other => panic!("expected plan_detail, got {other:?}"),
    }
}

fn expect_plans(msg: DaemonMessage) -> Vec<PlanSummary> {
    match msg {
        DaemonMessage::PlanList { plans } => plans,
        other => panic!("expected plan_list, got {other:?}"),
    }
}

/// The code, the argument the refusal points at, and the message of an error answer.
fn refusal(msg: DaemonMessage) -> (String, Option<String>, String) {
    match msg {
        DaemonMessage::Error {
            code,
            message,
            rejected_argument,
            ..
        } => (code, rejected_argument, message),
        other => panic!("expected an error answer, got {other:?}"),
    }
}

// --- the reference comes back as it was written --------------------------

#[tokio::test]
async fn a_plans_ticket_ref_comes_back_as_the_string_it_was_made_with_and_an_update_leaves_it() {
    let h = start("ipc-plan-ref-roundtrip").await;
    let mut w = window(&h).await;

    let tied = expect_plan(request(&mut w, create_plan("tied", Some("owner/repo#123"))).await);
    assert_eq!(tied.ticket_ref.as_deref(), Some("owner/repo#123"));
    assert_eq!(
        expect_plan(request(&mut w, get_plan(&tied.plan_id)).await)
            .ticket_ref
            .as_deref(),
        Some("owner/repo#123"),
        "get_plan reads the reference back as written"
    );

    let plain = expect_plan(request(&mut w, create_plan("plain", None)).await);
    assert_eq!(plain.ticket_ref, None);
    let plain_read = expect_plan(request(&mut w, get_plan(&plain.plan_id)).await);
    assert_eq!(plain_read.ticket_ref, None);
    assert!(
        serde_json::to_value(&plain_read)
            .expect("a plan serializes")
            .get("ticket_ref")
            .is_none(),
        "a plan made with no reference leaves the key off the wire"
    );

    let again = expect_plan(request(&mut w, create_plan("again", Some("owner/repo#123"))).await);
    assert_ne!(
        again.plan_id, tied.plan_id,
        "the same reference may name many plans"
    );

    let updated = expect_plan(
        request(
            &mut w,
            ClientMessage::UpdatePlan {
                plan_id: tied.plan_id.clone(),
                title: Some("renamed".to_string()),
                tasks: vec![task("a"), task("b")],
            },
        )
        .await,
    );
    assert_eq!(updated.title, "renamed");
    assert_eq!(
        updated.ticket_ref.as_deref(),
        Some("owner/repo#123"),
        "an update leaves the reference the plan was made with"
    );

    let listed = expect_plans(request(&mut w, ClientMessage::ListPlans).await);
    let by_id: BTreeMap<String, Option<String>> = listed
        .iter()
        .map(|plan| (plan.plan_id.clone(), plan.ticket_ref.clone()))
        .collect();
    assert_eq!(
        by_id,
        BTreeMap::from([
            (tied.plan_id.clone(), Some("owner/repo#123".to_string())),
            (plain.plan_id.clone(), None),
            (again.plan_id.clone(), Some("owner/repo#123".to_string())),
        ]),
        "list_plans names the same strings"
    );
    for plan in &listed {
        let wire = serde_json::to_value(plan).expect("a plan summary serializes");
        assert_eq!(
            wire.get("ticket_ref").is_some(),
            plan.ticket_ref.is_some(),
            "a summary carries the key exactly when it has a reference: {wire}"
        );
    }
}

// --- a reference the rule refuses is refused at the door -----------------

#[tokio::test]
async fn a_ticket_ref_the_rule_refuses_is_invalid_argument_on_ticket_ref_and_makes_no_plan() {
    let h = start("ipc-plan-ref-refused").await;
    let mut w = window(&h).await;

    for refused in [
        format!("{REF_MARKER}\u{202E}"),
        REF_MARKER.repeat(8),
        "   ".to_string(),
        format!(" {REF_MARKER}"),
        String::new(),
    ] {
        let shown = refused.escape_debug().to_string();
        let (code, argument, message) =
            refusal(request(&mut w, create_plan("plan", Some(&refused))).await);
        assert_eq!(code, "invalid_argument", "reference {shown}");
        assert_eq!(
            argument.as_deref(),
            Some("ticket_ref"),
            "reference {shown} must point at the reference"
        );
        assert!(
            !message.contains(REF_MARKER),
            "the refusal of {shown} must not repeat the value: {message:?}"
        );
    }

    // A request that is wrong in several arguments points at the first of them in the
    // order of the request: title, tasks, ticket_ref.
    let bad_ref = format!("{REF_MARKER}\u{202E}");
    let (code, argument, _) = refusal(request(&mut w, create_plan("", Some(&bad_ref))).await);
    assert_eq!(code, "invalid_argument");
    assert_eq!(
        argument.as_deref(),
        Some("title"),
        "a bad title and a bad reference together point at the title"
    );
    let (code, argument, _) =
        refusal(request(&mut w, create_plan_with("plan", Vec::new(), Some(&bad_ref))).await);
    assert_eq!(code, "invalid_argument");
    assert_eq!(
        argument.as_deref(),
        Some("tasks"),
        "bad tasks and a bad reference together point at the tasks"
    );

    assert!(
        expect_plans(request(&mut w, ClientMessage::ListPlans).await).is_empty(),
        "a refused request must leave no plan behind"
    );
}
