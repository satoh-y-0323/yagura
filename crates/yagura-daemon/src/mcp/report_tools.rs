//! The two MCP report tools: argument validation, the `ClientMessage` each
//! sends over [`super::DaemonTransport`], and the mapping of the
//! daemon's reply onto the MCP tool contract.
//!
//! The size and shape rules for `summary` and `attachment_id` belong to the
//! daemon: they are forwarded as given and the daemon's own refusal is relayed
//! unchanged. The only checks made here are for a required argument being
//! absent or empty, for an `outcome` outside the wire's vocabulary and for the
//! removed `path`, before any daemon round trip.

use serde::Deserialize;
use serde_json::{Value, json};

use super::DaemonTransport;
use super::tools::{
    ToolError, map_daemon_error, map_transport_error, require_non_empty, to_json,
    unexpected_response,
};
use yagura_protocol::{ClientMessage, DaemonMessage, ReportOutcome};

/// Parses the caller's `outcome` string into the typed [`ReportOutcome`],
/// reusing serde's snake_case vocabulary instead of a second parser.
fn parse_outcome(value: Option<String>) -> Result<ReportOutcome, ToolError> {
    let raw = require_non_empty(value, "outcome")?;
    serde_json::from_value(Value::String(raw.clone())).map_err(|_| {
        ToolError::InvalidArgument(format!(
            "outcome {raw:?} is not one of \"succeeded\" or \"failed\""
        ))
    })
}

/// Arguments for the `send_report` tool.
#[derive(Debug, Clone, Deserialize)]
pub struct SendReportArgs {
    /// `"succeeded"` or `"failed"` (required). Kept as a string so an
    /// unknown value is refused as `invalid_argument` rather than failing to
    /// deserialize.
    pub outcome: Option<String>,
    /// The reporting window's account of the work (required, non-empty).
    pub summary: Option<String>,
    /// The attachment holding a longer result, from `write_attachment`.
    pub attachment_id: Option<String>,
    /// Removed. Still read so that a caller passing it is told, instead of
    /// having its result dropped without a word.
    #[serde(default)]
    pub path: Option<Value>,
}

/// Arguments for the `wait_for_report` tool.
#[derive(Debug, Clone, Deserialize)]
pub struct WaitForReportArgs {
    /// How long to wait, in seconds (required). `0` returns at once.
    pub timeout_sec: Option<u64>,
}

/// `send_report`: `outcome` and `summary` are required; `outcome` must be
/// `succeeded` or `failed` and `summary` non-empty; `path` is refused.
/// Replies with
/// `{ "delivered_to", "task" }`, each `null` when absent.
///
/// # Errors
///
/// `invalid_argument` for a missing or malformed argument or a `path` (checked
/// before any round trip) and every daemon refusal, mapped by [`map_daemon_error`];
/// transport failures are mapped by [`map_transport_error`].
pub async fn send_report<T: DaemonTransport>(
    transport: &T,
    args: SendReportArgs,
) -> Result<Value, ToolError> {
    if args.path.is_some() {
        return Err(ToolError::InvalidArgument(
            "path was removed; write the result with write_attachment and pass attachment_id"
                .to_string(),
        ));
    }
    let outcome = parse_outcome(args.outcome)?;
    let summary = require_non_empty(args.summary, "summary")?;
    let response = transport
        .round_trip(ClientMessage::SendReport {
            outcome,
            summary,
            attachment_id: args.attachment_id,
        })
        .await
        .map_err(map_transport_error)?;
    match response {
        DaemonMessage::ReportSent {
            delivered_to,
            task,
            state,
            note,
        } => Ok(json!({
            "delivered_to": delivered_to,
            "task": to_json(task)?,
            "state": state,
            "note": note,
        })),
        DaemonMessage::Error { code, message, .. } => Err(map_daemon_error(&code, message)),
        other => Err(unexpected_response(&other)),
    }
}

/// `wait_for_report`: `timeout_sec` is required; `0` returns at once. Replies
/// with `{ "reports": [...] }`, each report carrying the wire's keys with an
/// absent `attachment_id` or `task` as `null`. An `awaiting` or
/// `window_events` list the daemon sent is passed through; without one the key
/// is left out.
///
/// # Errors
///
/// `invalid_argument` for a missing `timeout_sec` (checked before any round
/// trip); daemon refusals and transport failures are mapped by
/// [`map_daemon_error`] and [`map_transport_error`].
pub async fn wait_for_report<T: DaemonTransport>(
    transport: &T,
    args: WaitForReportArgs,
) -> Result<Value, ToolError> {
    let timeout_sec = args
        .timeout_sec
        .ok_or_else(|| ToolError::InvalidArgument("timeout_sec must be provided".to_string()))?;
    let response = transport
        .round_trip(ClientMessage::WaitForReport { timeout_sec })
        .await
        .map_err(map_transport_error)?;
    match response {
        DaemonMessage::Reports {
            reports,
            awaiting,
            window_events,
        } => {
            let mut result = json!({ "reports": to_json(reports)? });
            // A daemon that sent no list leaves the key out, so an absent key
            // never reads as "waiting on nobody" or "nothing happened".
            if let Value::Object(fields) = &mut result {
                if let Some(awaiting) = awaiting {
                    fields.insert("awaiting".to_string(), to_json(awaiting)?);
                }
                if let Some(window_events) = window_events {
                    fields.insert("window_events".to_string(), to_json(window_events)?);
                }
            }
            Ok(result)
        }
        DaemonMessage::Error { code, message, .. } => Err(map_daemon_error(&code, message)),
        other => Err(unexpected_response(&other)),
    }
}
