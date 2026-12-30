#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! The contracts with a peer of another version: the MCP tools, the wire and
//! the records of a window's holder, and the frames of a window's relay.
//!
//! `baseline/` holds the shape each of them had at the last release. The shape
//! of this build is measured by running it -- a tool is called with sample
//! replies of the daemon, a frame is encoded and decoded -- and held against
//! the baseline: what was taken must still be taken (`input`), and what was
//! given must still be given in the same type (`output`). What is only added
//! passes. A break made on purpose passes with a record in
//! `accepted-breaks.json`. `docs/building.md` says how to write one and when
//! to renew the baseline.
//!
//! # What this does not watch
//!
//! - What a field means, or a value a tool refuses for a rule its schema and
//!   its argument type do not state.
//! - A frame, or a value of a field, that an older peer does not know. Adding
//!   one passes here, but such a peer refuses it: it is sent only to a peer
//!   that knows it.
//! - The IPC between the GUI and the daemon, which are always of one version
//!   (`wire_inventory.rs` of `yagura-protocol`).

mod breaks;
mod holder;
mod mcp_tools;
mod relay;
mod samples;
mod shape;

use std::path::PathBuf;

use serde_json::{Map, Value, json};

use breaks::{Accepted, Contract, ContractName, Entry, problems};
use shape::Shape;

fn file(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/contracts")
        .join(name)
}

fn baseline_file(contract: ContractName) -> PathBuf {
    let name = json!(contract);
    file(&format!("baseline/{}.json", name.as_str().unwrap()))
}

fn accepted_file() -> PathBuf {
    file("accepted-breaks.json")
}

fn read_json<T: serde::de::DeserializeOwned>(path: &PathBuf) -> T {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("{} cannot be read: {err}", path.display()));
    serde_json::from_str(&text)
        .unwrap_or_else(|err| panic!("{} cannot be read: {err}", path.display()))
}

fn baseline(contract: ContractName) -> Contract {
    let entries: Map<String, Value> = read_json(&baseline_file(contract));
    entries
        .into_iter()
        .map(|(name, entry)| {
            let entry = Entry {
                input: Shape::from_schema(&entry["input"]),
                output: Some(Shape::from_schema(&entry["output"])),
            };
            (name, entry)
        })
        .collect()
}

/// The places of `contract` no sample holds a value at.
fn unsampled(contract: &Contract) -> Vec<String> {
    let outputs = contract
        .iter()
        .filter_map(|(name, entry)| Some((name, entry.output.as_ref()?)));
    outputs
        .flat_map(|(name, output)| output.unknown_places(name))
        .map(|place| format!("{place} has no value in any sample: add one"))
        .collect()
}

/// Fails with every break of `contract` between its baseline and `current`,
/// and with what of `current` was `unmeasured`.
fn assert_kept(contract: ContractName, current: &Contract, unmeasured: Vec<String>) {
    let accepted: Vec<Accepted> = read_json(&accepted_file());
    let mut problems = problems(contract, &baseline(contract), current, &accepted);
    problems.extend(unmeasured);
    problems.extend(unsampled(current));
    assert!(
        problems.is_empty(),
        "{contract:?} is a contract with peers of other versions (see \"Changing a Contract\" in \
         docs/building.md):\n\n{}\n",
        problems.join("\n")
    );
}

#[tokio::test]
async fn the_mcp_tools_take_and_give_what_they_did_at_the_last_release() {
    let (current, unmeasured) = mcp_tools::contract().await;
    assert_kept(ContractName::McpTools, &current, unmeasured);
}

#[test]
fn the_holder_wire_and_records_carry_what_they_did_at_the_last_release() {
    assert_kept(ContractName::Holder, &holder::contract(), Vec::new());
}

#[test]
fn the_relay_frames_carry_what_they_did_at_the_last_release() {
    assert_kept(ContractName::Relay, &relay::contract(), Vec::new());
}

#[tokio::test]
#[ignore = "a tool, not a test: run with CONTRACT_BASELINE_WRITE=1 to renew the baseline"]
async fn write_baseline() {
    assert_eq!(
        std::env::var("CONTRACT_BASELINE_WRITE").as_deref(),
        Ok("1"),
        "set CONTRACT_BASELINE_WRITE=1 to renew the baseline"
    );
    let (tools, unmeasured) = mcp_tools::contract().await;
    assert_eq!(unmeasured, [""; 0], "the baseline must hold all of it");
    let write = |path: PathBuf, value: &Value| {
        let text = serde_json::to_string_pretty(value).unwrap() + "\n";
        std::fs::write(&path, text).unwrap();
    };
    for (contract, entries) in [
        (ContractName::McpTools, tools),
        (ContractName::Holder, holder::contract()),
        (ContractName::Relay, relay::contract()),
    ] {
        assert_eq!(unsampled(&entries), [""; 0]);
        let entries: Map<String, Value> = entries
            .into_iter()
            .map(|(name, entry)| {
                let entry = json!({
                    "input": entry.input.to_schema(),
                    "output": entry.output.as_ref().map(Shape::to_schema),
                });
                (name, entry)
            })
            .collect();
        write(baseline_file(contract), &Value::Object(entries));
    }
    // A record says how this build differs from the baseline, which it no
    // longer does.
    write(accepted_file(), &json!([]));
}
