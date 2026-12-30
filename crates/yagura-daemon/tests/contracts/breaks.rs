//! What breaks a contract: the rules a new shape is held against the old one
//! by, and the records that accept a break on purpose.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::shape::Shape;

/// One tool, frame or record of a contract.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// What it takes: a tool's arguments, a frame as its reader decodes it.
    /// `None` when it could not be measured.
    pub input: Option<Shape>,
    /// What it gives: a tool's reply, a frame as its writer encodes it.
    /// `None` when it could not be measured.
    pub output: Option<Shape>,
}

/// The tools, or the frames and records, of one contract by name.
pub type Contract = BTreeMap<String, Entry>;

/// The contracts, spelled as their baseline files and records name them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ContractName {
    McpTools,
    Holder,
    Relay,
}

/// One way a contract no longer keeps what it promised.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Break {
    /// The tool, frame or record.
    pub name: String,
    /// The place in it, led by `input` or `output`; empty for all of it.
    pub field: String,
    pub change: String,
}

/// A break made on purpose, as `accepted-breaks.json` records it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Accepted {
    pub contract: ContractName,
    pub name: String,
    #[serde(default)]
    pub field: String,
    pub change: String,
    pub reason: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    /// Everything taken before must still be taken.
    Input,
    /// Everything given before must still be given, and nothing of a type
    /// not given before.
    Output,
}

/// Every break between `old` and `new`, in the order of their names.
pub fn breaks(old: &Contract, new: &Contract) -> Vec<Break> {
    let mut found = Vec::new();
    for (name, old) in old {
        let mut report = |field: &str, change: String| {
            found.push(Break {
                name: name.clone(),
                field: field.to_string(),
                change,
            });
        };
        let Some(new) = new.get(name) else {
            report("", "removed".to_string());
            continue;
        };
        if let (Some(old), Some(new)) = (&old.input, &new.input) {
            compare(Side::Input, old, new, "input", &mut report);
        }
        if let (Some(old), Some(output)) = (&old.output, &new.output) {
            // The limits of what a frame gives are measured on its reader.
            let unlimited = new.input.is_none().then(|| old.without_limits());
            let old = unlimited.as_ref().unwrap_or(old);
            compare(Side::Output, old, output, "output", &mut report);
        }
    }
    found
}

fn compare(side: Side, old: &Shape, new: &Shape, at: &str, report: &mut dyn FnMut(&str, String)) {
    if types_break(side, old, new) {
        report(
            at,
            format!("type changed from {} to {}", types(old), types(new)),
        );
    }
    if old.has("string") && new.has("string") {
        match (&old.words, &new.words) {
            (Some(old), Some(new)) => {
                for word in old.difference(new) {
                    report(at, format!("value {word:?} removed"));
                }
            }
            (None, Some(new)) if side == Side::Input => {
                let words: Vec<&str> = new.iter().map(String::as_str).collect();
                report(at, format!("limited to the values {}", words.join(", ")));
            }
            _ => {}
        }
    }
    let keywords: BTreeSet<&String> = old.limits.keys().chain(new.limits.keys()).collect();
    for keyword in keywords {
        let (old, new) = (old.limits.get(keyword), new.limits.get(keyword));
        let (from, to) = match side {
            Side::Input => (old, new),
            Side::Output => (new, old),
        };
        if tightens(keyword, from, to) {
            let show =
                |limit: Option<&Value>| limit.map_or_else(|| "none".to_string(), Value::to_string);
            report(
                at,
                format!("{keyword} changed from {} to {}", show(old), show(new)),
            );
        }
    }
    if old.has("object") && new.has("object") {
        for (name, old_property) in &old.properties {
            let at = format!("{at}.{name}");
            let Some(new_property) = new.properties.get(name) else {
                report(&at, "removed".to_string());
                continue;
            };
            let (was, is) = (old.required.contains(name), new.required.contains(name));
            if side == Side::Input && is && !was {
                report(&at, "now required".to_string());
            }
            if side == Side::Output && was && !is {
                report(&at, "no longer always there".to_string());
            }
            compare(side, old_property, new_property, &at, report);
        }
        for name in &new.required {
            if side == Side::Input && !old.properties.contains_key(name) {
                report(&format!("{at}.{name}"), "added as required".to_string());
            }
        }
    }
    if old.has("array") && new.has("array") {
        let any = Shape::default();
        compare(
            side,
            old.items.as_deref().unwrap_or(&any),
            new.items.as_deref().unwrap_or(&any),
            &format!("{at}[]"),
            report,
        );
    }
}

/// Whether the types of `new` break what `old` promised. A shape without a
/// type is of any type.
fn types_break(side: Side, old: &Shape, new: &Shape) -> bool {
    let within = |inner: &Shape, outer: &Shape| {
        outer.types.is_empty()
            || (!inner.types.is_empty()
                && inner
                    .types
                    .iter()
                    .all(|kind| outer.has(kind) || (kind == "integer" && outer.has("number"))))
    };
    match side {
        Side::Input => !within(old, new),
        // A value that no longer comes in one of its types is gone, except
        // that no longer being null takes nothing from a reader.
        Side::Output => {
            !within(new, old)
                || old
                    .types
                    .iter()
                    .any(|kind| kind != "null" && !new.has(kind) && !new.types.is_empty())
        }
    }
}

fn types(shape: &Shape) -> String {
    if shape.types.is_empty() {
        return "any".to_string();
    }
    let types: Vec<&str> = shape.types.iter().map(String::as_str).collect();
    types.join(" or ")
}

/// Whether going from the limit `from` to `to` refuses a value that was
/// taken. A keyword whose values have no order this knows does when changed.
fn tightens(keyword: &str, from: Option<&Value>, to: Option<&Value>) -> bool {
    let number = |value: &Value| {
        value
            .as_i64()
            .map(i128::from)
            .or_else(|| value.as_u64().map(i128::from))
    };
    match (from, to) {
        (_, None) => false,
        (None, Some(_)) => true,
        (Some(from), Some(to)) => match (number(from), number(to)) {
            (Some(from), Some(to)) if keyword.starts_with("max") => to < from,
            (Some(from), Some(to)) if keyword.starts_with("min") => to > from,
            _ => from != to,
        },
    }
}

/// What is wrong with `new` as the successor of `old`, one text for each
/// problem: a break no record of `accepted` accepts, and a record that is no
/// break, is there twice or gives no reason.
pub fn problems(
    contract: ContractName,
    old: &Contract,
    new: &Contract,
    accepted: &[Accepted],
) -> Vec<String> {
    let accepted: Vec<&Accepted> = accepted
        .iter()
        .filter(|record| record.contract == contract)
        .collect();
    let accepts = |record: &Accepted, found: &Break| {
        (&record.name, &record.field, &record.change) == (&found.name, &found.field, &found.change)
    };
    // "send_chat input.text: removed", or "send_chat: removed" for all of it.
    let label = |name: &str, field: &str, change: &str| {
        let place = format!("{name} {field}");
        format!("{}: {change}", place.trim_end())
    };
    let found = breaks(old, new);
    let mut problems = Vec::new();
    for found in &found {
        if accepted.iter().any(|record| accepts(record, found)) {
            continue;
        }
        let record = json!({
            "contract": contract,
            "name": found.name,
            "field": found.field,
            "change": found.change,
            "reason": "",
        });
        problems.push(format!(
            "{}\n    to accept it, record {record} with the reason",
            label(&found.name, &found.field, &found.change)
        ));
    }
    for (at, record) in accepted.iter().enumerate() {
        let label = label(&record.name, &record.field, &record.change);
        let is_same = |other: &&Accepted| {
            (&other.name, &other.field, &other.change)
                == (&record.name, &record.field, &record.change)
        };
        if accepted[..at].iter().any(is_same) {
            problems.push(format!(
                "{label}\n    is recorded as accepted more than once: keep one record"
            ));
            continue;
        }
        if !found.iter().any(|found| accepts(record, found)) {
            problems.push(format!(
                "{label}\n    is recorded as accepted, but is not a change from the baseline: \
                 remove or correct the record"
            ));
        }
        if record.reason.trim().is_empty() {
            problems.push(format!(
                "{label}\n    is recorded as accepted without a reason"
            ));
        }
    }
    problems
}

mod tests {
    use serde_json::{Value, json};

    use super::super::shape::Shape;
    use super::{Accepted, Contract, ContractName, Entry, breaks, problems};

    fn contract(name: &str, input: &Value, output: &Value) -> Contract {
        Contract::from([(
            name.to_string(),
            Entry {
                input: Some(Shape::from_schema(input)),
                output: Some(Shape::from_schema(output)),
            },
        )])
    }

    /// A tool that takes one of each kind of argument and gives one of each
    /// kind of item.
    fn tool() -> (Value, Value) {
        let input = json!({
            "type": "object",
            "properties": {
                "text": { "type": "string", "description": "What to say." },
                "count": { "type": "integer", "maximum": 65535 },
                "mode": { "type": "string", "enum": ["fast", "slow"] },
                "tasks": { "type": "array", "items": {
                    "type": "object",
                    "properties": { "id": { "type": "string" }, "note": { "type": "string" } },
                    "required": ["id"],
                } },
            },
            "required": ["text"],
        });
        let output = json!({
            "type": "object",
            "properties": {
                "id": { "type": "string" },
                "state": { "type": "string", "enum": ["done", "queued"] },
                "code": { "type": ["integer", "null"] },
                "rows": { "type": "array", "items": {
                    "type": "object",
                    "properties": { "name": { "type": "string" } },
                    "required": ["name"],
                } },
            },
            "required": ["code", "id", "rows", "state"],
        });
        (input, output)
    }

    /// The breaks from [`tool`] to what `change` makes of it, as text.
    fn found(change: impl FnOnce(&mut Value, &mut Value)) -> Vec<String> {
        let (input, output) = tool();
        let old = contract("say", &input, &output);
        let (mut input, mut output) = (input, output);
        change(&mut input, &mut output);
        breaks(&old, &contract("say", &input, &output))
            .iter()
            .map(|found| format!("{} {}: {}", found.name, found.field, found.change))
            .collect()
    }

    fn remove(schema: &mut Value, pointer: &str, name: &str) {
        let place = schema.pointer_mut(pointer).unwrap();
        if let Some(names) = place["required"].as_array_mut() {
            names.retain(|required| required != name);
        }
        place["properties"].as_object_mut().unwrap().remove(name);
    }

    #[test]
    fn a_removed_argument_is_found() {
        assert_eq!(
            found(|input, _| remove(input, "", "count")),
            ["say input.count: removed"]
        );
        assert_eq!(
            found(|input, _| remove(input, "/properties/tasks/items", "note")),
            ["say input.tasks[].note: removed"]
        );
    }

    #[test]
    fn a_required_argument_that_was_not_there_or_was_optional_is_found() {
        assert_eq!(
            found(|input, _| {
                input["properties"]["to"] = json!({ "type": "string" });
                input["required"] = json!(["count", "text", "to"]);
            }),
            [
                "say input.count: now required",
                "say input.to: added as required",
            ]
        );
    }

    #[test]
    fn a_narrower_argument_is_found() {
        assert_eq!(
            found(|input, _| {
                let properties = &mut input["properties"];
                properties["count"]["maximum"] = json!(255);
                properties["mode"]["enum"] = json!(["slow", "steady"]);
                properties["tasks"]["items"]["properties"]["id"]["type"] = json!("integer");
                properties["text"]["enum"] = json!(["hello"]);
                properties["tasks"]["items"]["properties"]["note"]["textLike"] = json!("/a");
                input["additionalProperties"] = json!(false);
            }),
            [
                "say input: additionalProperties changed from none to false",
                "say input.count: maximum changed from 65535 to 255",
                "say input.mode: value \"fast\" removed",
                "say input.tasks[].id: type changed from string to integer",
                "say input.tasks[].note: textLike changed from none to \"/a\"",
                "say input.text: limited to the values hello",
            ]
        );
    }

    #[test]
    fn a_reply_item_that_is_gone_or_of_another_type_is_found() {
        assert_eq!(
            found(|_, output| remove(output, "", "id")),
            ["say output.id: removed"]
        );
        assert_eq!(
            found(|_, output| {
                output["properties"]["rows"]["items"]["required"] = json!([]);
                output["properties"]["code"]["type"] = json!("string");
                output["properties"]["id"]["type"] = json!(["null", "string"]);
                output["properties"]["state"]["enum"] = json!(["finished", "queued"]);
            }),
            [
                "say output.code: type changed from integer or null to string",
                "say output.id: type changed from string to null or string",
                "say output.rows[].name: no longer always there",
                "say output.state: value \"done\" removed",
            ]
        );
    }

    #[test]
    fn additions_wider_arguments_and_other_words_are_no_break() {
        let (input, output) = tool();
        let old = contract("say", &input, &output);
        let (mut input, mut output) = (input, output);
        let properties = &mut input["properties"];
        properties["text"]["description"] = json!("Something else.");
        properties["count"]["maximum"] = json!(u32::MAX);
        properties["mode"]["enum"] = json!(["fast", "slow", "steady"]);
        properties["tasks"]["items"]["properties"]["more"] = json!({ "type": "string" });
        properties["added"] = json!({ "type": "integer", "minimum": 1, "default": 1 });
        // An optional argument may ask for a field of its own.
        properties["place"] = json!({
            "type": "object",
            "properties": { "x": { "type": "integer" } },
            "required": ["x"],
        });
        input["required"] = json!([]);
        output["properties"]["added"] = json!({ "type": "string" });
        output["properties"]["state"]["enum"] = json!(["done", "held", "queued"]);
        output["properties"]["code"]["type"] = json!("integer");
        let mut new = contract("say", &input, &output);
        new.extend(contract("another_tool", &input, &output));
        assert_eq!(breaks(&old, &new), []);
    }

    #[test]
    fn a_removed_tool_is_found() {
        let (input, output) = tool();
        let old = contract("say", &input, &output);
        let new = contract("tell", &input, &output);
        assert_eq!(
            problems(ContractName::McpTools, &old, &new, &[]),
            ["say: removed\n    to accept it, record \
              {\"change\":\"removed\",\"contract\":\"mcp-tools\",\"field\":\"\",\"name\":\"say\",\
              \"reason\":\"\"} with the reason"]
        );
    }

    /// A holder's frame, whose reader and writer both lose a field.
    fn resized(fields: &[&str]) -> Contract {
        let properties: serde_json::Map<String, Value> = fields
            .iter()
            .map(|field| ((*field).to_string(), json!({ "type": "integer" })))
            .collect();
        let frame = json!({
            "type": "object",
            "properties": { "body": {
                "type": "object", "properties": properties, "required": fields,
            } },
            "required": ["body"],
        });
        contract("Resized", &frame, &frame)
    }

    fn record(contract: &str, field: &str, reason: &str) -> Accepted {
        serde_json::from_value(json!({
            "contract": contract,
            "name": "Resized",
            "field": field,
            "change": "removed",
            "reason": reason,
        }))
        .unwrap()
    }

    #[test]
    fn a_removed_field_of_a_holder_frame_is_found_and_passes_only_when_recorded() {
        let (old, new) = (resized(&["cols", "rows"]), resized(&["cols"]));
        let labels = |accepted: &[Accepted], new: &Contract| -> Vec<String> {
            problems(ContractName::Holder, &old, new, accepted)
                .iter()
                .map(|problem| problem.lines().next().unwrap().to_string())
                .collect()
        };
        let removed = [
            "Resized input.body.rows: removed",
            "Resized output.body.rows: removed",
        ];
        assert_eq!(labels(&[], &new), removed);

        let read = record("holder", "input.body.rows", "The rows never change.");
        let written = record("holder", "output.body.rows", "The rows never change.");
        assert_eq!(labels(&[read.clone(), written.clone()], &new), [""; 0]);
        assert_eq!(labels(std::slice::from_ref(&read), &new), removed[1..]);

        // The record of another contract accepts nothing here.
        let elsewhere = record("relay", "output.body.rows", "The rows never change.");
        assert_eq!(labels(&[read.clone(), elsewhere], &new), removed[1..]);

        // A break recorded twice.
        let twice = [read.clone(), written.clone(), read.clone()];
        assert_eq!(labels(&twice, &new), removed[..1]);

        // Records of a break that is not there any more, and one without a reason.
        assert_eq!(labels(&[read.clone(), written], &old), removed);
        let unexplained = record("holder", "output.body.rows", " ");
        assert_eq!(labels(&[read, unexplained], &new), removed[1..]);
    }
}
