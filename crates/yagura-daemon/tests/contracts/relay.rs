//! The relay contract: every frame between a window's relay and the daemon.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use yagura_protocol::relay::RelayFrame;

use super::breaks::{Contract, Entry};
use super::samples::samples;
use super::shape::Shape;

fn read(body: &Value) -> Result<RelayFrame, serde_json::Error> {
    serde_json::from_value(body.clone())
}

/// Samples of each frame.
fn frames() -> Vec<Vec<RelayFrame>> {
    vec![
        samples(|s| RelayFrame::Hello {
            contract: s.make(),
            window_id: s.make(),
            token: s.make(),
            resume: s.make(),
            declaration: s.make(),
        }),
        samples(|s| RelayFrame::Welcome {
            contract: s.make(),
            tools: s.make(),
        }),
        samples(|s| RelayFrame::Refused {
            kind: s.make(),
            contracts: s.make(),
            reason: s.make(),
        }),
        samples(|s| RelayFrame::In {
            line: s.make(),
            seq: s.make(),
        }),
        samples(|s| RelayFrame::Out {
            line: s.make(),
            seq: s.make(),
            receipt: s.make(),
        }),
        samples(|s| RelayFrame::Done { seq: s.make() }),
        samples(|s| RelayFrame::Dropped { seq: s.make() }),
    ]
}

/// The contract as this build speaks it, each frame under its `type`.
pub fn contract() -> Contract {
    frames()
        .iter()
        .map(|frames| {
            let bodies: Vec<Value> = frames.iter().map(|frame| json!(frame)).collect();
            let name = bodies[0]["type"].as_str().unwrap().to_string();
            let input = Shape::read(&bodies, &|body| read(body).is_ok());
            let mut output = Shape::written(&bodies);
            output.limit_as(&input);
            (
                name,
                Entry {
                    input,
                    output: Some(output),
                },
            )
        })
        .collect()
}

#[test]
fn every_frame_the_reader_knows_is_measured() {
    // serde names every type it knows when it refuses another one.
    let refusal = read(&json!({ "type": "?" })).unwrap_err().to_string();
    let known: BTreeSet<String> = refusal
        .split('`')
        .filter(|word| word.starts_with("relay_"))
        .map(str::to_string)
        .collect();
    assert_eq!(contract().into_keys().collect::<BTreeSet<_>>(), known);
}
