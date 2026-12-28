#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Wire-protocol contracts for the plan ledger: the eleven new
//! `ClientMessage` variants and six new `DaemonMessage` variants that carry
//! plans, tasks and the role-to-assignment table, plus the shared payload
//! types they nest (`PlanTaskSpec`, `TaskAssignment`, `AssignmentSource`,
//! `ResolvedAssignment`, `PlanTaskInfo`, `PlanInfo`, `PlanSummary`,
//! `RoleEntry`), and the role-prompt additions: `get_role` / `save_role_prompt`
//! / `role_detail`, the prompt state a role-list row carries, and
//! `SaveRoles.carry_prompts`.
//!
//! Four properties are measured (the revision each message requires is measured
//! in `required_revision.rs`):
//!
//! - every new message round-trips through its documented wire tag
//! - `AssignmentSource` carries exactly five wire strings and rejects any
//!   other string outright, rather than falling back to a default
//! - every new struct's `Option` field serializes with its key present and
//!   the value `null` when absent, rather than omitting the key
//! - every new wire tag is present in the decoder's own tag tables

use serde_json::json;
use yagura_protocol::{
    AssignmentSource, ClientMessage, DaemonMessage, PlanInfo, PlanSummary, PlanTaskInfo,
    PlanTaskSpec, PromptCarry, ResolvedAssignment, RoleEntry, RoleListEntry, RolePromptSummary,
    TaskAssignment, client_message_wire_tags, daemon_message_wire_tags, decode_client_message,
    decode_daemon_message, encode_client_message, encode_daemon_message,
};

fn as_json(value: &impl serde::Serialize) -> serde_json::Value {
    serde_json::to_value(value).expect("a plan ledger payload type must serialize")
}

fn assert_wire_tag(value: &serde_json::Value, expected: &str) {
    assert_eq!(
        value.get("type").and_then(serde_json::Value::as_str),
        Some(expected),
        "the wire tag must be snake_case, got: {value}"
    );
}

// =============================================================================
// Sample payload builders
// =============================================================================

fn sample_plan_task_spec() -> PlanTaskSpec {
    PlanTaskSpec {
        task_id: "t1".to_string(),
        title: "write the tests".to_string(),
        role: Some("tester".to_string()),
        profile: Some("claude-code".to_string()),
        model: Some("opus".to_string()),
        effort: Some("high".to_string()),
        depends_on: vec!["t0".to_string()],
        writes: vec!["crates/yagura-protocol/tests/plan_protocol.rs".to_string()],
        instruction: None,
        instruction_attachment_id: None,
    }
}

fn sample_task_assignment() -> TaskAssignment {
    TaskAssignment {
        profile: "claude-code".to_string(),
        model: Some("opus".to_string()),
        effort: Some("high".to_string()),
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
        task_id: "t1".to_string(),
        title: "write the tests".to_string(),
        role: Some("tester".to_string()),
        depends_on: vec!["t0".to_string()],
        writes: vec!["crates/yagura-protocol/tests/plan_protocol.rs".to_string()],
        wave: 1,
        parent: Some(sample_task_assignment()),
        user: Some(sample_task_assignment()),
        resolved: sample_resolved_assignment(),
        window_id: Some("w1-abc".to_string()),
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
        plan_id: "p-sample".to_string(),
        title: "ship the plan ledger".to_string(),
        cwd: "/work/yagura".to_string(),
        owner_window: Some("w1-abc".to_string()),
        waves: vec![vec!["t1".to_string()]],
        tasks: vec![sample_plan_task_info()],
        roles_warning: Some("roles.toml is malformed".to_string()),
        // Same note as `PlanTaskInfo::review_mark` above.
        review: None,
        version: 0,
        ticket_ref: Some("owner/repo#123".to_string()),
    }
}

fn sample_plan_summary() -> PlanSummary {
    PlanSummary {
        plan_id: "p-sample".to_string(),
        title: "ship the plan ledger".to_string(),
        owner_window: Some("w1-abc".to_string()),
        task_count: 1,
        // Same note as `PlanTaskInfo::review_mark` above.
        review: None,
        unseen_changes: false,
        ticket_ref: Some("ABC-12".to_string()),
    }
}

fn sample_role_entry() -> RoleEntry {
    RoleEntry {
        name: "tester".to_string(),
        profile: "claude-code".to_string(),
        model: Some("opus".to_string()),
        effort: Some("high".to_string()),
    }
}

fn sample_role_list_entry() -> RoleListEntry {
    RoleListEntry {
        role: sample_role_entry(),
        prompt: RolePromptSummary::Absent,
    }
}

// =============================================================================
// ClientMessage: create_plan / update_plan / get_plan / list_plans /
// delete_plan
// =============================================================================

#[test]
fn client_message_create_plan_round_trips() {
    let decoded = ClientMessage::CreatePlan {
        title: "ship the plan ledger".to_string(),
        tasks: vec![sample_plan_task_spec()],
        ticket_ref: Some("owner/repo#123".to_string()),
    };
    let value = as_json(&decoded);
    assert_wire_tag(&value, "create_plan");
    assert_eq!(
        value.get("ticket_ref"),
        Some(&serde_json::json!("owner/repo#123")),
        "the reference is one string on the wire, got: {value}"
    );
    let encoded = encode_client_message(&decoded);
    assert_eq!(
        decode_client_message(&encoded).expect("create_plan must round trip"),
        decoded
    );

    let without = ClientMessage::CreatePlan {
        title: "ship the plan ledger".to_string(),
        tasks: vec![sample_plan_task_spec()],
        ticket_ref: None,
    };
    assert!(
        as_json(&without).get("ticket_ref").is_none(),
        "a plan made from no reference leaves the key off the wire"
    );
    assert_eq!(
        decode_client_message(&encode_client_message(&without))
            .expect("create_plan without a reference must round trip"),
        without
    );
}

#[test]
fn client_message_update_plan_round_trips_with_title() {
    let decoded = ClientMessage::UpdatePlan {
        plan_id: "p-sample".to_string(),
        title: Some("renamed plan".to_string()),
        tasks: vec![sample_plan_task_spec()],
    };
    // Naming every field with no `..` fails to compile the day an update can carry a
    // reference: a plan's reference is written when the plan is made and never again.
    let ClientMessage::UpdatePlan {
        plan_id: _,
        title: _,
        tasks: _,
    } = &decoded
    else {
        unreachable!("the value was built as an update_plan");
    };
    let value = as_json(&decoded);
    assert_wire_tag(&value, "update_plan");
    let encoded = encode_client_message(&decoded);
    assert_eq!(
        decode_client_message(&encoded).expect("update_plan must round trip"),
        decoded
    );
}

#[test]
fn client_message_update_plan_title_may_be_omitted() {
    let body = br#"{"type":"update_plan","plan_id":"p-sample","tasks":[]}"#;
    let decoded = decode_client_message(body).expect("update_plan without title must decode");
    assert_eq!(
        decoded,
        ClientMessage::UpdatePlan {
            plan_id: "p-sample".to_string(),
            title: None,
            tasks: vec![],
        },
        "an omitted title must decode to None rather than failing the frame"
    );
}

#[test]
fn client_message_get_plan_round_trips() {
    let body = br#"{"type":"get_plan","plan_id":"p-sample"}"#;
    let decoded = decode_client_message(body).expect("get_plan must decode");
    assert_eq!(
        decoded,
        ClientMessage::GetPlan {
            plan_id: "p-sample".to_string(),
        }
    );
    let encoded = encode_client_message(&decoded);
    let value = as_json(&decoded);
    assert_wire_tag(&value, "get_plan");
    assert_eq!(
        decode_client_message(&encoded).expect("round trip must succeed"),
        decoded
    );
}

#[test]
fn client_message_list_plans_round_trips() {
    let body = br#"{"type":"list_plans"}"#;
    let decoded = decode_client_message(body).expect("list_plans must decode");
    assert_eq!(decoded, ClientMessage::ListPlans);
    let encoded = encode_client_message(&decoded);
    let value = as_json(&decoded);
    assert_wire_tag(&value, "list_plans");
    assert_eq!(
        decode_client_message(&encoded).expect("round trip must succeed"),
        decoded
    );
}

#[test]
fn client_message_delete_plan_round_trips() {
    let body = br#"{"type":"delete_plan","plan_id":"p-sample"}"#;
    let decoded = decode_client_message(body).expect("delete_plan must decode");
    assert_eq!(
        decoded,
        ClientMessage::DeletePlan {
            plan_id: "p-sample".to_string(),
        }
    );
    let encoded = encode_client_message(&decoded);
    let value = as_json(&decoded);
    assert_wire_tag(&value, "delete_plan");
    assert_eq!(
        decode_client_message(&encoded).expect("round trip must succeed"),
        decoded
    );
}

// =============================================================================
// ClientMessage: list_roles / save_roles / set_task_assignment /
// clear_task_assignment / set_plan_owner
// =============================================================================

#[test]
fn client_message_list_roles_round_trips() {
    let body = br#"{"type":"list_roles"}"#;
    let decoded = decode_client_message(body).expect("list_roles must decode");
    assert_eq!(decoded, ClientMessage::ListRoles);
    let encoded = encode_client_message(&decoded);
    let value = as_json(&decoded);
    assert_wire_tag(&value, "list_roles");
    assert_eq!(
        decode_client_message(&encoded).expect("round trip must succeed"),
        decoded
    );
}

#[test]
fn client_message_save_roles_round_trips() {
    let decoded = ClientMessage::SaveRoles {
        roles: vec![sample_role_entry()],
        // Same note as `PlanTaskInfo::review_mark` above.
        default_role: None,
        carry_prompts: Vec::new(),
    };
    let value = as_json(&decoded);
    assert_wire_tag(&value, "save_roles");
    let encoded = encode_client_message(&decoded);
    assert_eq!(
        decode_client_message(&encoded).expect("save_roles must round trip"),
        decoded
    );
}

#[test]
fn save_roles_carries_each_renamed_prompt_as_a_from_and_to_pair() {
    let decoded = ClientMessage::SaveRoles {
        roles: vec![sample_role_entry()],
        default_role: None,
        carry_prompts: vec![
            PromptCarry {
                from: "tester".to_string(),
                to: "checker".to_string(),
            },
            PromptCarry {
                from: "impl".to_string(),
                to: "builder".to_string(),
            },
        ],
    };
    let value = as_json(&decoded);
    assert_eq!(
        value.get("carry_prompts"),
        Some(&json!([
            { "from": "tester", "to": "checker" },
            { "from": "impl", "to": "builder" },
        ])),
        "each carry must be a from/to pair, got: {value}"
    );
    assert_eq!(
        decode_client_message(&encode_client_message(&decoded))
            .expect("save_roles with carry_prompts must round trip"),
        decoded
    );
}

#[test]
fn save_roles_without_carries_sends_no_key_and_a_frame_without_the_key_reads_as_none() {
    let none = ClientMessage::SaveRoles {
        roles: vec![],
        default_role: None,
        carry_prompts: Vec::new(),
    };
    let value = as_json(&none);
    let object = value
        .as_object()
        .expect("save_roles must serialize as an object");
    assert!(
        !object.contains_key("carry_prompts"),
        "an empty carry list must omit the key so an older daemon still reads the frame: {value}"
    );

    let decoded = decode_client_message(br#"{"type":"save_roles","roles":[]}"#)
        .expect("a save_roles frame without carry_prompts must still decode");
    assert_eq!(
        decoded, none,
        "an omitted carry_prompts must decode to an empty list"
    );
}

#[test]
fn client_message_get_role_round_trips_and_the_name_may_be_omitted() {
    let named = ClientMessage::GetRole {
        name: Some("tester".to_string()),
    };
    let value = as_json(&named);
    assert_eq!(value, json!({ "type": "get_role", "name": "tester" }));
    assert_eq!(
        decode_client_message(&encode_client_message(&named)).expect("get_role must round trip"),
        named
    );

    let unnamed = ClientMessage::GetRole { name: None };
    assert_eq!(
        decode_client_message(&encode_client_message(&unnamed))
            .expect("get_role without a name must round trip"),
        unnamed
    );
    assert_eq!(
        decode_client_message(br#"{"type":"get_role"}"#)
            .expect("get_role without a name key must decode"),
        unnamed,
        "an omitted name must decode to None: the calling window's own role"
    );
}

#[test]
fn client_message_save_role_prompt_round_trips_with_and_without_text() {
    let write = ClientMessage::SaveRolePrompt {
        name: "tester".to_string(),
        text: Some("Run the gates.\nReport the numbers.".to_string()),
        seen_text: Some("Run the gates.".to_string()),
    };
    assert_eq!(
        as_json(&write),
        json!({
            "type": "save_role_prompt",
            "name": "tester",
            "text": "Run the gates.\nReport the numbers.",
            "seen_text": "Run the gates.",
        })
    );
    assert_eq!(
        decode_client_message(&encode_client_message(&write))
            .expect("save_role_prompt with text must round trip"),
        write
    );

    let remove = ClientMessage::SaveRolePrompt {
        name: "tester".to_string(),
        text: None,
        seen_text: None,
    };
    assert_eq!(
        as_json(&remove),
        json!({ "type": "save_role_prompt", "name": "tester", "text": null }),
        "a None seen_text is left out of the frame"
    );
    assert_eq!(
        decode_client_message(&encode_client_message(&remove))
            .expect("save_role_prompt without text must round trip"),
        remove,
        "a None text is the request to delete the prompt file"
    );
    assert_eq!(
        decode_client_message(br#"{"type":"save_role_prompt","name":"tester","text":null}"#)
            .expect("an explicit null text must decode"),
        remove,
        "an omitted seen_text must decode to None: nothing was read"
    );
    assert_eq!(
        decode_client_message(
            br#"{"type":"save_role_prompt","name":"tester","text":null,"seen_text":null}"#
        )
        .expect("an explicit null seen_text must decode"),
        remove
    );
}

#[test]
fn client_message_set_task_assignment_round_trips() {
    let decoded = ClientMessage::SetTaskAssignment {
        plan_id: "p-sample".to_string(),
        task_id: "t1".to_string(),
        assignment: sample_task_assignment(),
    };
    let value = as_json(&decoded);
    assert_wire_tag(&value, "set_task_assignment");
    let encoded = encode_client_message(&decoded);
    assert_eq!(
        decode_client_message(&encoded).expect("set_task_assignment must round trip"),
        decoded
    );
}

#[test]
fn client_message_clear_task_assignment_round_trips() {
    let body = br#"{"type":"clear_task_assignment","plan_id":"p-sample","task_id":"t1"}"#;
    let decoded = decode_client_message(body).expect("clear_task_assignment must decode");
    assert_eq!(
        decoded,
        ClientMessage::ClearTaskAssignment {
            plan_id: "p-sample".to_string(),
            task_id: "t1".to_string(),
        }
    );
    let encoded = encode_client_message(&decoded);
    let value = as_json(&decoded);
    assert_wire_tag(&value, "clear_task_assignment");
    assert_eq!(
        decode_client_message(&encoded).expect("round trip must succeed"),
        decoded
    );
}

#[test]
fn client_message_set_plan_owner_round_trips() {
    let body = br#"{"type":"set_plan_owner","plan_id":"p-sample","window_id":"w1-abc"}"#;
    let decoded = decode_client_message(body).expect("set_plan_owner must decode");
    assert_eq!(
        decoded,
        ClientMessage::SetPlanOwner {
            plan_id: "p-sample".to_string(),
            window_id: "w1-abc".to_string(),
        }
    );
    let encoded = encode_client_message(&decoded);
    let value = as_json(&decoded);
    assert_wire_tag(&value, "set_plan_owner");
    assert_eq!(
        decode_client_message(&encoded).expect("round trip must succeed"),
        decoded
    );
}

// =============================================================================
// ClientMessage: open_task_window
// =============================================================================

#[test]
fn client_message_open_task_window_round_trips_with_name() {
    let decoded = ClientMessage::OpenTaskWindow {
        plan_id: "p-sample".to_string(),
        task_id: "t1".to_string(),
        name: Some("tester window".to_string()),
    };
    let value = as_json(&decoded);
    assert_wire_tag(&value, "open_task_window");
    let encoded = encode_client_message(&decoded);
    assert_eq!(
        decode_client_message(&encoded).expect("open_task_window must round trip"),
        decoded
    );
}

#[test]
fn client_message_open_task_window_name_may_be_omitted() {
    let body = br#"{"type":"open_task_window","plan_id":"p-sample","task_id":"t1"}"#;
    let decoded = decode_client_message(body).expect("open_task_window without name must decode");
    assert_eq!(
        decoded,
        ClientMessage::OpenTaskWindow {
            plan_id: "p-sample".to_string(),
            task_id: "t1".to_string(),
            name: None,
        },
        "an omitted name must decode to None rather than failing the frame"
    );
}

// =============================================================================
// DaemonMessage: plan_detail / plan_list / plan_deleted / role_list /
// task_window_opened / plan_changed
// =============================================================================

#[test]
fn daemon_message_plan_detail_round_trips() {
    let decoded = DaemonMessage::PlanDetail {
        plan: sample_plan_info(),
    };
    let value = as_json(&decoded);
    assert_wire_tag(&value, "plan_detail");
    assert_eq!(
        value
            .pointer("/plan/tasks/0/task_id")
            .and_then(serde_json::Value::as_str),
        Some("t1"),
        "plan must nest PlanInfo verbatim, got: {value}"
    );
    let encoded = encode_daemon_message(&decoded);
    assert_eq!(
        decode_daemon_message(&encoded).expect("plan_detail must round trip"),
        decoded
    );
}

#[test]
fn daemon_message_plan_list_round_trips() {
    let decoded = DaemonMessage::PlanList {
        plans: vec![sample_plan_summary()],
    };
    let value = as_json(&decoded);
    assert_wire_tag(&value, "plan_list");
    let encoded = encode_daemon_message(&decoded);
    assert_eq!(
        decode_daemon_message(&encoded).expect("plan_list must round trip"),
        decoded
    );
}

#[test]
fn daemon_message_plan_deleted_round_trips() {
    let decoded = DaemonMessage::PlanDeleted {
        plan_id: "p-sample".to_string(),
    };
    let value = as_json(&decoded);
    assert_wire_tag(&value, "plan_deleted");
    let encoded = encode_daemon_message(&decoded);
    assert_eq!(
        decode_daemon_message(&encoded).expect("plan_deleted must round trip"),
        decoded
    );
}

#[test]
fn daemon_message_role_list_round_trips() {
    let decoded = DaemonMessage::RoleList {
        roles: vec![sample_role_list_entry()],
        // Same note as `PlanTaskInfo::review_mark` above.
        default_role: None,
    };
    let value = as_json(&decoded);
    assert_wire_tag(&value, "role_list");
    let encoded = encode_daemon_message(&decoded);
    assert_eq!(
        decode_daemon_message(&encoded).expect("role_list must round trip"),
        decoded
    );
}

/// A `role_detail` frame, written as the wire has it for one prompt state.
fn role_detail_frame(prompt: serde_json::Value) -> serde_json::Value {
    json!({
        "type": "role_detail",
        "role": {
            "name": "tester",
            "profile": "claude-code",
            "model": "opus",
            "effort": null,
        },
        "prompt": prompt,
    })
}

#[test]
fn role_detail_carries_each_prompt_state_in_its_wire_shape() {
    for prompt in [
        json!({ "state": "absent" }),
        json!({ "state": "present", "text": "Run the gates.\nReport the numbers." }),
        json!({ "state": "unreadable", "reason": "too_large" }),
    ] {
        let frame = role_detail_frame(prompt);
        let decoded = decode_daemon_message(frame.to_string().as_bytes())
            .unwrap_or_else(|err| panic!("{frame} must decode: {err}"));
        assert!(
            matches!(decoded, DaemonMessage::RoleDetail { .. }),
            "{frame} must decode to role_detail, got {decoded:?}"
        );
        assert_eq!(
            as_json(&decoded),
            frame,
            "role_detail must write back exactly the shape it was read from"
        );
        assert_eq!(
            decode_daemon_message(&encode_daemon_message(&decoded)).expect("must round trip"),
            decoded
        );
    }
}

#[test]
fn role_detail_moved_aside_is_left_out_when_false_and_read_back_when_true() {
    let plain = role_detail_frame(json!({ "state": "absent" }));
    let decoded = decode_daemon_message(plain.to_string().as_bytes())
        .expect("a role_detail without moved_aside must decode");
    assert!(
        matches!(
            decoded,
            DaemonMessage::RoleDetail {
                moved_aside: false,
                ..
            }
        ),
        "an omitted moved_aside must decode to false, got {decoded:?}"
    );
    assert_eq!(
        as_json(&decoded),
        plain,
        "a false moved_aside must not be written"
    );

    let mut moved = role_detail_frame(json!({ "state": "absent" }));
    moved["moved_aside"] = json!(true);
    let decoded = decode_daemon_message(moved.to_string().as_bytes())
        .expect("a role_detail with moved_aside must decode");
    assert!(
        matches!(
            decoded,
            DaemonMessage::RoleDetail {
                moved_aside: true,
                ..
            }
        ),
        "moved_aside: true must decode to true, got {decoded:?}"
    );
    assert_eq!(as_json(&decoded), moved);
    assert_eq!(
        decode_daemon_message(&encode_daemon_message(&decoded)).expect("must round trip"),
        decoded
    );
}

#[test]
fn an_unreadable_prompt_names_one_of_exactly_five_reasons() {
    for reason in ["io", "too_large", "not_utf8", "empty", "forbidden_char"] {
        let frame = role_detail_frame(json!({ "state": "unreadable", "reason": reason }));
        let decoded = decode_daemon_message(frame.to_string().as_bytes())
            .unwrap_or_else(|err| panic!("reason {reason} must decode: {err}"));
        assert_eq!(
            as_json(&decoded),
            frame,
            "reason {reason} must keep its spelling"
        );
    }
    for bad in [
        json!({ "state": "unreadable", "reason": "not_a_reason" }),
        json!({ "state": "unreadable" }),
        json!({ "state": "somewhere_else" }),
        json!({ "state": "present" }),
    ] {
        let frame = role_detail_frame(bad);
        assert!(
            decode_daemon_message(frame.to_string().as_bytes()).is_err(),
            "{frame} must be refused rather than read as some other state"
        );
    }
}

#[test]
fn a_role_list_row_is_the_four_role_keys_and_the_prompt_state_side_by_side() {
    let frame = json!({
        "type": "role_list",
        "roles": [
            {
                "name": "tester",
                "profile": "claude-code",
                "model": null,
                "effort": null,
                "prompt": { "state": "absent" },
            },
            {
                "name": "impl",
                "profile": "codex-cli",
                "model": "fast",
                "effort": "high",
                "prompt": { "state": "present", "bytes": 1843 },
            },
            {
                "name": "review",
                "profile": "claude-code",
                "model": null,
                "effort": null,
                "prompt": { "state": "unreadable", "reason": "not_utf8" },
            },
            {
                "name": "moved",
                "profile": "claude-code",
                "model": null,
                "effort": null,
                "prompt": { "state": "waiting" },
            },
        ],
    });
    let decoded = decode_daemon_message(frame.to_string().as_bytes())
        .expect("a flat role_list row must decode");
    assert_eq!(
        as_json(&decoded),
        frame,
        "the row must write back flat, model and effort present as null, prompt beside them"
    );
    assert_eq!(
        decode_daemon_message(&encode_daemon_message(&decoded)).expect("must round trip"),
        decoded
    );
}

#[test]
fn daemon_message_task_window_opened_round_trips() {
    let decoded = DaemonMessage::TaskWindowOpened {
        plan_id: "p-sample".to_string(),
        task_id: "t1".to_string(),
        window_id: "w1-abc".to_string(),
        assignment: sample_resolved_assignment(),
        name: None,
    };
    let value = as_json(&decoded);
    assert_wire_tag(&value, "task_window_opened");
    assert_eq!(
        value
            .pointer("/assignment/source")
            .and_then(serde_json::Value::as_str),
        Some("role"),
        "assignment must nest ResolvedAssignment verbatim, got: {value}"
    );
    let encoded = encode_daemon_message(&decoded);
    assert_eq!(
        decode_daemon_message(&encoded).expect("task_window_opened must round trip"),
        decoded
    );
}

#[test]
fn daemon_message_plan_changed_round_trips() {
    let decoded = DaemonMessage::PlanChanged {
        plan_id: "p-sample".to_string(),
    };
    let value = as_json(&decoded);
    assert_wire_tag(&value, "plan_changed");
    let encoded = encode_daemon_message(&decoded);
    assert_eq!(
        decode_daemon_message(&encoded).expect("plan_changed must round trip"),
        decoded
    );
}

// =============================================================================
// AssignmentSource: exactly five wire values, no catch-all
// =============================================================================

#[test]
fn assignment_source_round_trips_all_five_wire_values() {
    let pairs = [
        (AssignmentSource::User, "user"),
        (AssignmentSource::Parent, "parent"),
        (AssignmentSource::Role, "role"),
        (AssignmentSource::Default, "default"),
        (AssignmentSource::Unassigned, "unassigned"),
    ];
    for (value, wire) in pairs {
        let encoded = serde_json::to_value(value).expect("AssignmentSource must serialize");
        assert_eq!(encoded, serde_json::json!(wire));
        let decoded: AssignmentSource =
            serde_json::from_value(encoded).expect("AssignmentSource must deserialize");
        assert_eq!(decoded, value);
    }
}

#[test]
fn assignment_source_rejects_an_unknown_wire_string() {
    let result = serde_json::from_str::<AssignmentSource>("\"bogus\"");
    assert!(
        result.is_err(),
        "an unrecognized AssignmentSource string must fail to decode rather than fall back to \
         a default, got {result:?}"
    );
}

// =============================================================================
// New struct Option fields: null on the wire, never an omitted key
// =============================================================================

#[test]
fn plan_task_spec_absent_optionals_serialize_as_null_not_omitted() {
    let value = as_json(&PlanTaskSpec {
        task_id: "t1".to_string(),
        title: "write the tests".to_string(),
        role: None,
        profile: None,
        model: None,
        effort: None,
        depends_on: vec![],
        writes: vec![],
        instruction: None,
        instruction_attachment_id: None,
    });
    let object = value
        .as_object()
        .expect("PlanTaskSpec must serialize as an object");
    for key in ["role", "profile", "model", "effort"] {
        assert_eq!(
            object.get(key),
            Some(&serde_json::Value::Null),
            "{key} must be present as null when absent, not omitted, got: {value}"
        );
    }
    assert!(
        !object.contains_key("instruction_attachment_id"),
        "an absent instruction_attachment_id must be omitted, got: {value}"
    );
}

#[test]
fn task_assignment_absent_optionals_serialize_as_null_not_omitted() {
    let value = as_json(&TaskAssignment {
        profile: "claude-code".to_string(),
        model: None,
        effort: None,
    });
    let object = value
        .as_object()
        .expect("TaskAssignment must serialize as an object");
    for key in ["model", "effort"] {
        assert_eq!(
            object.get(key),
            Some(&serde_json::Value::Null),
            "{key} must be present as null when absent, not omitted, got: {value}"
        );
    }
}

#[test]
fn resolved_assignment_absent_assignment_serializes_as_null_not_omitted() {
    let value = as_json(&ResolvedAssignment {
        source: AssignmentSource::Unassigned,
        assignment: None,
    });
    let object = value
        .as_object()
        .expect("ResolvedAssignment must serialize as an object");
    assert_eq!(
        object.get("assignment"),
        Some(&serde_json::Value::Null),
        "assignment must be present as null when absent, not omitted, got: {value}"
    );
}

#[test]
fn plan_task_info_absent_optionals_serialize_as_null_not_omitted() {
    let value = as_json(&PlanTaskInfo {
        task_id: "t1".to_string(),
        title: "write the tests".to_string(),
        role: None,
        depends_on: vec![],
        writes: vec![],
        wave: 0,
        parent: None,
        user: None,
        resolved: ResolvedAssignment {
            source: AssignmentSource::Unassigned,
            assignment: None,
        },
        window_id: None,
        window_opened: false,
        report: None,
        instruction: None,
        instruction_attachment_id: None,
        instruction_notice: None,
        // Same note as `sample_plan_task_info` above.
        review_mark: None,
    });
    let object = value
        .as_object()
        .expect("PlanTaskInfo must serialize as an object");
    for key in ["role", "parent", "user", "window_id"] {
        assert_eq!(
            object.get(key),
            Some(&serde_json::Value::Null),
            "{key} must be present as null when absent, not omitted, got: {value}"
        );
    }
    assert!(
        !object.contains_key("instruction_attachment_id"),
        "an absent instruction_attachment_id must be omitted, got: {value}"
    );
}

#[test]
fn plan_info_absent_optionals_serialize_as_null_not_omitted() {
    let value = as_json(&PlanInfo {
        plan_id: "p-sample".to_string(),
        title: "ship the plan ledger".to_string(),
        cwd: "/work/yagura".to_string(),
        owner_window: None,
        waves: vec![],
        tasks: vec![],
        roles_warning: None,
        // Same note as `sample_plan_info` above.
        review: None,
        version: 0,
        ticket_ref: None,
    });
    let object = value
        .as_object()
        .expect("PlanInfo must serialize as an object");
    for key in ["owner_window", "roles_warning"] {
        assert_eq!(
            object.get(key),
            Some(&serde_json::Value::Null),
            "{key} must be present as null when absent, not omitted, got: {value}"
        );
    }
    assert!(
        !object.contains_key("ticket_ref"),
        "a plan made from no reference leaves the key off the wire, got: {value}"
    );
}

#[test]
fn plan_summary_absent_owner_window_serializes_as_null_not_omitted() {
    let value = as_json(&PlanSummary {
        plan_id: "p-sample".to_string(),
        title: "ship the plan ledger".to_string(),
        owner_window: None,
        task_count: 0,
        // Same note as `sample_plan_summary` above.
        review: None,
        unseen_changes: false,
        ticket_ref: None,
    });
    let object = value
        .as_object()
        .expect("PlanSummary must serialize as an object");
    assert_eq!(
        object.get("owner_window"),
        Some(&serde_json::Value::Null),
        "owner_window must be present as null when absent, not omitted, got: {value}"
    );
}

#[test]
fn role_entry_absent_optionals_serialize_as_null_not_omitted() {
    let value = as_json(&RoleEntry {
        name: "tester".to_string(),
        profile: "claude-code".to_string(),
        model: None,
        effort: None,
    });
    let object = value
        .as_object()
        .expect("RoleEntry must serialize as an object");
    for key in ["model", "effort"] {
        assert_eq!(
            object.get(key),
            Some(&serde_json::Value::Null),
            "{key} must be present as null when absent, not omitted, got: {value}"
        );
    }
}

// =============================================================================
// Wire tag tables: every new tag is present in the decoder's own tables
// =============================================================================

#[test]
fn new_client_message_tags_are_present_in_the_client_wire_tag_table() {
    let tags = client_message_wire_tags();
    for expected in [
        "create_plan",
        "update_plan",
        "get_plan",
        "list_plans",
        "delete_plan",
        "list_roles",
        "save_roles",
        "get_role",
        "save_role_prompt",
        "set_task_assignment",
        "clear_task_assignment",
        "set_plan_owner",
        "open_task_window",
    ] {
        assert!(
            tags.contains(&expected),
            "{expected} must be in the client message tag table, got: {tags:?}"
        );
    }
}

#[test]
fn new_daemon_message_tags_are_present_in_the_daemon_wire_tag_table() {
    let tags = daemon_message_wire_tags();
    for expected in [
        "plan_detail",
        "plan_list",
        "plan_deleted",
        "role_list",
        "role_detail",
        "task_window_opened",
        "plan_changed",
    ] {
        assert!(
            tags.contains(&expected),
            "{expected} must be in the daemon message tag table, got: {tags:?}"
        );
    }
}
