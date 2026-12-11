//! The attachments' IPC surface: [`AttachmentRuntime`] (the store and its
//! bounds) and the `write_attachment` / `read_attachment` /
//! `delete_attachment` handlers. None of the three is gated: they create, read
//! and remove only what the caller already owns or was handed.
//!
//! Log lines name the window, the id and byte counts, never the text.

use std::sync::Arc;

use yagura_protocol::{DaemonMessage, validate_attachment_id};

use crate::attachment_store::{
    AttachmentError, AttachmentLimits, AttachmentStore, GrantOutcome, Reader, ReaderGrant,
};
use crate::config::DaemonConfig;
use crate::control::RequestOrigin;
use crate::window::{WindowLiveness, WindowRegistry};

use super::plan::attachment_not_found_msg;
use super::store_gate::{StoreAccessError, StoreGate};
use super::{Outbound, error_msg};

/// The attachment store behind its one door, with the bounds it is used under.
pub struct AttachmentRuntime {
    store: StoreGate<AttachmentStore>,
    limits: AttachmentLimits,
}

impl AttachmentRuntime {
    /// A disabled runtime: every attachment tool answers `unsupported`.
    /// [`super::IpcServer::new`] uses this so its construction never touches a
    /// database.
    #[must_use]
    pub fn disabled() -> Self {
        Self {
            store: StoreGate::disabled(),
            limits: limits_of(&DaemonConfig::default()),
        }
    }

    /// Opens the attachment store, or returns a disabled runtime when no store
    /// path is resolved or the open fails.
    ///
    /// A caller in an async context must run this on a blocking thread
    /// (`tokio::task::spawn_blocking`): opening a database is blocking I/O.
    #[must_use]
    pub fn from_config(config: &DaemonConfig) -> Self {
        let limits = limits_of(config);
        let disabled = |reason: &str| {
            tracing::warn!("attachments disabled: {reason}");
            Self {
                store: StoreGate::disabled(),
                limits,
            }
        };
        let Some(db_path) = config.store_db_path_resolved.as_ref() else {
            return disabled("no store database path is resolved");
        };
        match AttachmentStore::open(db_path) {
            Ok(store) => Self {
                store: StoreGate::opened(store),
                limits,
            },
            Err(err) => disabled(&format!("failed to open the attachment store: {err}")),
        }
    }

    /// [`AttachmentStore::readable_then_seal`], or the refusal to answer.
    ///
    /// # Errors
    ///
    /// `unsupported` without a store, `internal` when it cannot be read.
    // The error is the wire reply itself, as in `IpcServer::plan_from_profile`.
    #[allow(clippy::result_large_err)]
    pub(super) async fn readable_then_seal(
        &self,
        window_id: &str,
        attachment_id: &str,
    ) -> Result<bool, DaemonMessage> {
        let window_id = window_id.to_owned();
        let attachment_id = attachment_id.to_owned();
        self.store
            .with_store(move |store| store.readable_then_seal(&window_id, &attachment_id))
            .await
            .map_err(access_msg)?
            .map_err(|err| {
                tracing::warn!(error = %err, "attachment check and seal failed");
                internal_msg()
            })
    }

    /// Adds the reader row of `grant` for `to_window`.
    ///
    /// # Errors
    ///
    /// Same as [`Self::readable_then_seal`].
    // The error is the wire reply itself, as in `IpcServer::plan_from_profile`.
    #[allow(clippy::result_large_err)]
    pub(super) async fn grant(
        &self,
        grant: ReaderGrant,
        to_window: &str,
    ) -> Result<GrantOutcome, DaemonMessage> {
        let to_window = to_window.to_owned();
        self.store
            .with_store(move |store| store.grant(&grant, &to_window))
            .await
            .map_err(access_msg)?
            .map_err(|err| {
                tracing::warn!(error = %err, "attachment grant failed");
                internal_msg()
            })
    }

    /// Takes back a reader row whose exchange did not happen. A failure is
    /// only logged: the row goes with its window.
    pub(super) async fn drop_reader(&self, attachment_id: &str, window_id: &str) {
        let attachment_id = attachment_id.to_owned();
        let window_id = window_id.to_owned();
        let dropped = self
            .store
            .with_store(move |store| store.drop_reader(&attachment_id, &window_id))
            .await;
        if !matches!(dropped, Ok(Ok(()))) {
            tracing::warn!("an attachment's reader row could not be taken back");
        }
    }
}

fn limits_of(config: &DaemonConfig) -> AttachmentLimits {
    AttachmentLimits {
        max_bytes: config.attachment_max_bytes,
        per_window: config.attachments_per_window,
        bytes_per_window: config.attachment_bytes_per_window,
        read_max_bytes: config.attachment_read_max_bytes,
        read_default_bytes: config.attachment_read_default_bytes,
    }
}

pub(super) async fn handle_write_attachment(
    attachments: &AttachmentRuntime,
    outbound: &Outbound,
    origin: &RequestOrigin,
    text: String,
    append_to: Option<String>,
) {
    let RequestOrigin::Window(window_id) = origin else {
        outbound.reply(&not_a_window_msg());
        return;
    };
    if !attachments.store.is_enabled() {
        outbound.reply(&unsupported_msg());
        return;
    }
    if let Some(attachment_id) = &append_to
        && let Err(err) = validate_attachment_id(attachment_id)
    {
        outbound.reply(&error_msg("invalid_argument", &err.to_string()));
        return;
    }
    let limits = attachments.limits;
    let writer = window_id.clone();
    let written = attachments
        .store
        .with_store(move |store| match append_to {
            Some(attachment_id) => store.append(&writer, &attachment_id, &text, &limits),
            None => store.write(&writer, &text, &limits),
        })
        .await;
    outbound.reply(&match written {
        Ok(Ok(written)) => {
            tracing::info!(
                window_id = %window_id,
                attachment_id = %written.attachment_id,
                bytes = written.total_bytes,
                "attachment written"
            );
            DaemonMessage::AttachmentWritten {
                attachment_id: written.attachment_id,
                total_bytes: written.total_bytes,
            }
        }
        Ok(Err(err)) => refusal_msg(&err),
        Err(err) => access_msg(err),
    });
}

pub(super) async fn handle_read_attachment(
    attachments: &AttachmentRuntime,
    outbound: &Outbound,
    origin: &RequestOrigin,
    attachment_id: String,
    offset: Option<u64>,
    length: Option<u64>,
) {
    let window_id = match origin {
        RequestOrigin::Window(window_id) => Some(window_id.clone()),
        RequestOrigin::Approver => None,
        RequestOrigin::External => {
            outbound.reply(&not_identified_msg());
            return;
        }
    };
    if !attachments.store.is_enabled() {
        outbound.reply(&unsupported_msg());
        return;
    }
    // Checked before the id is searched for or logged.
    if let Err(err) = validate_attachment_id(&attachment_id) {
        outbound.reply(&error_msg("invalid_argument", &err.to_string()));
        return;
    }
    let limits = attachments.limits;
    let reader_window = window_id.clone();
    let id = attachment_id.clone();
    let read = attachments
        .store
        .with_store(move |store| {
            let reader = match reader_window.as_deref() {
                Some(window_id) => Reader::Window(window_id),
                None => Reader::Approver,
            };
            store.read_slice(reader, &id, offset, length, &limits)
        })
        .await;
    outbound.reply(&match read {
        Ok(Ok(slice)) => {
            tracing::info!(
                window_id = window_id.as_deref().unwrap_or("approver"),
                attachment_id = %attachment_id,
                offset = slice.offset,
                bytes = slice.text.len(),
                "attachment read"
            );
            DaemonMessage::AttachmentRead {
                offset: slice.offset,
                next_offset: slice.next_offset,
                total_bytes: slice.total_bytes,
                text: slice.text,
            }
        }
        Ok(Err(err)) => refusal_msg(&err),
        Err(err) => access_msg(err),
    });
}

pub(super) async fn handle_delete_attachment(
    attachments: &AttachmentRuntime,
    registry: &Arc<WindowRegistry>,
    outbound: &Outbound,
    origin: &RequestOrigin,
    attachment_id: String,
) {
    let RequestOrigin::Window(window_id) = origin else {
        outbound.reply(&not_a_window_msg());
        return;
    };
    if !attachments.store.is_enabled() {
        outbound.reply(&unsupported_msg());
        return;
    }
    if let Err(err) = validate_attachment_id(&attachment_id) {
        outbound.reply(&error_msg("invalid_argument", &err.to_string()));
        return;
    }
    let writer = window_id.clone();
    let id = attachment_id.clone();
    let registry = Arc::clone(registry);
    let deleted = attachments
        .store
        .with_store(move |store| {
            store.delete(&writer, &id, &|other| {
                matches!(registry.liveness(other), WindowLiveness::Alive(_))
            })
        })
        .await;
    outbound.reply(&match deleted {
        Ok(Ok(())) => {
            tracing::info!(
                window_id = %window_id,
                attachment_id = %attachment_id,
                "attachment deleted"
            );
            DaemonMessage::AttachmentDeleted { attachment_id }
        }
        Ok(Err(err)) => refusal_msg(&err),
        Err(err) => access_msg(err),
    });
}

/// The reply for a refused request. No message carries the text or an id.
fn refusal_msg(err: &AttachmentError) -> DaemonMessage {
    match err {
        AttachmentError::NotFound => attachment_not_found_msg(),
        AttachmentError::NoWindowRow
        | AttachmentError::NotWriter
        | AttachmentError::NotAppender
        | AttachmentError::Sealed
        | AttachmentError::StillRead
        | AttachmentError::HeldByPlan => error_msg("invalid_state", &err.to_string()),
        AttachmentError::TooManyAttachments | AttachmentError::TooManyBytes => {
            error_msg("resource_exhausted", &err.to_string())
        }
        AttachmentError::InvalidText(_) | AttachmentError::InvalidRead(_) => {
            error_msg("invalid_argument", &err.to_string())
        }
        AttachmentError::NoRandomness | AttachmentError::Corrupt | AttachmentError::Store(_) => {
            tracing::warn!(error = %err, "attachment request failed");
            internal_msg()
        }
    }
}

fn access_msg(err: StoreAccessError) -> DaemonMessage {
    match err {
        StoreAccessError::Disabled => unsupported_msg(),
        StoreAccessError::Failed(join_err) => {
            tracing::warn!(error = %join_err, "attachment store access task failed");
            internal_msg()
        }
    }
}

pub(super) fn unsupported_msg() -> DaemonMessage {
    error_msg(
        "unsupported",
        "attachments are not available on this daemon",
    )
}

fn not_a_window_msg() -> DaemonMessage {
    error_msg(
        "auth_failed",
        "only a window can write or delete an attachment",
    )
}

fn not_identified_msg() -> DaemonMessage {
    error_msg(
        "auth_failed",
        "this connection is not authorized to read attachments",
    )
}

fn internal_msg() -> DaemonMessage {
    error_msg("internal", "an internal error occurred on the attachment")
}
