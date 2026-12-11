//! The three MCP attachment tools: argument validation, the `ClientMessage`
//! each sends over [`super::DaemonTransport`], and the mapping of the
//! daemon's reply onto the MCP tool contract.
//!
//! The size bounds, the id's shape, who may read and the character-boundary
//! rule belong to the daemon: values are forwarded as given and its refusal is
//! relayed unchanged. The only checks made here are for a required argument
//! being absent or empty.

use serde::Deserialize;
use serde_json::{Value, json};

use super::DaemonTransport;
use super::tools::{
    ToolError, map_daemon_error, map_transport_error, require_non_empty, unexpected_response,
};
use yagura_protocol::{ClientMessage, DaemonMessage, normalize_to_lf};

/// Arguments for the `write_attachment` tool.
#[derive(Debug, Clone, Deserialize)]
pub struct WriteAttachmentArgs {
    /// The text to keep (required, non-empty).
    pub text: Option<String>,
    /// An attachment of the caller's own to add `text` to the end of.
    pub append_to: Option<String>,
}

/// Arguments for the `read_attachment` tool.
#[derive(Debug, Clone, Deserialize)]
pub struct ReadAttachmentArgs {
    /// The attachment to read (required, non-empty).
    pub attachment_id: Option<String>,
    /// Byte offset to start at. Omitted starts at 0.
    pub offset: Option<u64>,
    /// How many bytes to read at most. Its default and upper bound are owned
    /// by the daemon, so an omitted value is forwarded as `None`.
    pub length: Option<u64>,
}

/// Arguments for the `delete_attachment` tool.
#[derive(Debug, Clone, Deserialize)]
pub struct DeleteAttachmentArgs {
    /// The attachment to delete (required, non-empty).
    pub attachment_id: Option<String>,
}

/// `write_attachment`: `text` is required and non-empty. Its line endings are
/// normalized to LF before it is sent. `append_to` is forwarded as given.
/// Replies with `{ "attachment_id", "total_bytes" }`.
///
/// # Errors
///
/// `invalid_argument` for a missing or empty `text` (checked before any round
/// trip); daemon refusals and transport failures are mapped by
/// [`map_daemon_error`] and [`map_transport_error`].
pub async fn write_attachment<T: DaemonTransport>(
    transport: &T,
    args: WriteAttachmentArgs,
) -> Result<Value, ToolError> {
    let text = normalize_to_lf(&require_non_empty(args.text, "text")?);
    let response = transport
        .round_trip(ClientMessage::WriteAttachment {
            text,
            append_to: args.append_to,
        })
        .await
        .map_err(map_transport_error)?;
    match response {
        DaemonMessage::AttachmentWritten {
            attachment_id,
            total_bytes,
        } => Ok(json!({ "attachment_id": attachment_id, "total_bytes": total_bytes })),
        DaemonMessage::Error { code, message, .. } => Err(map_daemon_error(&code, message)),
        other => Err(unexpected_response(&other)),
    }
}

/// `read_attachment`: `attachment_id` is required. Replies with plain text,
/// not JSON: a first line holding the object
/// `{"next_offset","offset","total_bytes"}` (`next_offset` is `null` at the
/// end), a line break, then the bytes read, as written.
///
/// # Errors
///
/// `invalid_argument` for a missing `attachment_id` (checked before any round
/// trip); daemon refusals and transport failures are mapped by
/// [`map_daemon_error`] and [`map_transport_error`].
pub async fn read_attachment<T: DaemonTransport>(
    transport: &T,
    args: ReadAttachmentArgs,
) -> Result<String, ToolError> {
    let attachment_id = require_non_empty(args.attachment_id, "attachment_id")?;
    let response = transport
        .round_trip(ClientMessage::ReadAttachment {
            attachment_id,
            offset: args.offset,
            length: args.length,
        })
        .await
        .map_err(map_transport_error)?;
    match response {
        DaemonMessage::AttachmentRead {
            offset,
            next_offset,
            total_bytes,
            text,
        } => {
            let header = json!({
                "next_offset": next_offset,
                "offset": offset,
                "total_bytes": total_bytes,
            });
            Ok(format!("{header}\n{text}"))
        }
        DaemonMessage::Error { code, message, .. } => Err(map_daemon_error(&code, message)),
        other => Err(unexpected_response(&other)),
    }
}

/// `delete_attachment`: `attachment_id` is required. Replies with
/// `{ "attachment_id" }`.
///
/// # Errors
///
/// Same as [`read_attachment`].
pub async fn delete_attachment<T: DaemonTransport>(
    transport: &T,
    args: DeleteAttachmentArgs,
) -> Result<Value, ToolError> {
    let attachment_id = require_non_empty(args.attachment_id, "attachment_id")?;
    let response = transport
        .round_trip(ClientMessage::DeleteAttachment { attachment_id })
        .await
        .map_err(map_transport_error)?;
    match response {
        DaemonMessage::AttachmentDeleted { attachment_id } => {
            Ok(json!({ "attachment_id": attachment_id }))
        }
        DaemonMessage::Error { code, message, .. } => Err(map_daemon_error(&code, message)),
        other => Err(unexpected_response(&other)),
    }
}
