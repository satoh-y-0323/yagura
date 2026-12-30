//! The relay contract: every frame between a window's relay and the daemon.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use yagura_protocol::relay::RelayFrame;

use super::Measured;
use super::samples::{Samples, sampled, samples};
use super::shape::read_as;

/// The `type` of each frame, and samples of it.
fn frames() -> [(&'static str, Samples<RelayFrame>); 7] {
    [
        (
            "relay_hello",
            sampled!(RelayFrame::Hello {
                contract,
                window_id,
                token,
                resume,
                declaration
            }),
        ),
        (
            "relay_welcome",
            sampled!(RelayFrame::Welcome { contract, tools }),
        ),
        (
            "relay_refused",
            sampled!(RelayFrame::Refused {
                kind,
                contracts,
                reason
            }),
        ),
        ("relay_in", sampled!(RelayFrame::In { line, seq })),
        (
            "relay_out",
            sampled!(RelayFrame::Out { line, seq, receipt }),
        ),
        ("relay_done", sampled!(RelayFrame::Done { seq })),
        ("relay_dropped", sampled!(RelayFrame::Dropped { seq })),
    ]
}

/// The contract as this build speaks it, each frame under its `type`.
pub fn contract() -> Measured {
    let mut measured = Measured::default();
    for (name, frames) in frames() {
        measured.refuse(name, &frames.refusals);
        let bodies: Vec<Value> = frames.values.iter().map(|frame| json!(frame)).collect();
        measured.add_frame(name, &bodies, &bodies, &read_as::<RelayFrame>);
    }
    measured
}

#[test]
fn every_frame_the_reader_knows_is_measured() {
    // serde names every type it knows when it refuses another one.
    let refusal = read_as::<RelayFrame>(&json!({ "type": "?" })).unwrap_err();
    let known: BTreeSet<String> = refusal
        .split('`')
        .filter(|word| word.starts_with("relay_"))
        .map(str::to_string)
        .collect();
    assert_eq!(
        contract().contract.into_keys().collect::<BTreeSet<_>>(),
        known
    );
}
