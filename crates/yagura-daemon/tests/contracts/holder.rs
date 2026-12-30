//! The holder contract: every frame between the daemon and a window's holder,
//! the record a holder keeps on disk (`HolderRecord`), and the launch record a
//! daemon hands a holder and a later daemon gets back (`LaunchRecord`).

use std::collections::BTreeSet;

use serde_json::{Value, json};

use yagura_daemon::launch_record_kept;
use yagura_protocol::holder::{
    HolderCodecError, HolderFrame, HolderRecord, decode_holder_frame, encode_holder_frame,
    encode_holder_record,
};

use super::breaks::{Contract, Entry};
use super::samples::{FREE, samples};
use super::shape::Shape;

/// The name of each frame in the baseline, and samples of it. The wire carries
/// a frame's number, not its name, so a name here stays when the Rust one
/// changes.
fn frames() -> Vec<(&'static str, Vec<HolderFrame>)> {
    vec![
        (
            "Hello",
            samples(|s| HolderFrame::Hello {
                protocol: s.make(),
                daemon_boot: s.make(),
            }),
        ),
        (
            "Terminate",
            samples(|s| HolderFrame::Terminate { tree: s.make() }),
        ),
        (
            "Exited",
            samples(|s| HolderFrame::Exited { code: s.make() }),
        ),
        ("Displaced", samples(|_| HolderFrame::Displaced)),
        (
            "VersionRejected",
            samples(|s| HolderFrame::VersionRejected { protocol: s.make() }),
        ),
        (
            "Welcome",
            samples(|s| HolderFrame::Welcome {
                protocol: s.make(),
                record: s.make(),
                cols: s.make(),
                rows: s.make(),
                exited: s.make(),
                child_pid: s.make(),
                child_start: s.make(),
            }),
        ),
        (
            "Write",
            vec![HolderFrame::Write {
                id: 0x0102_0304_0506_0708,
                bytes: vec![0xff],
            }],
        ),
        (
            "Written",
            samples(|s| HolderFrame::Written { id: s.make() }),
        ),
        (
            "WriteFailed",
            samples(|s| HolderFrame::WriteFailed {
                id: s.make(),
                reason: s.make(),
            }),
        ),
        (
            "Resize",
            samples(|s| HolderFrame::Resize {
                cols: s.make(),
                rows: s.make(),
            }),
        ),
        (
            "Resized",
            samples(|s| HolderFrame::Resized {
                cols: s.make(),
                rows: s.make(),
            }),
        ),
        (
            "ResizeFailed",
            samples(|s| HolderFrame::ResizeFailed {
                cols: s.make(),
                rows: s.make(),
                reason: s.make(),
            }),
        ),
        (
            "SpawnFailed",
            samples(|s| HolderFrame::SpawnFailed { reason: s.make() }),
        ),
        ("ScreenRows", samples(|s| HolderFrame::ScreenRows(s.make()))),
        ("ScreenPush", samples(|s| HolderFrame::ScreenPush(s.make()))),
        (
            "PushAck",
            samples(|s| HolderFrame::PushAck { number: s.make() }),
        ),
        ("ScreenResync", samples(|_| HolderFrame::ScreenResync)),
        ("Report", vec![HolderFrame::Report { bytes: vec![0xff] }]),
        (
            "SetPalette",
            samples(|s| HolderFrame::SetPalette { palette: s.make() }),
        ),
        (
            "SetViewFocus",
            samples(|s| HolderFrame::SetViewFocus { focused: s.make() }),
        ),
        (
            "Attach",
            samples(|s| HolderFrame::Attach {
                generation: s.make(),
            }),
        ),
        (
            "Detach",
            samples(|s| HolderFrame::Detach {
                generation: s.make(),
            }),
        ),
        (
            "ViewNote",
            samples(|s| HolderFrame::ViewNote {
                generation: s.make(),
                note: s.make(),
            }),
        ),
        (
            "ViewOp",
            samples(|s| HolderFrame::ViewOp {
                id: s.make(),
                op: s.make(),
            }),
        ),
        (
            "ViewOpDone",
            samples(|s| HolderFrame::ViewOpDone {
                id: s.make(),
                text: s.make(),
                moved: s.make(),
            }),
        ),
        (
            "ViewFrame",
            samples(|s| HolderFrame::ViewFrame {
                generation: s.make(),
                frame: s.make(),
            }),
        ),
        (
            "ReadTail",
            samples(|s| HolderFrame::ReadTail {
                id: s.make(),
                max_lines: s.make(),
                max_bytes: s.make(),
            }),
        ),
        (
            "Tail",
            samples(|s| HolderFrame::Tail {
                id: s.make(),
                text: s.make(),
                truncated: s.make(),
            }),
        ),
        ("Settle", samples(|s| HolderFrame::Settle { id: s.make() })),
        (
            "Settled",
            samples(|s| HolderFrame::Settled { id: s.make() }),
        ),
    ]
}

/// The type number and the body of an encoded frame.
fn split(encoded: &[u8]) -> (u16, &[u8]) {
    (u16::from_le_bytes([encoded[4], encoded[5]]), &encoded[6..])
}

fn decode(number: u16, body: &[u8]) -> Result<HolderFrame, HolderCodecError> {
    let len = u32::try_from(2 + body.len()).unwrap();
    let encoded = [&len.to_le_bytes()[..], &number.to_le_bytes(), body].concat();
    decode_holder_frame(&encoded).map(|frame| frame.expect("the frame is whole").0)
}

/// A frame as a JSON object: its `number` as a fixed text, and its `body`,
/// which is the bytes in hexadecimal for a frame that carries no JSON.
fn frame_entry(frames: &[HolderFrame]) -> Entry {
    let encoded: Vec<Vec<u8>> = frames.iter().map(encode_holder_frame).collect();
    let (number, _) = split(&encoded[0]);
    let whole = |body: Shape| {
        let mut shape = Shape::written([&json!({ "number": number.to_string(), "body": null })]);
        shape.properties.insert("body".to_string(), body);
        shape
    };
    if matches!(
        frames[0],
        HolderFrame::Write { .. } | HolderFrame::Report { .. }
    ) {
        let (_, body) = split(&encoded[0]);
        assert!(decode(number, body).is_ok_and(|read| read == frames[0]));
        let hex: String = body.iter().map(|byte| format!("{byte:02x}")).collect();
        let body = Shape::written([&json!(hex)]);
        return Entry {
            input: whole(body.clone()),
            output: Some(whole(body)),
        };
    }
    let bodies: Vec<Value> = encoded
        .iter()
        .map(|encoded| serde_json::from_slice(split(encoded).1).unwrap())
        .collect();
    let input = Shape::read(&bodies, &|body| {
        decode(number, body.to_string().as_bytes()).is_ok()
    });
    let mut output = Shape::written(&bodies);
    output.limit_as(&input);
    Entry {
        input: whole(input),
        output: Some(whole(output)),
    }
}

fn holder_record_entry() -> Entry {
    let written: Vec<Value> = samples(|s| s.make::<HolderRecord>())
        .iter()
        .map(|record| serde_json::from_slice(&encode_holder_record(record)).unwrap())
        .collect();
    let input = Shape::read(&written, &|record| {
        serde_json::from_value::<HolderRecord>(record.clone()).is_ok()
    });
    let mut output = Shape::written(&written);
    output.limit_as(&input);
    Entry {
        input,
        output: Some(output),
    }
}

/// Launch records that together hold every value of every field. The types
/// behind them are the daemon's own, so they are written out; a field added to
/// them without a value here is null in every record, which
/// [`Shape::unknown_places`] names.
fn launch_records() -> Vec<Value> {
    let full = json!({
        "window_id": FREE,
        "token": FREE,
        "window": {
            "name": FREE,
            "cwd": FREE,
            "vendor": FREE,
            "command": [FREE],
            "detection": FREE,
            "profile": FREE,
            "model": FREE,
            "effort": FREE,
            "layout_json": FREE,
            "session_id": FREE,
            "opener": FREE,
            "task_plan_id": FREE,
            "task_id": FREE,
            "role": FREE,
            "credentials": "env",
            "hooks": "injection",
            "facts": {
                "overlay": "made",
                "wake": { "write": FREE, "cli": FREE, "slot": { "base": FREE, "number": 1 } },
                "hook_timeouts": {
                    "default": 5,
                    "doors": { "context": 5, "take": 5, "wait": 5 },
                    "events": { FREE: 5 },
                },
            },
        },
    });
    let with = |pointer: &str, value: Value| {
        let mut record = full.clone();
        *record.pointer_mut(pointer).unwrap() = value;
        record
    };
    vec![
        json!({
            "window_id": FREE,
            "token": null,
            "window": {
                "name": FREE,
                "cwd": FREE,
                "command": [],
                "credentials": "launch",
                "facts": {},
            },
        }),
        with("/window/hooks", json!("unarranged")),
        with("/window/hooks", json!("registered_entries")),
        with("/window/hooks", json!("left_out")),
        with("/window/facts/overlay", json!("pending")),
        with("/window/facts/wake/slot", Value::Null),
        with("/window/facts/hook_timeouts", json!({ "default": 5 })),
        with(
            "/window/facts/hook_timeouts",
            json!({ "doors": { "context": 5 } }),
        ),
        full,
    ]
}

fn launch_record_entry() -> Entry {
    // Written by the daemon from what it read, so a field it no longer keeps
    // is in neither shape.
    let written: Vec<Value> = launch_records()
        .iter()
        .map(|record| {
            let kept = launch_record_kept(&record.to_string())
                .unwrap_or_else(|| panic!("the daemon refuses the launch record {record}"));
            serde_json::from_str(&kept).unwrap()
        })
        .collect();
    let input = Shape::read(&written, &|record| {
        launch_record_kept(&record.to_string()).is_some()
    });
    let mut output = Shape::written(&written);
    output.limit_as(&input);
    Entry {
        input,
        output: Some(output),
    }
}

/// The contract as this build speaks it.
pub fn contract() -> Contract {
    let mut contract: Contract = frames()
        .iter()
        .map(|(name, frames)| ((*name).to_string(), frame_entry(frames)))
        .collect();
    contract.insert("HolderRecord".to_string(), holder_record_entry());
    contract.insert("LaunchRecord".to_string(), launch_record_entry());
    contract
}

#[test]
fn every_frame_the_reader_knows_is_measured() {
    let measured: BTreeSet<u16> = frames()
        .iter()
        .map(|(_, frames)| split(&encode_holder_frame(&frames[0])).0)
        .collect();
    let known: BTreeSet<u16> = (0..=u16::MAX)
        .filter(|number| {
            !matches!(
                decode(*number, b"{}"),
                Err(HolderCodecError::UnknownType(_))
            )
        })
        .collect();
    assert_eq!(measured, known);
}
