//! The MCP tools: the arguments each takes and the reply it gives, measured on
//! the server a client talks to, with the daemon behind it played by a double.
//!
//! A tool's `inputSchema` is written by hand and its arguments are read by a
//! type of their own. The two are held against each other here, so what the
//! baseline keeps of the schema is what the tool does.

use std::collections::BTreeSet;
use std::future::Future;
use std::sync::{Arc, Mutex};

use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use yagura_daemon::mcp::attachment_tools::{delete_attachment, read_attachment, write_attachment};
use yagura_daemon::mcp::plan_tools::{
    create_plan, delete_plan, get_plan, get_role, open_task_window, update_plan,
};
use yagura_daemon::mcp::report_tools::{send_report, wait_for_report};
use yagura_daemon::mcp::tools::{
    broadcast_chat, close_window, get_window_status, interrupt_window, open_window, read_chat,
    read_output, send_chat, send_handoff, send_message, wait_for_status, withdraw_message,
};
use yagura_daemon::mcp::{DaemonTransport, RequesterIdentity, TransportError};
use yagura_protocol::{
    ClientMessage, DaemonMessage, ProfileInfo, ReportOutcome, RoleListEntry, RolePromptDetail,
    RolePromptSummary, WindowStatus,
};

use crate::mcp::tool_listing::router_cases;
use crate::mcp::{PipeClient, tool_reply};

use super::breaks::{Contract, Entry};
use super::samples::{FREE, samples};
use super::shape::Shape;

/// The daemon behind the tools: answers every request with one reply, and
/// tells whether it was asked.
#[derive(Clone)]
struct PlayedDaemon(Arc<Mutex<Played>>);

struct Played {
    reply: DaemonMessage,
    requester: RequesterIdentity,
    asked: bool,
}

impl PlayedDaemon {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(Played {
            reply: DaemonMessage::Pong,
            requester: RequesterIdentity::External,
            asked: false,
        })))
    }

    fn answer_with(&self, reply: &DaemonMessage, requester: RequesterIdentity) {
        let mut played = self.0.lock().unwrap();
        played.reply = reply.clone();
        played.requester = requester;
    }

    /// Whether a request came since this was last asked.
    fn was_asked(&self) -> bool {
        std::mem::take(&mut self.0.lock().unwrap().asked)
    }
}

impl DaemonTransport for PlayedDaemon {
    fn requester_identity(&self) -> RequesterIdentity {
        self.0.lock().unwrap().requester.clone()
    }

    async fn round_trip(&self, _msg: ClientMessage) -> Result<DaemonMessage, TransportError> {
        let mut played = self.0.lock().unwrap();
        played.asked = true;
        Ok(played.reply.clone())
    }
}

/// One tool as the code behind it is written.
struct Tool {
    name: &'static str,
    /// The arguments its function reads.
    arguments: Shape,
    /// Samples of the reply its function turns into the tool's.
    replies: Vec<DaemonMessage>,
}

/// A tool whose function reads its arguments as `A`.
fn tool<A: DeserializeOwned, F: Future>(
    name: &'static str,
    _function: impl Fn(&'static PlayedDaemon, A) -> F,
    replies: Vec<DaemonMessage>,
) -> Tool {
    let read: Vec<Value> = samples(|s| s.make_with_json::<A>().1);
    Tool {
        name,
        arguments: Shape::read(&read, &|arguments| {
            serde_json::from_value::<A>(arguments.clone()).is_ok()
        }),
        replies,
    }
}

/// A tool whose function takes no arguments.
fn bare_tool(name: &'static str, replies: Vec<DaemonMessage>) -> Tool {
    Tool {
        name,
        arguments: Shape::written([&json!({})]),
        replies,
    }
}

fn tools() -> Vec<Tool> {
    let plan = || samples(|s| DaemonMessage::PlanDetail { plan: s.make() });
    let chat_posted = || {
        samples(|s| DaemonMessage::ChatPosted {
            room_id: s.make(),
            seq: s.make(),
            targets: s.make(),
            user: s.make(),
            unresolved: s.make(),
            halted: s.make(),
        })
    };
    // The states of a prompt file are tagged inside their own object, which a
    // sample cannot be made of.
    let role_list = [
        |_| RolePromptSummary::Absent,
        |bytes| RolePromptSummary::Present { bytes },
        |_| RolePromptSummary::Waiting,
    ]
    .iter()
    .flat_map(|prompt| {
        samples(|s| DaemonMessage::RoleList {
            roles: vec![RoleListEntry {
                role: s.make(),
                prompt: prompt(s.make()),
            }],
            default_role: s.make(),
        })
    })
    .chain(samples(|s| DaemonMessage::RoleList {
        roles: vec![RoleListEntry {
            role: s.make(),
            prompt: RolePromptSummary::Unreadable { reason: s.make() },
        }],
        default_role: s.make(),
    }))
    .collect();
    // An unreadable prompt is an error of the tool, not a reply.
    let role_detail = [
        |_| RolePromptDetail::Absent,
        |text| RolePromptDetail::Present { text },
    ]
    .iter()
    .flat_map(|prompt| {
        samples(|s| DaemonMessage::RoleDetail {
            role: s.make(),
            prompt: prompt(s.make()),
            moved_aside: s.make(),
        })
    })
    .collect();

    vec![
        bare_tool(
            "list_windows",
            samples(|s| DaemonMessage::WindowList { windows: s.make() }),
        ),
        tool(
            "get_window_status",
            get_window_status,
            samples(|s| DaemonMessage::WindowStatus {
                window_id: s.make(),
                status: s.make(),
                since_ms: s.make(),
                last_output_summary: s.make(),
                exit_code: s.make(),
                unknown_reason: s.make(),
                detection_warning: s.make(),
                mcp_connected: s.make(),
                queued_count: s.make(),
                queued_ids: s.make(),
            }),
        ),
        tool(
            "send_message",
            send_message,
            samples(|s| DaemonMessage::TextSent {
                window_id: s.make(),
                id: s.make(),
                state: s.make(),
                note: s.make(),
            }),
        ),
        tool(
            "withdraw_message",
            withdraw_message,
            samples(|s| DaemonMessage::MessageWithdrawn {
                id: s.make(),
                outcome: s.make(),
            }),
        ),
        tool(
            "open_window",
            open_window,
            samples(|s| DaemonMessage::WindowOpened {
                window_id: s.make(),
                detection_warning: s.make(),
                name: s.make(),
            }),
        ),
        tool(
            "interrupt_window",
            interrupt_window,
            samples(|s| DaemonMessage::WindowInterrupted {
                window_id: s.make(),
                outcome: s.make(),
            }),
        ),
        tool(
            "close_window",
            close_window,
            samples(|s| DaemonMessage::WindowClosed {
                window_id: s.make(),
            }),
        ),
        tool(
            "wait_for_status",
            wait_for_status,
            samples(|s| DaemonMessage::WaitResult {
                window_id: s.make(),
                outcome: s.make(),
                status: s.make(),
            }),
        ),
        tool(
            "read_output",
            read_output,
            samples(|s| DaemonMessage::WindowOutput {
                window_id: s.make(),
                text: s.make(),
                truncated: s.make(),
            }),
        ),
        bare_tool(
            "list_detections",
            samples(|s| DaemonMessage::DetectionList {
                names: s.make(),
                bundled_names: s.make(),
                directory_names: s.make(),
                warning: s.make(),
            }),
        ),
        bare_tool(
            "list_profiles",
            samples(|s| {
                let mut profiles: Vec<ProfileInfo> = s.make();
                for profile in &mut profiles {
                    // The tool leaves a disabled profile out.
                    profile.enabled = true;
                }
                DaemonMessage::ProfileList {
                    profiles,
                    warnings: s.make(),
                }
            }),
        ),
        tool(
            "send_handoff",
            send_handoff,
            samples(|s| DaemonMessage::HandoffSent {
                window_id: s.make(),
                opened: s.make(),
                id: s.make(),
                state: s.make(),
                note: s.make(),
                name: s.make(),
            }),
        ),
        tool("send_chat", send_chat, chat_posted()),
        tool("broadcast_chat", broadcast_chat, chat_posted()),
        tool(
            "read_chat",
            read_chat,
            samples(|s| DaemonMessage::ChatMessages {
                room_id: s.make(),
                messages: s.make(),
                next_after_seq: s.make(),
                halted: s.make(),
                needs_user: s.make(),
                roster: s.make(),
            }),
        ),
        tool("create_plan", create_plan, plan()),
        tool("update_plan", update_plan, plan()),
        tool("get_plan", get_plan, plan()),
        bare_tool(
            "list_plans",
            samples(|s| DaemonMessage::PlanList { plans: s.make() }),
        ),
        tool(
            "delete_plan",
            delete_plan,
            samples(|s| DaemonMessage::PlanDeleted { plan_id: s.make() }),
        ),
        bare_tool("list_roles", role_list),
        tool("get_role", get_role, role_detail),
        tool(
            "open_task_window",
            open_task_window,
            samples(|s| DaemonMessage::TaskWindowOpened {
                plan_id: s.make(),
                task_id: s.make(),
                window_id: s.make(),
                name: s.make(),
                assignment: s.make(),
            }),
        ),
        tool(
            "send_report",
            send_report,
            samples(|s| DaemonMessage::ReportSent {
                delivered_to: s.make(),
                task: s.make(),
                state: s.make(),
                note: s.make(),
            }),
        ),
        tool(
            "wait_for_report",
            wait_for_report,
            samples(|s| DaemonMessage::Reports {
                reports: s.make(),
                awaiting: s.make(),
                window_events: s.make(),
            }),
        ),
        tool(
            "write_attachment",
            write_attachment,
            samples(|s| DaemonMessage::AttachmentWritten {
                attachment_id: s.make(),
                total_bytes: s.make(),
            }),
        ),
        tool(
            "read_attachment",
            read_attachment,
            samples(|s| DaemonMessage::AttachmentRead {
                offset: s.make(),
                next_offset: s.make(),
                total_bytes: s.make(),
                text: s.make(),
            }),
        ),
        tool(
            "delete_attachment",
            delete_attachment,
            samples(|s| DaemonMessage::AttachmentDeleted {
                attachment_id: s.make(),
            }),
        ),
    ]
}

/// Calls the server takes: one of each tool, and for a tool whose arguments
/// rule each other out, one for each way to call it.
fn accepted_calls() -> Vec<(&'static str, Value)> {
    let mut calls: Vec<(&str, Value)> = router_cases()
        .into_iter()
        .map(|(tool, arguments, _)| (tool, arguments))
        .collect();
    calls.extend([
        ("open_window", json!({ "profile": FREE })),
        ("open_window", json!({ "role": FREE })),
        (
            "send_handoff",
            json!({ "profile": FREE, "reference": FREE, "note": FREE }),
        ),
    ]);
    calls
}

/// The server's tools in front of a played daemon.
struct Server {
    daemon: PlayedDaemon,
    client: PipeClient,
}

impl Server {
    async fn start() -> Self {
        let daemon = PlayedDaemon::new();
        let client = PipeClient::connect(daemon.clone()).await;
        Self { daemon, client }
    }

    /// The name and the `inputSchema` of every tool the server lists.
    async fn listing(&mut self) -> Vec<(String, Shape)> {
        let response = self.client.request("tools/list", json!({})).await;
        response["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| {
                let name = tool["name"].as_str().unwrap().to_string();
                (name, Shape::from_schema(&tool["inputSchema"]))
            })
            .collect()
    }

    /// Whether the tool takes `arguments`: it asks the daemon only once it
    /// has.
    async fn takes(&mut self, tool: &str, arguments: Value) -> bool {
        self.daemon.was_asked();
        self.client.call_tool(tool, arguments).await;
        self.daemon.was_asked()
    }

    /// Whether the tool takes one of `calls` with `argument` set to `value`.
    async fn takes_argument(
        &mut self,
        tool: &str,
        calls: &[Value],
        argument: &str,
        value: &str,
    ) -> bool {
        for call in calls {
            let mut call = call.clone();
            call[argument] = json!(value);
            if self.takes(tool, call).await {
                return true;
            }
        }
        false
    }

    /// The reply of `tool` as a JSON value, or its refusal.
    async fn reply(&mut self, tool: &str, arguments: &Value) -> Result<Value, String> {
        let response = self.client.call_tool(tool, arguments.clone()).await;
        let (is_error, text) = tool_reply(&response);
        if is_error {
            return Err(text);
        }
        Ok(serde_json::from_str(&text).unwrap_or_else(|_| {
            // `read_attachment` alone answers in text, led by a line of JSON.
            let (first_line, rest) = text
                .split_once('\n')
                .unwrap_or_else(|| panic!("{tool} answers neither JSON nor lines: {text}"));
            let first_line: Value = serde_json::from_str(first_line)
                .unwrap_or_else(|err| panic!("{tool} leads with no JSON ({err}): {text}"));
            json!({ "first_line": first_line, "rest": rest })
        }))
    }
}

fn calls_of(tool: &str) -> Vec<Value> {
    accepted_calls()
        .into_iter()
        .filter(|(name, _)| *name == tool)
        .map(|(_, arguments)| arguments)
        .collect()
}

/// Every word of the types a tool reads a string argument as.
fn argument_words() -> BTreeSet<String> {
    samples(|s| {
        [
            json!(s.make::<WindowStatus>()),
            json!(s.make::<ReportOutcome>()),
        ]
    })
    .concat()
    .iter()
    .map(|word| word.as_str().unwrap().to_string())
    .collect()
}

/// The contract as this build keeps it. A tool's input is its `inputSchema`,
/// with what the schema leaves to its text: the range of a number, as the
/// tool's argument type reads it, and the words of a string argument that
/// takes only some.
///
/// Also says what could not be measured, rather than panic: a change that
/// breaks the contract can keep a tool from running as it is measured, and
/// what it broke is to be named all the same.
pub async fn contract() -> (Contract, Vec<String>) {
    let mut server = Server::start().await;
    let mut contract = Contract::new();
    let mut unmeasured = Vec::new();
    let schemas = server.listing().await;
    let mut tools = tools();
    for (name, mut input) in schemas {
        let Some(place) = tools.iter().position(|tool| tool.name == name) else {
            unmeasured.push(not_measured(&name));
            let output = None;
            contract.insert(name, Entry { input, output });
            continue;
        };
        let tool = tools.swap_remove(place);
        input.limit_as(&tool.arguments);

        let mut calls = Vec::new();
        for call in calls_of(&name) {
            if server.takes(&name, call.clone()).await {
                calls.push(call);
            }
        }
        if calls.is_empty() {
            unmeasured.push(format!(
                "{name} takes none of its calls in accepted_calls of mcp_tools.rs: correct them"
            ));
            let output = None;
            contract.insert(name, Entry { input, output });
            continue;
        }
        for (argument, shape) in &mut input.properties {
            if !shape.has("string") || server.takes_argument(&name, &calls, argument, FREE).await {
                continue;
            }
            let mut taken = BTreeSet::new();
            for word in argument_words() {
                if server.takes_argument(&name, &calls, argument, &word).await {
                    taken.insert(word);
                }
            }
            if taken.is_empty() {
                unmeasured.push(format!(
                    "{name} refuses {argument}: add a call that takes it to accepted_calls of \
                     mcp_tools.rs, or the type of its words to argument_words"
                ));
                continue;
            }
            if let Some(words) = shape.words.as_ref().filter(|words| **words != taken) {
                unmeasured.push(format!(
                    "{name}.{argument}: the schema lists {words:?}, the code takes {taken:?}"
                ));
            }
            shape.words = Some(taken);
        }

        let mut replies = Vec::new();
        for reply in &tool.replies {
            for requester in [
                RequesterIdentity::External,
                RequesterIdentity::Window(FREE.to_string()),
                RequesterIdentity::Refused(FREE.to_string()),
            ] {
                server.daemon.answer_with(reply, requester);
                match server.reply(&name, &calls[0]).await {
                    Ok(reply) => replies.push(reply),
                    Err(refusal) => {
                        unmeasured.push(format!("{name} refuses a sample reply: {refusal}"));
                    }
                }
            }
        }
        let output = Some(Shape::written(&replies));
        contract.insert(name, Entry { input, output });
    }
    for tool in tools {
        unmeasured.push(format!(
            "{} is not listed by the server: take it out of tools() in mcp_tools.rs",
            tool.name
        ));
    }
    (contract, unmeasured)
}

fn not_measured(tool: &str) -> String {
    format!("{tool} is not measured: add it to tools() in mcp_tools.rs")
}

/// Arguments a tool still reads only to refuse them, so its schema does not
/// name them.
const REFUSED_ARGUMENTS: [(&str, &str); 1] = [("send_report", "path")];

/// What the schema `says` of a value and the type that reads it does not, or
/// the other way round. A type also reads null where it reads a value that
/// may be left out; the schema does not offer that.
fn differences(says: &Shape, reads: &Shape, at: &str) -> Vec<String> {
    let mut found = Vec::new();
    let types: BTreeSet<&String> = reads.types.iter().filter(|kind| *kind != "null").collect();
    if says.types.iter().collect::<BTreeSet<_>>() != types {
        found.push(format!(
            "{at}: the schema says {:?}, the code reads {types:?}",
            says.types
        ));
    }
    for (name, says_property) in &says.properties {
        let at = format!("{at}.{name}");
        match reads.properties.get(name) {
            Some(reads_property) => found.extend(differences(says_property, reads_property, &at)),
            None => found.push(format!("{at}: in the schema, not read by the code")),
        }
    }
    for name in reads.properties.keys() {
        if !says.properties.contains_key(name) {
            found.push(format!("{at}.{name}: read by the code, not in the schema"));
        }
    }
    for name in says.required.symmetric_difference(&reads.required) {
        let place = if says.required.contains(name) {
            "schema"
        } else {
            "code"
        };
        found.push(format!("{at}.{name}: required by the {place} only"));
    }
    match (&says.items, &reads.items) {
        (Some(says), Some(reads)) => {
            found.extend(differences(says, reads, &format!("{at}[]")));
        }
        (None, None) => {}
        _ => found.push(format!("{at}[]: described on one side only")),
    }
    found
}

/// The arguments among `names` the tool refuses to run without: no accepted
/// call goes through once the argument is taken out of it.
async fn needed(server: &mut Server, tool: &str, names: BTreeSet<String>) -> BTreeSet<String> {
    let mut needed = BTreeSet::new();
    for name in names {
        let mut runs = false;
        for mut call in calls_of(tool) {
            call.as_object_mut().unwrap().remove(&name);
            runs |= server.takes(tool, call).await;
        }
        if !runs {
            needed.insert(name);
        }
    }
    needed
}

#[tokio::test]
async fn every_input_schema_names_types_and_requires_what_the_code_reads() {
    let mut server = Server::start().await;
    let mut found = Vec::new();
    let mut refused = BTreeSet::new();
    let schemas = server.listing().await;
    let tools = tools();
    for (name, schema) in &schemas {
        let Some(tool) = tools.iter().find(|tool| tool.name == name) else {
            found.push(not_measured(name));
            continue;
        };
        let mut reads = tool.arguments.clone();
        // The top level of an argument type is all options, so that the tool
        // answers a missing argument itself.
        let names = reads.properties.keys().cloned().collect();
        reads.required = needed(&mut server, name, names).await;
        for (_, argument) in REFUSED_ARGUMENTS.iter().filter(|(tool, _)| tool == name) {
            assert!(reads.properties.remove(*argument).is_some());
            if !server
                .takes_argument(name, &calls_of(name), argument, FREE)
                .await
            {
                refused.insert((name.as_str(), *argument));
            }
        }
        found.extend(differences(schema, &reads, name));
    }
    assert!(
        found.is_empty(),
        "a tool's inputSchema (server.rs) and the arguments its code reads differ:\n{}",
        found.join("\n")
    );
    assert_eq!(refused, BTreeSet::from(REFUSED_ARGUMENTS));
}

#[tokio::test]
async fn every_call_the_tools_are_measured_with_is_taken() {
    let mut server = Server::start().await;
    let mut refused = Vec::new();
    for (tool, arguments) in accepted_calls() {
        if !server.takes(tool, arguments.clone()).await {
            refused.push(format!("{tool} {arguments}"));
        }
    }
    assert_eq!(refused, [""; 0], "calls the tools must take");
}

#[test]
fn every_way_a_schema_and_the_code_differ_is_named() {
    let schema = |properties: Value, required: Value| {
        Shape::from_schema(&json!({
            "type": "object", "properties": properties, "required": required,
        }))
    };
    let text = json!({ "type": "string" });
    let count = json!({ "type": "integer" });
    let says = schema(
        json!({ "same": text, "typed": text, "unread": text, "must": text }),
        json!(["must"]),
    );
    let reads = schema(
        json!({
            "same": { "type": ["null", "string"] }, "typed": count, "unsaid": text, "must": text,
        }),
        json!(["same"]),
    );
    let expected = [
        "t.typed: the schema says {\"string\"}, the code reads {\"integer\"}",
        "t.unread: in the schema, not read by the code",
        "t.unsaid: read by the code, not in the schema",
        "t.must: required by the schema only",
        "t.same: required by the code only",
    ];
    assert_eq!(differences(&says, &reads, "t"), expected);

    // The same inside the elements of a list.
    let list = |items: &Shape| Shape {
        types: BTreeSet::from(["array".to_string()]),
        items: Some(Box::new(items.clone())),
        ..Shape::default()
    };
    assert_eq!(
        differences(&list(&says), &list(&reads), "l"),
        expected.map(|line| line.replacen("t.", "l[].", 1))
    );
}
