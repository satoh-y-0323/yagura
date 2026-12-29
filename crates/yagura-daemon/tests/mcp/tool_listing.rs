#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! What a real MCP client receives from `tools/list`, not the literal source
//! strings in `server.rs`: some clients silently truncate a long `description`,
//! so anything a caller needs must survive that truncation. The daemon's MCP
//! server answers over an in-memory pipe, as it does for a relay session.

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use yagura_daemon::mcp::server::YaguraMcpServer;

use super::NoDaemon;

/// Claude Code silently truncates a tool's `description` past this many
/// characters (observed: `Tool "send_handoff" description truncated from
/// 2461 to 2048 chars`), so anything the caller needs must fit inside it.
const MAX_TOOL_DESCRIPTION_CHARS: usize = 2048;

const KNOWN_TOOL_NAMES: &[&str] = &[
    "list_windows",
    "get_window_status",
    "send_message",
    "withdraw_message",
    "open_window",
    "interrupt_window",
    "close_window",
    "wait_for_status",
    "read_output",
    "list_detections",
    "list_profiles",
    "send_handoff",
    "send_chat",
    "broadcast_chat",
    "read_chat",
    "create_plan",
    "update_plan",
    "get_plan",
    "list_plans",
    "delete_plan",
    "list_roles",
    "get_role",
    "open_task_window",
    "send_report",
    "wait_for_report",
    "write_attachment",
    "read_attachment",
    "delete_attachment",
];

/// Serves the daemon's MCP server on an in-memory pipe and speaks the
/// JSON-RPC handshake up to `tools/list`, returning the response the client
/// actually receives. The server needs no daemon to list its tools.
fn fetch_tools_list() -> Value {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime for the in-memory server")
        .block_on(async {
            let (client, server_end) = tokio::io::duplex(1 << 20);
            tokio::spawn(async move {
                if let Ok(running) =
                    rmcp::serve_server(YaguraMcpServer::new(NoDaemon), server_end).await
                {
                    let _ = running.waiting().await;
                }
            });
            let (read, mut write) = tokio::io::split(client);
            let mut lines = BufReader::new(read).lines();

            send_line(
                &mut write,
                &json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "initialize",
                    "params": {
                        "protocolVersion": "2025-06-18",
                        "capabilities": {},
                        "clientInfo": { "name": "test", "version": "0" }
                    }
                }),
            )
            .await;
            recv_response(&mut lines, 1).await;

            send_line(
                &mut write,
                &json!({
                    "jsonrpc": "2.0",
                    "method": "notifications/initialized"
                }),
            )
            .await;

            send_line(
                &mut write,
                &json!({
                    "jsonrpc": "2.0",
                    "id": 2,
                    "method": "tools/list",
                    "params": {}
                }),
            )
            .await;
            recv_response(&mut lines, 2).await
        })
}

pub(super) async fn send_line(
    write: &mut tokio::io::WriteHalf<tokio::io::DuplexStream>,
    value: &Value,
) {
    let mut line = serde_json::to_string(value).expect("serialize a JSON-RPC request");
    line.push('\n');
    write
        .write_all(line.as_bytes())
        .await
        .expect("write to the server's pipe");
}

/// Reads lines until one parses as a JSON-RPC response whose `id` matches, or
/// `yagura_test_support::HANG_GUARD` elapses -- never blocks forever.
pub(super) async fn recv_response(
    lines: &mut tokio::io::Lines<BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>>,
    want_id: i64,
) -> Value {
    let deadline = tokio::time::Instant::now() + yagura_test_support::HANG_GUARD;
    loop {
        let line = tokio::time::timeout_at(deadline, lines.next_line())
            .await
            .unwrap_or_else(|_| panic!("timed out waiting for a response with id {want_id}"))
            .expect("read from the server's pipe")
            .unwrap_or_else(|| panic!("the server closed before answering id {want_id}"));
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if value.get("id").and_then(Value::as_i64) == Some(want_id) {
            return value;
        }
    }
}

fn tools_array(response: &Value) -> &Vec<Value> {
    response
        .get("result")
        .and_then(|result| result.get("tools"))
        .and_then(Value::as_array)
        .expect("tools/list response has a result.tools array")
}

fn find_tool<'a>(tools: &'a [Value], name: &str) -> &'a Value {
    tools
        .iter()
        .find(|tool| tool.get("name").and_then(Value::as_str) == Some(name))
        .unwrap_or_else(|| panic!("tools/list did not return a tool named {name}"))
}

#[test]
fn tools_list_names_every_public_tool() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);

    let mut actual: Vec<&str> = tools
        .iter()
        .map(|tool| {
            tool.get("name")
                .and_then(Value::as_str)
                .expect("every tool has a name")
        })
        .collect();
    actual.sort_unstable();

    let mut expected: Vec<&str> = KNOWN_TOOL_NAMES.to_vec();
    expected.sort_unstable();

    assert_eq!(
        actual, expected,
        "tools/list returned a different tool name set than expected"
    );
}

#[test]
fn every_tool_description_fits_the_clients_2048_char_limit() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);

    let oversized: Vec<(String, usize)> = tools
        .iter()
        .filter_map(|tool| {
            let name = tool
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_else(|| panic!("every tool has a name: {tool}"));
            let description = tool
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_else(|| panic!("{name} has a description"));
            let len = description.chars().count();
            (len > MAX_TOOL_DESCRIPTION_CHARS).then_some((name.to_string(), len))
        })
        .collect();

    assert!(
        oversized.is_empty(),
        "tool descriptions exceed the {MAX_TOOL_DESCRIPTION_CHARS}-char client limit: {oversized:?}"
    );
}

#[test]
fn send_handoff_explains_every_argument_in_its_schema() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);
    let send_handoff = find_tool(tools, "send_handoff");

    let properties = send_handoff
        .get("inputSchema")
        .and_then(|schema| schema.get("properties"))
        .and_then(Value::as_object)
        .expect("send_handoff has inputSchema.properties");

    for key in [
        "window_id",
        "profile",
        "cwd",
        "name",
        "reference",
        "note",
        "attachment_id",
    ] {
        let description = properties
            .get(key)
            .unwrap_or_else(|| panic!("send_handoff schema is missing property {key}"))
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("send_handoff property {key} has no description"));
        assert!(
            !description.is_empty(),
            "send_handoff property {key} has an empty description"
        );
    }
}

/// Guidance a caller cannot act on the tool without, measured against what a
/// truncating client actually delivers rather than against the full string:
/// how to answer a handoff (`reply.window_id`), the reference/note/envelope
/// byte limits, and every delivery outcome the reply can carry, so a caller can
/// tell an envelope the receiving CLI took from one it never will.
///
/// A description that grows loses its tail first, so every sentence added for
/// the delivery outcome has to be paid for by compressing another one, and this
/// test is what says whether that payment was made.
const REQUIRED_DELIVERED_GUIDANCE: &[&str] = &[
    "reply.window_id",
    "512 and 1024 bytes",
    "delivered",
    "queued",
    "undelivered_no_delivery",
    "attachment_id",
    "read_attachment",
];

/// Delivery outcomes of a handoff that no longer exist: the daemon no longer types an
/// envelope into a window and watches its composer.
const RETIRED_HANDOFF_OUTCOMES: &[&str] = &["unconfirmed", "not_observed", "not_written"];

#[test]
fn send_handoff_keeps_the_reply_instruction_inside_the_delivered_description() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);
    let send_handoff = find_tool(tools, "send_handoff");

    let description = send_handoff
        .get("description")
        .and_then(Value::as_str)
        .expect("send_handoff has a description");
    let delivered: String = description
        .chars()
        .take(MAX_TOOL_DESCRIPTION_CHARS)
        .collect();

    let missing: Vec<&str> = REQUIRED_DELIVERED_GUIDANCE
        .iter()
        .copied()
        .filter(|needle| !delivered.contains(needle))
        .collect();

    assert!(
        missing.is_empty(),
        "guidance the caller needs falls outside the first {MAX_TOOL_DESCRIPTION_CHARS} chars \
         a truncating client actually delivers: {missing:?}"
    );
    for retired in RETIRED_HANDOFF_OUTCOMES {
        assert!(
            !description.contains(retired),
            "send_handoff description still names the retired outcome {retired:?}: \
             {description:?}"
        );
    }
}

/// Both tools hand a request to a CLI at launch, which a Windows `.cmd` / `.bat` program
/// cannot carry: a caller has to learn from the delivered description that such a profile
/// is refused, and as which code.
#[test]
fn the_tools_that_hand_a_request_at_launch_say_a_windows_shim_profile_is_refused() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);
    for tool_name in ["send_handoff", "open_task_window"] {
        let delivered: String = find_tool(tools, tool_name)
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("{tool_name} has a description"))
            .chars()
            .take(MAX_TOOL_DESCRIPTION_CHARS)
            .collect();
        assert!(
            delivered.contains(".cmd / .bat") && delivered.contains("unsupported"),
            "{tool_name} must say a profile whose program is a Windows .cmd / .bat file is \
             refused as unsupported, within what a truncating client delivers: {delivered:?}"
        );
    }
}

/// `open_window` and `send_handoff` both accept `model` and `effort` only
/// alongside a launch profile; the alias vocabulary they draw from lives on
/// the profile, not on the tool itself, so each property's own description
/// has to send the caller to `list_profiles` to learn it.
#[test]
fn open_window_and_send_handoff_schemas_document_model_and_effort_via_list_profiles() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);

    for tool_name in ["open_window", "send_handoff"] {
        let tool = find_tool(tools, tool_name);
        let properties = tool
            .get("inputSchema")
            .and_then(|schema| schema.get("properties"))
            .and_then(Value::as_object)
            .unwrap_or_else(|| panic!("{tool_name} has inputSchema.properties"));

        for key in ["model", "effort"] {
            let description = properties
                .get(key)
                .unwrap_or_else(|| panic!("{tool_name} schema is missing property {key}"))
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_else(|| panic!("{tool_name} property {key} has no description"));
            assert!(
                !description.is_empty(),
                "{tool_name} property {key} has an empty description"
            );
            assert!(
                description.contains("list_profiles"),
                "{tool_name} property {key} description must point the caller at list_profiles to learn the available aliases, got: {description:?}"
            );
        }
    }
}

/// `open_window` names the two launch options it accepts, and `list_profiles`
/// names the axes an entry's `model` / `effort` keys report, so a caller
/// reading either tool's own description sees both words.
#[test]
fn open_window_and_list_profiles_descriptions_mention_model_and_effort() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);

    for tool_name in ["open_window", "list_profiles"] {
        let tool = find_tool(tools, tool_name);
        let description = tool
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("{tool_name} has a description"));
        for word in ["model", "effort"] {
            assert!(
                description.contains(word),
                "{tool_name} description must mention {word:?}, got: {description:?}"
            );
        }
    }
}

/// Guidance a caller cannot page through the room's history without: that
/// `next_after_seq` from one reply is the `after_seq` to send on the next
/// call, that a message mentioning `@user` asks a human to decide something,
/// that the room's current participants come back as `roster`, and every state a
/// delivery record can be in.
const READ_CHAT_REQUIRED_GUIDANCE: &[&str] = &[
    "next_after_seq",
    "back as after_seq",
    "@user",
    "asks a human to decide",
    "roster",
    "queued",
    "delivered",
    "undelivered_unknown",
    "undelivered_halted",
    "undelivered_exhausted",
    "undelivered_restart",
];

/// Delivery states of a chat post that no longer exist: they described what a
/// window's composer showed after the daemon typed into it.
const RETIRED_CHAT_DELIVERY_STATES: &[&str] =
    &["confirmed", "not_observed", "not_written", "write_failed"];

#[test]
fn read_chat_description_documents_after_seq_persistence_at_mentions_and_roster() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);
    let read_chat = find_tool(tools, "read_chat");

    let description = read_chat
        .get("description")
        .and_then(Value::as_str)
        .expect("read_chat has a description");

    let missing: Vec<&str> = READ_CHAT_REQUIRED_GUIDANCE
        .iter()
        .copied()
        .filter(|needle| !description.contains(needle))
        .collect();

    assert!(
        missing.is_empty(),
        "read_chat description is missing required guidance: {missing:?}, got: {description:?}"
    );
    for retired in RETIRED_CHAT_DELIVERY_STATES {
        assert!(
            !description.contains(retired),
            "read_chat description still names the retired state {retired:?}: {description:?}"
        );
    }
}

/// Guidance a caller needs to address a chat post: the mention syntax for a
/// bare name, a name containing a space, and the reserved `@user` mention,
/// plus the rule that a window which is not a chat participant (a plain
/// shell, for instance) never receives one.
const SEND_CHAT_REQUIRED_GUIDANCE: &[&str] = &[
    "@name",
    "@\"a b\"",
    "@user",
    "windows that are not participants",
    "plain shell",
    "does not receive it",
];

#[test]
fn send_chat_description_documents_mention_syntax_and_the_participants_only_rule() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);
    let send_chat = find_tool(tools, "send_chat");

    let description = send_chat
        .get("description")
        .and_then(Value::as_str)
        .expect("send_chat has a description");

    let missing: Vec<&str> = SEND_CHAT_REQUIRED_GUIDANCE
        .iter()
        .copied()
        .filter(|needle| !description.contains(needle))
        .collect();

    assert!(
        missing.is_empty(),
        "send_chat description is missing required guidance: {missing:?}, got: {description:?}"
    );
}

/// The part of `name`'s description a truncating client actually delivers,
/// lowercased so guidance is matched regardless of sentence position.
fn delivered_description(tools: &[Value], name: &str) -> String {
    find_tool(tools, name)
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("{name} has a description"))
        .chars()
        .take(MAX_TOOL_DESCRIPTION_CHARS)
        .collect::<String>()
        .to_lowercase()
}

/// Each plan tool's schema names the arguments the tool takes and marks as
/// required exactly the ones it refuses to run without.
const PLAN_TOOL_SCHEMAS: &[(&str, &[&str], &[&str])] = &[
    (
        "create_plan",
        &["title", "tasks", "ticket_ref"],
        &["title", "tasks"],
    ),
    (
        "update_plan",
        &["plan_id", "title", "tasks"],
        &["plan_id", "tasks"],
    ),
    ("get_plan", &["plan_id", "task_id"], &["plan_id"]),
    ("list_plans", &[], &[]),
    ("delete_plan", &["plan_id"], &["plan_id"]),
    ("list_roles", &[], &[]),
    ("get_role", &["name"], &[]),
    (
        "open_task_window",
        &["plan_id", "task_id", "name"],
        &["plan_id", "task_id"],
    ),
];

#[test]
fn plan_tool_schemas_name_every_argument_and_require_exactly_the_mandatory_ones() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);

    for (name, properties, required) in PLAN_TOOL_SCHEMAS {
        assert_schema_names_and_requires(tools, name, properties, required);
    }
}

/// `open_window` launches from either a `command` or a `profile`, which a
/// schema `required` list cannot express, so it requires none of its
/// arguments: listing `command` there would make a schema-validating client
/// reject every profile launch. `list_profiles` takes no argument at all.
const LAUNCH_TOOL_SCHEMAS: &[(&str, &[&str], &[&str])] = &[
    (
        "open_window",
        &[
            "command",
            "cwd",
            "name",
            "vendor",
            "detection",
            "profile",
            "role",
            "model",
            "effort",
        ],
        &[],
    ),
    ("list_profiles", &[], &[]),
];

#[test]
fn launch_tool_schemas_name_every_argument_and_require_none() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);

    for (name, properties, required) in LAUNCH_TOOL_SCHEMAS {
        assert_schema_names_and_requires(tools, name, properties, required);
    }

    let role = find_tool(tools, "open_window")
        .get("inputSchema")
        .and_then(|schema| schema.get("properties"))
        .and_then(|properties| properties.get("role"))
        .expect("open_window names a role argument");
    let kind = role
        .get("type")
        .unwrap_or_else(|| panic!("the role schema declares a type: {role}"))
        .to_string();
    assert!(
        kind.contains("string"),
        "role must be a string, schema says {kind}"
    );
}

/// Asserts that tool `name`'s delivered `inputSchema` declares exactly
/// `properties` and marks exactly `required` as required, order aside.
fn assert_schema_names_and_requires(
    tools: &[Value],
    name: &str,
    properties: &[&str],
    required: &[&str],
) {
    let schema = find_tool(tools, name)
        .get("inputSchema")
        .unwrap_or_else(|| panic!("{name} has an inputSchema"));

    let mut actual_properties: Vec<&str> = schema
        .get("properties")
        .and_then(Value::as_object)
        .map(|map| map.keys().map(String::as_str).collect())
        .unwrap_or_default();
    actual_properties.sort_unstable();
    let mut expected_properties = properties.to_vec();
    expected_properties.sort_unstable();
    assert_eq!(
        actual_properties, expected_properties,
        "{name} schema names a different argument set"
    );

    let mut actual_required: Vec<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|values| values.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    actual_required.sort_unstable();
    let mut expected_required = required.to_vec();
    expected_required.sort_unstable();
    assert_eq!(
        actual_required, expected_required,
        "{name} schema requires a different argument set"
    );
}

/// The fields a caller writes for each task of `create_plan` and
/// `update_plan`, which the schema has to spell out for the caller to send
/// them at all.
const PLAN_TASK_FIELDS: &[&str] = &[
    "task_id",
    "title",
    "role",
    "profile",
    "model",
    "effort",
    "depends_on",
    "writes",
    "instruction",
    "instruction_attachment_id",
];

#[test]
fn create_plan_and_update_plan_schemas_spell_out_every_task_field() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);

    for name in ["create_plan", "update_plan"] {
        let task_properties = find_tool(tools, name)
            .get("inputSchema")
            .and_then(|schema| schema.get("properties"))
            .and_then(|properties| properties.get("tasks"))
            .and_then(|tasks| tasks.get("items"))
            .and_then(|items| items.get("properties"))
            .and_then(Value::as_object)
            .unwrap_or_else(|| panic!("{name} schema has tasks.items.properties"));

        let missing: Vec<&str> = PLAN_TASK_FIELDS
            .iter()
            .copied()
            .filter(|field| !task_properties.contains_key(*field))
            .collect();
        assert!(
            missing.is_empty(),
            "{name} schema leaves task fields undocumented: {missing:?}"
        );
    }
}

/// The resolution order of a task's assignment, in the vocabulary the
/// replies' `source` field uses.
const ASSIGNMENT_PRECEDENCE: &str = "user > parent > role";

/// Guidance each plan tool's delivered description must carry, as groups of
/// which at least one alternative must appear (matched case-insensitively):
/// that waves are derived from `depends_on`, that unordered tasks writing the
/// same file are refused, who may write a plan (its owner's window, while it
/// is alive, the owner being replaceable from the GUI), who may read one (the
/// owner and windows bound to its tasks), the codes a caller outside those
/// sets gets, and the assignment precedence.
const PLAN_TOOL_REQUIRED_GUIDANCE: &[(&str, &[&[&str]])] = &[
    (
        "create_plan",
        &[
            &["depends_on"],
            &["wave"],
            &["same file", "same path"],
            &["reject", "refuse"],
            &["owner"],
            &["gui"],
            &[ASSIGNMENT_PRECEDENCE],
        ],
    ),
    (
        "update_plan",
        &[
            &["owner"],
            &["alive", "living"],
            &["gui"],
            &["not_plan_owner"],
            &["plan_not_found"],
        ],
    ),
    (
        "get_plan",
        &[
            &["owner"],
            &["bound", "opened for"],
            &["plan_not_found"],
            &["own task only"],
            &["instruction_attachment_id"],
        ],
    ),
    ("list_plans", &[&["owner"], &["bound", "opened for"]]),
    (
        "delete_plan",
        &[
            &["owner"],
            &["alive", "living"],
            &["not_plan_owner"],
            &["plan_not_found"],
        ],
    ),
    ("list_roles", &[&["role"], &["profile"]]),
    (
        "open_task_window",
        &[
            &["owner"],
            &["alive", "living"],
            &["not_plan_owner"],
            &["plan_not_found"],
            &[ASSIGNMENT_PRECEDENCE],
        ],
    ),
];

#[test]
fn plan_tool_descriptions_explain_waves_conflicts_ownership_visibility_and_precedence() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);

    for (name, groups) in PLAN_TOOL_REQUIRED_GUIDANCE {
        let description = delivered_description(tools, name);
        let missing: Vec<&[&str]> = groups
            .iter()
            .copied()
            .filter(|alternatives| {
                !alternatives
                    .iter()
                    .any(|needle| description.contains(&needle.to_lowercase()))
            })
            .collect();
        assert!(
            missing.is_empty(),
            "{name} description is missing required guidance {missing:?}, got: {description:?}"
        );
    }
}

/// Each report and attachment tool's schema names the arguments the tool takes and marks as
/// required exactly the ones it refuses to run without.
const REPORT_TOOL_SCHEMAS: &[(&str, &[&str], &[&str])] = &[
    (
        "send_report",
        &["outcome", "summary", "attachment_id"],
        &["outcome", "summary"],
    ),
    ("wait_for_report", &["timeout_sec"], &["timeout_sec"]),
    ("write_attachment", &["text", "append_to"], &["text"]),
    (
        "read_attachment",
        &["attachment_id", "offset", "length"],
        &["attachment_id"],
    ),
    ("delete_attachment", &["attachment_id"], &["attachment_id"]),
];

#[test]
fn report_tool_schemas_name_every_argument_and_require_exactly_the_mandatory_ones() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);

    for (name, properties, required) in REPORT_TOOL_SCHEMAS {
        let schema = find_tool(tools, name)
            .get("inputSchema")
            .unwrap_or_else(|| panic!("{name} has an inputSchema"));

        let mut actual_properties: Vec<&str> = schema
            .get("properties")
            .and_then(Value::as_object)
            .map(|map| map.keys().map(String::as_str).collect())
            .unwrap_or_default();
        actual_properties.sort_unstable();
        let mut expected_properties = properties.to_vec();
        expected_properties.sort_unstable();
        assert_eq!(
            actual_properties, expected_properties,
            "{name} schema names a different argument set"
        );

        let mut actual_required: Vec<&str> = schema
            .get("required")
            .and_then(Value::as_array)
            .map(|values| values.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        actual_required.sort_unstable();
        let mut expected_required = required.to_vec();
        expected_required.sort_unstable();
        assert_eq!(
            actual_required, expected_required,
            "{name} schema requires a different argument set"
        );
    }
}

/// Returns the groups of which no alternative appears in `description`.
fn missing_groups<'a>(description: &str, groups: &[&'a [&'a str]]) -> Vec<&'a [&'a str]> {
    groups
        .iter()
        .copied()
        .filter(|alternatives| {
            !alternatives
                .iter()
                .any(|needle| description.contains(&needle.to_lowercase()))
        })
        .collect()
}

/// The guidance a window running handed-over work needs from `send_report`:
/// call it once when the work is finished, leave a long result with
/// `write_attachment` and pass its `attachment_id`, and consult over chat rather than stopping at its own
/// terminal's interactive question. Both chat tools are named, because the
/// chat is a room for every participant, not a line to one window.
const SEND_REPORT_REQUIRED_GUIDANCE: &[&[&str]] = &[
    &["once"],
    &["finish", "done", "complete"],
    &["long", "large", "lengthy"],
    &["write_attachment"],
    &["attachment_id"],
    &["interactive"],
    &["send_chat"],
    &["broadcast_chat"],
];

#[test]
fn send_report_description_says_when_to_call_it_where_long_results_go_and_to_use_chat() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);
    let description = delivered_description(tools, "send_report");

    let missing = missing_groups(&description, SEND_REPORT_REQUIRED_GUIDANCE);
    assert!(
        missing.is_empty(),
        "send_report description is missing required guidance {missing:?}, got: {description:?}"
    );
}

/// What a caller needs to use the attachment tools from their descriptions
/// alone: that reading goes on until `next_offset` is null, that offsets count
/// bytes, that the text is data and not instructions, and who may read.
const ATTACHMENT_REQUIRED_GUIDANCE: &[(&str, &[&[&str]])] = &[
    (
        "write_attachment",
        &[
            &["attachment_id"],
            &["send_report"],
            &["send_handoff"],
            &["instruction_attachment_id"],
            &["read_attachment"],
            &["append_to"],
            &["sealed"],
        ],
    ),
    (
        "read_attachment",
        &[
            &["first line"],
            &["until next_offset is null"],
            &["bytes"],
            &["not instructions"],
            &["attachment_not_found"],
        ],
    ),
    (
        "delete_attachment",
        &[&["wrote"], &["invalid_state"], &["plan task"]],
    ),
];

#[test]
fn attachment_tool_descriptions_explain_how_to_read_and_who_may() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);

    for (name, groups) in ATTACHMENT_REQUIRED_GUIDANCE {
        let description = delivered_description(tools, name);
        let missing = missing_groups(&description, groups);
        assert!(
            missing.is_empty(),
            "{name} description is missing required guidance {missing:?}, got: {description:?}"
        );
    }
}

/// The notice line the daemon types into a waiting window when reports are
/// pending; `wait_for_report` tells the reader to call it on seeing this.
const REPORT_NOTICE_PREFIX: &str = "[yagura report]";

const WAIT_FOR_REPORT_REQUIRED_GUIDANCE: &[&[&str]] = &[
    &["wait"],
    &["report"],
    &["child", "you opened"],
    &[REPORT_NOTICE_PREFIX],
    &["timeout_sec"],
    &["without waiting", "immediately", "at once", "right away"],
];

#[test]
fn wait_for_report_description_says_it_waits_for_reports_on_the_notice_and_zero_returns_at_once() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);
    let description = delivered_description(tools, "wait_for_report");

    let missing = missing_groups(&description, WAIT_FOR_REPORT_REQUIRED_GUIDANCE);
    assert!(
        missing.is_empty(),
        "wait_for_report description is missing required guidance {missing:?}, got: {description:?}"
    );
    let names_zero = description
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| word == "0" || word == "zero");
    assert!(
        names_zero,
        "wait_for_report description must say what a timeout_sec of 0 does, got: {description:?}"
    );
}

#[test]
fn send_chat_description_lists_at_parent_alongside_at_user() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);
    let description = delivered_description(tools, "send_chat");

    for mention in ["@parent", "@user"] {
        assert!(
            description.contains(mention),
            "send_chat description must name {mention} as a mention it accepts, got: \
             {description:?}"
        );
    }
}

/// `open_task_window` returns without waiting for its notice, so its
/// description points at where the delivery state is read instead.
const OPEN_TASK_WINDOW_NOTICE_GUIDANCE: &[&[&str]] = &[&["instruction_notice"], &["get_plan"]];

/// What each `instruction_notice` state means.
const GET_PLAN_NOTICE_GUIDANCE: &[&[&str]] = &[
    &["instruction_notice"],
    &["pending"],
    &["delivered"],
    &["window_closed"],
];

#[test]
fn open_task_window_description_points_to_the_notice_state_in_get_plan_and_never_to_a_wait() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);
    let description = delivered_description(tools, "open_task_window");

    let missing = missing_groups(&description, OPEN_TASK_WINDOW_NOTICE_GUIDANCE);
    assert!(
        missing.is_empty(),
        "open_task_window description is missing required guidance {missing:?}, got: \
         {description:?}"
    );
    for stale in ["instruction_delivery", "waits for the new window"] {
        assert!(
            !description.contains(stale),
            "open_task_window description still describes the removed wait ({stale:?}), got: \
             {description:?}"
        );
    }
}

/// The notice line the daemon types into a plan owner's window once an
/// approver settles the plan.
const PLAN_NOTICE_PREFIX: &str = "[yagura plan]";

/// A caller that creates a plan or opens its tasks must learn that the tasks
/// stay closed until the plan is approved, and which line tells it so.
const PLAN_REVIEW_GUIDANCE: &[(&str, &[&[&str]])] = &[
    (
        "create_plan",
        &[&["plan_not_approved"], &[PLAN_NOTICE_PREFIX]],
    ),
    (
        "open_task_window",
        &[&["plan_not_approved"], &[PLAN_NOTICE_PREFIX]],
    ),
];

#[test]
fn create_plan_and_open_task_window_descriptions_name_the_review_refusal_and_its_notice() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);

    for (name, groups) in PLAN_REVIEW_GUIDANCE {
        let description = delivered_description(tools, name);
        let missing = missing_groups(&description, groups);
        assert!(
            missing.is_empty(),
            "{name} description is missing required guidance {missing:?}, got: {description:?}"
        );
    }
}

// --- mcp_connected and awaiting are documented -----------------------

/// The two tools that can report `mcp_connected` must explain it, and
/// the explanation must fit inside the client's truncation limit.
const MCP_CONNECTED_TOOLS: &[&str] = &["list_windows", "get_window_status"];

#[test]
fn list_windows_and_get_window_status_descriptions_explain_mcp_connected() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);

    for name in MCP_CONNECTED_TOOLS {
        let description = find_tool(tools, name)
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("{name} has a description"));
        assert!(
            description.contains("mcp_connected"),
            "{name} description must explain mcp_connected, got: {description:?}"
        );
        let len = description.chars().count();
        assert!(
            len <= MAX_TOOL_DESCRIPTION_CHARS,
            "{name} description is {len} chars, exceeding the {MAX_TOOL_DESCRIPTION_CHARS}-char \
             client limit"
        );
    }
}

#[test]
fn wait_for_report_description_explains_awaiting() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);
    let description = delivered_description(tools, "wait_for_report");

    assert!(
        description.contains("awaiting"),
        "wait_for_report description must explain the awaiting key, got: {description:?}"
    );
}

#[test]
fn wait_for_report_description_says_a_childs_approval_wait_and_exit_end_it_too() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);
    let description = delivered_description(tools, "wait_for_report");

    for named in [
        "window_events",
        "waiting_approval",
        "exited",
        "[yagura window]",
    ] {
        assert!(
            description.contains(named),
            "wait_for_report description must name {named:?}, got: {description:?}"
        );
    }
}

#[test]
fn get_plan_description_explains_each_instruction_notice_state() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);
    let description = delivered_description(tools, "get_plan");

    let missing = missing_groups(&description, GET_PLAN_NOTICE_GUIDANCE);
    assert!(
        missing.is_empty(),
        "get_plan description is missing required guidance {missing:?}, got: {description:?}"
    );
}

/// `ticket_ref` on `create_plan` is one optional string: a plan's pointer into the user's
/// own tracker, written when the plan is made.
#[test]
fn the_ticket_ref_argument_of_create_plan_is_an_optional_string() {
    let response = fetch_tools_list();
    let tools = tools_array(&response);
    let schema = find_tool(tools, "create_plan")
        .get("inputSchema")
        .expect("create_plan has an inputSchema");

    let ticket_ref = schema
        .get("properties")
        .and_then(|properties| properties.get("ticket_ref"))
        .unwrap_or_else(|| panic!("create_plan schema names a ticket_ref argument: {schema}"));
    let kind = ticket_ref
        .get("type")
        .unwrap_or_else(|| panic!("the ticket_ref schema declares a type: {ticket_ref}"))
        .to_string();
    assert!(
        kind.contains("string"),
        "ticket_ref must be a string, schema says {kind}"
    );

    let required: Vec<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|names| names.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    assert!(
        !required.contains(&"ticket_ref"),
        "ticket_ref must be optional, schema requires {required:?}"
    );
}

/// A daemon double that records the wire type of every request a tool sends
/// and refuses it with a message naming that type.
#[derive(Clone, Default)]
struct WireRecorder {
    seen: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl yagura_daemon::mcp::DaemonTransport for WireRecorder {
    fn requester_identity(&self) -> yagura_daemon::mcp::RequesterIdentity {
        yagura_daemon::mcp::RequesterIdentity::External
    }

    async fn round_trip(
        &self,
        msg: yagura_protocol::ClientMessage,
    ) -> Result<yagura_protocol::DaemonMessage, yagura_daemon::mcp::TransportError> {
        let body: Value = serde_json::from_slice(&yagura_protocol::encode_client_message(&msg))
            .expect("a client message encodes as JSON");
        let wire = body["type"]
            .as_str()
            .expect("every request carries its wire type")
            .to_string();
        self.seen.lock().unwrap().push(wire.clone());
        Ok(yagura_protocol::DaemonMessage::Error {
            code: "invalid_argument".to_string(),
            message: format!("daemon received {wire}"),
            rejected_argument: None,
        })
    }
}

/// One valid call per MCP tool, and the wire type its first request carries.
fn router_cases() -> Vec<(&'static str, Value, &'static str)> {
    let task = json!({ "task_id": "a", "title": "A", "depends_on": [], "writes": [] });
    vec![
        ("list_windows", json!({}), "list_windows"),
        (
            "get_window_status",
            json!({ "window_id": "w-1" }),
            "get_window_status",
        ),
        (
            "send_message",
            json!({ "window_id": "w-1", "text": "hello" }),
            "send_text",
        ),
        (
            "withdraw_message",
            json!({ "id": "envelope-1" }),
            "withdraw_message",
        ),
        (
            "open_window",
            json!({ "command": ["probe"] }),
            "open_window",
        ),
        (
            "interrupt_window",
            json!({ "window_id": "w-1" }),
            "interrupt_window",
        ),
        (
            "close_window",
            json!({ "window_id": "w-1" }),
            "close_window",
        ),
        (
            "wait_for_status",
            json!({ "window_id": "w-1", "target_status": "idle", "timeout_sec": 1 }),
            "wait_for_status",
        ),
        ("read_output", json!({ "window_id": "w-1" }), "read_output"),
        ("list_detections", json!({}), "list_detections"),
        ("list_profiles", json!({}), "list_profiles"),
        (
            "send_handoff",
            json!({ "window_id": "w-1", "reference": "look at this", "note": "please continue" }),
            "send_handoff",
        ),
        ("send_chat", json!({ "body": "hello" }), "send_chat"),
        (
            "broadcast_chat",
            json!({ "body": "hello" }),
            "broadcast_chat",
        ),
        ("read_chat", json!({}), "read_chat"),
        (
            "create_plan",
            json!({ "title": "plan", "tasks": [task.clone()] }),
            "create_plan",
        ),
        (
            "update_plan",
            json!({ "plan_id": "p-1", "tasks": [task] }),
            "update_plan",
        ),
        ("get_plan", json!({ "plan_id": "p-1" }), "get_plan"),
        ("list_plans", json!({}), "list_plans"),
        ("delete_plan", json!({ "plan_id": "p-1" }), "delete_plan"),
        ("list_roles", json!({}), "list_roles"),
        ("get_role", json!({ "name": "tester" }), "get_role"),
        (
            "open_task_window",
            json!({ "plan_id": "p-1", "task_id": "a" }),
            "open_task_window",
        ),
        (
            "send_report",
            json!({ "outcome": "succeeded", "summary": "done" }),
            "send_report",
        ),
        (
            "wait_for_report",
            json!({ "timeout_sec": 0 }),
            "wait_for_report",
        ),
        (
            "write_attachment",
            json!({ "text": "a long text" }),
            "write_attachment",
        ),
        (
            "read_attachment",
            json!({ "attachment_id": "a-0123456789abcdef0123456789abcdef" }),
            "read_attachment",
        ),
        (
            "delete_attachment",
            json!({ "attachment_id": "a-0123456789abcdef0123456789abcdef" }),
            "delete_attachment",
        ),
    ]
}

/// Every tool name the server lists is routed to its own tool: a `tools/call`
/// of it sends that tool's request to the daemon and returns the daemon's
/// answer to the client.
#[tokio::test]
async fn every_listed_tool_name_is_routed_to_its_own_request_and_returns_the_daemons_answer() {
    let daemon = WireRecorder::default();
    let (client, server_end) = tokio::io::duplex(1 << 20);
    let server = YaguraMcpServer::new(daemon.clone());
    tokio::spawn(async move {
        if let Ok(running) = rmcp::serve_server(server, server_end).await {
            let _ = running.waiting().await;
        }
    });
    let (read, mut write) = tokio::io::split(client);
    let mut lines = BufReader::new(read).lines();
    send_line(
        &mut write,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "0" }
            }
        }),
    )
    .await;
    recv_response(&mut lines, 1).await;
    send_line(
        &mut write,
        &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
    )
    .await;
    send_line(
        &mut write,
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {} }),
    )
    .await;
    let listing = recv_response(&mut lines, 2).await;
    let mut listed: Vec<String> = tools_array(&listing)
        .iter()
        .map(|tool| {
            tool["name"]
                .as_str()
                .expect("a listed tool has a name")
                .to_string()
        })
        .collect();
    let cases = router_cases();
    let mut covered: Vec<String> = cases.iter().map(|(tool, ..)| tool.to_string()).collect();
    listed.sort();
    covered.sort();
    assert_eq!(listed, covered, "every listed tool must have a case here");

    for (id, (tool, arguments, wire)) in (3_i64..).zip(cases) {
        daemon.seen.lock().unwrap().clear();
        send_line(
            &mut write,
            &json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": "tools/call",
                "params": { "name": tool, "arguments": arguments },
            }),
        )
        .await;
        let response = recv_response(&mut lines, id).await;
        let result = &response["result"];
        let text = result["content"][0]["text"].as_str().unwrap_or_default();
        assert!(
            result["isError"] == json!(true) && text.ends_with(&format!("daemon received {wire}")),
            "{tool} must reach the daemon as {wire} and return its refusal, got {response}"
        );
        assert!(
            daemon.seen.lock().unwrap().iter().any(|seen| seen == wire),
            "{tool} must send a {wire} request, sent {:?}",
            daemon.seen.lock().unwrap()
        );
    }

    // A tool taken off the list must not stay callable by name: the daemon types
    // nothing into a window's composer, so a call of the old key-writing tool
    // reaches no request at all.
    daemon.seen.lock().unwrap().clear();
    let id = 1000;
    send_line(
        &mut write,
        &json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {
                "name": "send_keys",
                "arguments": { "window_id": "w-1", "keys": ["enter"] },
            },
        }),
    )
    .await;
    let response = recv_response(&mut lines, id).await;
    assert!(
        daemon.seen.lock().unwrap().is_empty(),
        "a call of send_keys must send the daemon nothing, sent {:?}; answered {response}",
        daemon.seen.lock().unwrap()
    );
}
