//! The holder contract: every frame between the daemon and a window's holder,
//! the record a holder keeps on disk (`HolderRecord`), and the launch record a
//! daemon hands a holder and a later daemon gets back (`LaunchRecord`).

use std::collections::BTreeSet;

use serde_json::{Value, json};

use yagura_daemon::ReadLaunchRecord;
use yagura_daemon::window::HooksRoute;
use yagura_protocol::holder::{
    HolderCodecError, HolderFrame, HolderRecord, decode_holder_frame, encode_holder_frame,
    encode_holder_record,
};

use super::Measured;
use super::samples::{FREE, Samples, sampled, samples};
use super::shape::read_as;

/// The one sample of a frame without fields, or whose body is raw bytes.
fn written_out(frame: HolderFrame) -> Samples<HolderFrame> {
    Samples {
        values: vec![frame],
        refusals: Vec::new(),
    }
}

/// The name of each frame in the baseline, and samples of it. The wire carries
/// a frame's number, not its name, so a name here stays when the Rust one
/// changes.
fn frames() -> Vec<(&'static str, Samples<HolderFrame>)> {
    vec![
        (
            "Hello",
            sampled!(HolderFrame::Hello {
                protocol,
                daemon_boot
            }),
        ),
        ("Terminate", sampled!(HolderFrame::Terminate { tree })),
        ("Exited", sampled!(HolderFrame::Exited { code })),
        ("Displaced", written_out(HolderFrame::Displaced)),
        (
            "VersionRejected",
            sampled!(HolderFrame::VersionRejected { protocol }),
        ),
        (
            "Welcome",
            sampled!(HolderFrame::Welcome {
                protocol,
                record,
                cols,
                rows,
                exited,
                child_pid,
                child_start
            }),
        ),
        (
            "Write",
            written_out(HolderFrame::Write {
                id: 0x0102_0304_0506_0708,
                bytes: vec![0xff],
            }),
        ),
        ("Written", sampled!(HolderFrame::Written { id })),
        (
            "WriteFailed",
            sampled!(HolderFrame::WriteFailed { id, reason }),
        ),
        ("Resize", sampled!(HolderFrame::Resize { cols, rows })),
        ("Resized", sampled!(HolderFrame::Resized { cols, rows })),
        (
            "ResizeFailed",
            sampled!(HolderFrame::ResizeFailed { cols, rows, reason }),
        ),
        ("SpawnFailed", sampled!(HolderFrame::SpawnFailed { reason })),
        (
            "ScreenRows",
            samples(|s| Ok(HolderFrame::ScreenRows(s.make("rows")?))),
        ),
        (
            "ScreenPush",
            samples(|s| Ok(HolderFrame::ScreenPush(s.make("push")?))),
        ),
        ("PushAck", sampled!(HolderFrame::PushAck { number })),
        ("ScreenResync", written_out(HolderFrame::ScreenResync)),
        (
            "Report",
            written_out(HolderFrame::Report { bytes: vec![0xff] }),
        ),
        ("SetPalette", sampled!(HolderFrame::SetPalette { palette })),
        (
            "SetViewFocus",
            sampled!(HolderFrame::SetViewFocus { focused }),
        ),
        ("Attach", sampled!(HolderFrame::Attach { generation })),
        ("Detach", sampled!(HolderFrame::Detach { generation })),
        (
            "ViewNote",
            sampled!(HolderFrame::ViewNote { generation, note }),
        ),
        ("ViewOp", sampled!(HolderFrame::ViewOp { id, op })),
        (
            "ViewOpDone",
            sampled!(HolderFrame::ViewOpDone { id, text, moved }),
        ),
        (
            "ViewFrame",
            sampled!(HolderFrame::ViewFrame { generation, frame }),
        ),
        (
            "ReadTail",
            sampled!(HolderFrame::ReadTail {
                id,
                max_lines,
                max_bytes
            }),
        ),
        (
            "Tail",
            sampled!(HolderFrame::Tail {
                id,
                text,
                truncated
            }),
        ),
        ("Settle", sampled!(HolderFrame::Settle { id })),
        ("Settled", sampled!(HolderFrame::Settled { id })),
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

/// An encoded frame as a JSON object: its `number` as a fixed text, and its
/// `body`, which is the bytes in hexadecimal for a frame that carries no JSON.
fn whole(encoded: &[u8]) -> Value {
    let (number, body) = split(encoded);
    let body = serde_json::from_slice(body).unwrap_or_else(|_| {
        let hex: String = body.iter().map(|byte| format!("{byte:02x}")).collect();
        json!(hex)
    });
    json!({ "number": number.to_string(), "body": body })
}

/// Reads what [`whole`] made of a frame.
fn read_whole(frame: &Value) -> Result<(), String> {
    let number = frame["number"]
        .as_str()
        .and_then(|number| number.parse().ok());
    let body = frame.get("body").filter(|body| !body.is_null());
    let (Some(number), Some(body)) = (number, body) else {
        return Err("a frame has a number and a body".to_string());
    };
    let hex = body.as_str().and_then(|hex| {
        (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok())
            .collect::<Option<Vec<u8>>>()
    });
    let body = hex.unwrap_or_else(|| body.to_string().into_bytes());
    decode(number, &body).map(drop).map_err(|err| {
        let source = std::error::Error::source(&err);
        let why = source.map_or_else(|| err.to_string(), ToString::to_string);
        // Where in the text it is depends on what else the frame holds.
        why.split(" at line ")
            .next()
            .unwrap_or_default()
            .to_string()
    })
}

/// Where a launch record keeps the hook times of its window.
const HOOK_TIMEOUTS: &str = "/window/facts/hook_timeouts";

/// Launch records made of the type a daemon reads them as, with the values of
/// the places that type leaves open: texts and a table that the daemon turns
/// into types of its own.
fn launch_records() -> Samples<Value> {
    let Samples {
        values: mut records,
        mut refusals,
    } = samples(|s| Ok(s.make_with_json::<ReadLaunchRecord>("record")?.1));
    // The text a sample has for a value of any kind is no table.
    for table in records
        .iter_mut()
        .filter_map(|record| record.pointer_mut(HOOK_TIMEOUTS))
        .filter(|table| **table == json!(FREE))
    {
        *table = Value::Null;
    }
    let mut open = vec![
        ("/window/credentials", json!("env")),
        ("/window/credentials", json!("launch")),
    ];
    let routes = samples(|s| s.make::<HooksRoute>("hooks"));
    refusals.extend(routes.refusals);
    for route in routes.values {
        open.push(("/window/hooks", json!(route)));
    }
    // One time each, so that a table refused for one of them hides no other.
    for table in [
        json!({ "default": 5 }),
        json!({ "doors": { "context": 5 } }),
        json!({ "doors": { "take": 5 } }),
        json!({ "doors": { "wait": 5 } }),
        json!({ "events": { FREE: 5 } }),
    ] {
        open.push((HOOK_TIMEOUTS, table));
    }
    for (place, value) in open {
        // None has the place once the daemon no longer reads it.
        let with_place = records
            .iter()
            .find(|record| record.pointer(place).is_some())
            .cloned();
        if let Some(mut record) = with_place {
            *record.pointer_mut(place).unwrap() = value;
            records.push(record);
        }
    }
    Samples {
        values: records,
        refusals,
    }
}

/// The launch record the daemon writes of what it read from `record`.
fn written_again(record: &Value) -> Result<Value, String> {
    let read: ReadLaunchRecord =
        serde_json::from_value(record.clone()).map_err(|err| err.to_string())?;
    serde_json::from_str(&read.written_again()).map_err(|err| err.to_string())
}

/// Reads a launch record as the daemon does. A table of hook times it cannot
/// use costs the window the table and not the record, so its loss is told
/// here.
fn read_launch_record(record: &Value) -> Result<(), String> {
    let written = written_again(record)?;
    let is_table = |record: &Value| record.pointer(HOOK_TIMEOUTS).is_some_and(Value::is_object);
    if is_table(record) && !is_table(&written) {
        return Err("the daemon drops a table of hook times".to_string());
    }
    Ok(())
}

/// The contract as this build speaks it.
pub fn contract() -> Measured {
    let mut measured = Measured::default();
    for (name, frames) in frames() {
        measured.refuse(name, &frames.refusals);
        let mut written = Vec::new();
        for frame in &frames.values {
            let encoded = encode_holder_frame(frame);
            let (number, body) = split(&encoded);
            if decode(number, body).is_ok_and(|read| read != *frame) {
                measured.refuse(name, &[format!("{frame:?} is read as another frame")]);
            }
            written.push(whole(&encoded));
        }
        measured.add_frame(name, &written, &written, &read_whole);
    }

    let records = samples(|s| s.make::<HolderRecord>("record"));
    measured.refuse("HolderRecord", &records.refusals);
    let written: Vec<Value> = records
        .values
        .iter()
        .map(|record| serde_json::from_slice(&encode_holder_record(record)).unwrap())
        .collect();
    let reader = read_as::<HolderRecord>;
    measured.add_frame("HolderRecord", &written, &written, &reader);

    let records = launch_records();
    measured.refuse("LaunchRecord", &records.refusals);
    let written: Vec<Value> = records
        .values
        .iter()
        .filter_map(|record| written_again(record).ok())
        .collect();
    measured.add_frame(
        "LaunchRecord",
        &records.values,
        &written,
        &read_launch_record,
    );
    measured
}

#[test]
fn every_frame_the_reader_knows_is_measured() {
    let measured: BTreeSet<u16> = frames()
        .iter()
        .map(|(_, frames)| split(&encode_holder_frame(&frames.values[0])).0)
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
