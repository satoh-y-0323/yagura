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

use super::Measured;
use super::breaks::Entry;
use super::samples::{FREE, Sampler, Samples, TEXTS, sampled, samples};
use super::shape::{Shape, TEXT_LIKE, read_as};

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
    /// The arguments its function reads; `None` when none could be sampled.
    arguments: Option<Shape>,
    /// What of the arguments could not be sampled, or was refused.
    refusals: Vec<String>,
    /// Samples of the reply its function turns into the tool's.
    replies: Samples<DaemonMessage>,
}

/// A tool whose function reads its arguments as `A`.
fn tool<A: DeserializeOwned, F: Future>(
    name: &'static str,
    _function: impl Fn(&'static PlayedDaemon, A) -> F,
    replies: Samples<DaemonMessage>,
) -> Tool {
    let read = samples(|s| Ok(s.make_with_json::<A>("arguments")?.1));
    let (arguments, mut refusals) = Shape::read(&read.values, &read_as::<A>);
    refusals.extend(read.refusals);
    Tool {
        name,
        arguments,
        refusals,
        replies,
    }
}

/// A tool whose function takes no arguments.
fn bare_tool(name: &'static str, replies: Samples<DaemonMessage>) -> Tool {
    Tool {
        name,
        arguments: Some(Shape::written([&json!({})])),
        refusals: Vec::new(),
        replies,
    }
}

/// Makes one state of a prompt file.
type MakePrompt<P> = fn(&Sampler) -> Result<P, String>;

/// [`samples`] of a reply for each state of the prompt file in it. The states
/// are tagged inside their own object, which a sample cannot be made of.
fn for_each_prompt<P>(
    prompts: &[MakePrompt<P>],
    reply: impl Fn(&Sampler, P) -> Result<DaemonMessage, String>,
) -> Samples<DaemonMessage> {
    let mut replies = Samples {
        values: Vec::new(),
        refusals: Vec::new(),
    };
    for prompt in prompts {
        let more = samples(|s| reply(s, prompt(s)?));
        replies.values.extend(more.values);
        replies.refusals.extend(more.refusals);
    }
    replies
}

fn tools() -> Vec<Tool> {
    let plan = || sampled!(DaemonMessage::PlanDetail { plan });
    let chat_posted = || {
        sampled!(DaemonMessage::ChatPosted {
            room_id,
            seq,
            targets,
            user,
            unresolved,
            halted
        })
    };
    let role_list = for_each_prompt(
        &[
            |_| Ok(RolePromptSummary::Absent),
            |s| {
                Ok(RolePromptSummary::Present {
                    bytes: s.make("bytes")?,
                })
            },
            |_| Ok(RolePromptSummary::Waiting),
            |s| {
                Ok(RolePromptSummary::Unreadable {
                    reason: s.make("reason")?,
                })
            },
        ],
        |s, prompt| {
            let role = s.make("role")?;
            Ok(DaemonMessage::RoleList {
                roles: vec![RoleListEntry { role, prompt }],
                default_role: s.make("default_role")?,
            })
        },
    );
    // An unreadable prompt is an error of the tool, not a reply.
    let role_detail = for_each_prompt(
        &[
            |_| Ok(RolePromptDetail::Absent),
            |s| {
                Ok(RolePromptDetail::Present {
                    text: s.make("text")?,
                })
            },
        ],
        |s, prompt| {
            Ok(DaemonMessage::RoleDetail {
                role: s.make("role")?,
                prompt,
                moved_aside: s.make("moved_aside")?,
            })
        },
    );

    vec![
        bare_tool(
            "list_windows",
            sampled!(DaemonMessage::WindowList { windows }),
        ),
        tool(
            "get_window_status",
            get_window_status,
            sampled!(DaemonMessage::WindowStatus {
                window_id,
                status,
                since_ms,
                last_output_summary,
                exit_code,
                unknown_reason,
                detection_warning,
                mcp_connected,
                queued_count,
                queued_ids
            }),
        ),
        tool(
            "send_message",
            send_message,
            sampled!(DaemonMessage::TextSent {
                window_id,
                id,
                state,
                note
            }),
        ),
        tool(
            "withdraw_message",
            withdraw_message,
            sampled!(DaemonMessage::MessageWithdrawn { id, outcome }),
        ),
        tool(
            "open_window",
            open_window,
            sampled!(DaemonMessage::WindowOpened {
                window_id,
                detection_warning,
                name
            }),
        ),
        tool(
            "interrupt_window",
            interrupt_window,
            sampled!(DaemonMessage::WindowInterrupted { window_id, outcome }),
        ),
        tool(
            "close_window",
            close_window,
            sampled!(DaemonMessage::WindowClosed { window_id }),
        ),
        tool(
            "wait_for_status",
            wait_for_status,
            sampled!(DaemonMessage::WaitResult {
                window_id,
                outcome,
                status
            }),
        ),
        tool(
            "read_output",
            read_output,
            sampled!(DaemonMessage::WindowOutput {
                window_id,
                text,
                truncated
            }),
        ),
        bare_tool(
            "list_detections",
            sampled!(DaemonMessage::DetectionList {
                names,
                bundled_names,
                directory_names,
                warning
            }),
        ),
        bare_tool(
            "list_profiles",
            samples(|s| {
                let mut profiles: Vec<ProfileInfo> = s.make("profiles")?;
                for profile in &mut profiles {
                    // The tool leaves a disabled profile out.
                    profile.enabled = true;
                }
                Ok(DaemonMessage::ProfileList {
                    profiles,
                    warnings: s.make("warnings")?,
                })
            }),
        ),
        tool(
            "send_handoff",
            send_handoff,
            sampled!(DaemonMessage::HandoffSent {
                window_id,
                opened,
                id,
                state,
                note,
                name
            }),
        ),
        tool("send_chat", send_chat, chat_posted()),
        tool("broadcast_chat", broadcast_chat, chat_posted()),
        tool(
            "read_chat",
            read_chat,
            sampled!(DaemonMessage::ChatMessages {
                room_id,
                messages,
                next_after_seq,
                halted,
                needs_user,
                roster
            }),
        ),
        tool("create_plan", create_plan, plan()),
        tool("update_plan", update_plan, plan()),
        tool("get_plan", get_plan, plan()),
        bare_tool("list_plans", sampled!(DaemonMessage::PlanList { plans })),
        tool(
            "delete_plan",
            delete_plan,
            sampled!(DaemonMessage::PlanDeleted { plan_id }),
        ),
        bare_tool("list_roles", role_list),
        tool("get_role", get_role, role_detail),
        tool(
            "open_task_window",
            open_task_window,
            sampled!(DaemonMessage::TaskWindowOpened {
                plan_id,
                task_id,
                window_id,
                name,
                assignment
            }),
        ),
        tool(
            "send_report",
            send_report,
            sampled!(DaemonMessage::ReportSent {
                delivered_to,
                task,
                state,
                note
            }),
        ),
        tool(
            "wait_for_report",
            wait_for_report,
            sampled!(DaemonMessage::Reports {
                reports,
                awaiting,
                window_events
            }),
        ),
        tool(
            "write_attachment",
            write_attachment,
            sampled!(DaemonMessage::AttachmentWritten {
                attachment_id,
                total_bytes
            }),
        ),
        tool(
            "read_attachment",
            read_attachment,
            sampled!(DaemonMessage::AttachmentRead {
                offset,
                next_offset,
                total_bytes,
                text
            }),
        ),
        tool(
            "delete_attachment",
            delete_attachment,
            sampled!(DaemonMessage::AttachmentDeleted { attachment_id }),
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

    /// Whether the tool takes one of `calls` with `value` at `place`, a
    /// pointer of [`Shape::string_places`].
    async fn takes_at(&mut self, tool: &str, calls: &[Value], place: &str, value: &str) -> bool {
        for call in calls {
            let mut call = call.clone();
            put(&mut call, place, json!(value));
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

/// Puts `value` at `place` of `call`, a pointer of [`Shape::string_places`],
/// making what is not there on the way to it.
fn put(call: &mut Value, place: &str, value: Value) {
    let mut at = call;
    for step in place.split('/').skip(1) {
        if step == "0" {
            if at.get(0).is_none() {
                *at = json!([null]);
            }
            at = &mut at[0];
        } else {
            at = &mut at[step];
        }
    }
    *at = value;
}

/// `place`, a pointer of [`Shape::string_places`], as the breaks spell it.
fn shown(place: &str) -> String {
    place.replace("/0", "[]").replace('/', ".")
}

fn calls_of(tool: &str) -> Vec<Value> {
    accepted_calls()
        .into_iter()
        .filter(|(name, _)| *name == tool)
        .map(|(_, arguments)| arguments)
        .collect()
}

/// Every word of the types a tool reads out of a string argument itself.
fn argument_words() -> BTreeSet<String> {
    let words = samples(|s| {
        Ok([
            json!(s.make::<WindowStatus>("status")?),
            json!(s.make::<ReportOutcome>("outcome")?),
        ])
    });
    assert_eq!(words.refusals, [""; 0]);
    let words = words.values.iter().flatten().filter_map(Value::as_str);
    words.map(str::to_string).collect()
}

/// The contract as this build keeps it. A tool's input is its `inputSchema`,
/// with what the schema does not say: what the tool's argument type reads (the
/// range of a number, a null for what may be left out, whether another field
/// is refused), and the words, or the text it must be like, of a string at any
/// depth that is not taken as any.
pub async fn contract() -> Measured {
    let mut server = Server::start().await;
    let mut measured = Measured::default();
    let known_words = argument_words();
    let schemas = server.listing().await;
    let mut tools = tools();
    for (name, mut input) in schemas {
        let Some(place) = tools.iter().position(|tool| tool.name == name) else {
            measured.unmeasured.push(not_measured(&name));
            let (input, output) = (Some(input), None);
            measured.contract.insert(name, Entry { input, output });
            continue;
        };
        let tool = tools.swap_remove(place);
        measured.refuse(&name, &tool.refusals);
        measured.refuse(&name, &tool.replies.refusals);
        let arguments = tool.arguments.unwrap_or_default();
        input.limit_as(&arguments);
        input.null_as(&arguments);

        let mut calls = Vec::new();
        for call in calls_of(&name) {
            if server.takes(&name, call.clone()).await {
                calls.push(call);
            }
        }
        if calls.is_empty() {
            measured.unmeasured.push(format!(
                "{name} takes none of its calls in accepted_calls of mcp_tools.rs: correct them"
            ));
        }
        for place in input.string_places() {
            let at = shown(&place);
            let read = arguments.at(&place).and_then(|shape| shape.words.clone());
            let shape = input.at_mut(&place).unwrap();
            // What the type refuses is known without a call that is taken.
            let listed = shape.words.clone().or(read.clone());
            shape.words.clone_from(&listed);
            if calls.is_empty() {
                continue;
            }
            let mut like = None;
            for text in TEXTS {
                if like.is_none() && server.takes_at(&name, &calls, &place, text).await {
                    like = Some(text);
                }
            }
            if let Some(like) = like {
                if like != FREE {
                    shape.limits.insert(TEXT_LIKE.to_string(), json!(like));
                }
                continue;
            }
            let mut taken = BTreeSet::new();
            for word in known_words.iter().chain(read.iter().flatten()) {
                if server.takes_at(&name, &calls, &place, word).await {
                    taken.insert(word.clone());
                }
            }
            if taken.is_empty() {
                measured.unmeasured.push(format!(
                    "{name}{at} is refused: add a text it takes to TEXTS of samples.rs, the type \
                     of its words to argument_words of mcp_tools.rs, or a call that may hold it \
                     to accepted_calls there"
                ));
                continue;
            }
            if let Some(listed) = listed.filter(|listed| *listed != taken) {
                measured.unmeasured.push(format!(
                    "{name}{at}: {listed:?} are its values, the code takes {taken:?}"
                ));
            }
            shape.words = Some(taken);
        }

        let mut replies = Vec::new();
        for (reply, call) in tool
            .replies
            .values
            .iter()
            .zip(calls.first().into_iter().cycle())
        {
            for requester in [
                RequesterIdentity::External,
                RequesterIdentity::Window(FREE.to_string()),
                RequesterIdentity::Refused(FREE.to_string()),
            ] {
                server.daemon.answer_with(reply, requester);
                match server.reply(&name, call).await {
                    Ok(reply) => replies.push(reply),
                    Err(refusal) => {
                        measured
                            .unmeasured
                            .push(format!("{name} refuses a sample reply: {refusal}"));
                    }
                }
            }
        }
        let output = (!replies.is_empty()).then(|| Shape::written(&replies));
        let input = Some(input);
        measured.contract.insert(name, Entry { input, output });
    }
    for tool in tools {
        measured.unmeasured.push(format!(
            "{} is not listed by the server: take it out of tools() in mcp_tools.rs",
            tool.name
        ));
    }
    measured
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
    if let Some(words) = reads.words.as_ref().filter(|_| says.words != reads.words) {
        let says = says.words.as_ref();
        let says = says.map_or_else(|| "any string".to_string(), |says| format!("{says:?}"));
        found.push(format!(
            "{at}: the schema says {says}, the code reads {words:?}"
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
        let Some(mut reads) = tool.arguments.clone() else {
            found.extend(tool.refusals.iter().map(|why| format!("{name}: {why}")));
            continue;
        };
        // The top level of an argument type is all options, so that the tool
        // answers a missing argument itself.
        let names = reads.properties.keys().cloned().collect();
        reads.required = needed(&mut server, name, names).await;
        for (_, argument) in REFUSED_ARGUMENTS.iter().filter(|(tool, _)| tool == name) {
            assert!(reads.properties.remove(*argument).is_some());
            if !server
                .takes_at(name, &calls_of(name), &format!("/{argument}"), FREE)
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
        json!({ "same": text, "typed": text, "unread": text, "must": text, "word": text }),
        json!(["must"]),
    );
    let reads = schema(
        json!({
            "same": { "type": ["null", "string"] }, "typed": count, "unsaid": text, "must": text,
            "word": { "type": "string", "enum": ["high", "low"] },
        }),
        json!(["same"]),
    );
    let expected = [
        "t.typed: the schema says {\"string\"}, the code reads {\"integer\"}",
        "t.unread: in the schema, not read by the code",
        "t.word: the schema says any string, the code reads {\"high\", \"low\"}",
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
