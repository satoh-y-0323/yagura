//! Attachments: the long texts windows leave with the daemon, and which
//! windows may read each (`migrations/031_attachments.sql`).
//!
//! A reader row is added only inside the transaction that records the exchange
//! pointing at the text ([`grant_reader_in`]), so the stores that record
//! exchanges call the free functions here on their own transactions. An
//! attachment is kept while it has a reader row or a plan task points to it.
//! The window table's delete trigger and the functions here both apply that
//! rule.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use thiserror::Error;
use yagura_protocol::{MultilineTextError, validate_multiline_text};

use crate::plan_store::to_lowercase_hex;
use crate::sql::FixedSql;
use crate::store::{self, StoreError};

/// Random bytes drawn for an attachment id's suffix.
const ATTACHMENT_ID_RANDOM_BYTES: usize = 16;

/// A UTF-8 character is at most this many bytes.
const MAX_CHAR_BYTES: u64 = 4;

/// "Neither a reader row nor a plan task holds the attachment", for a query
/// whose outer row is `attachment`.
macro_rules! unheld {
    () => {
        "NOT EXISTS (SELECT 1 FROM attachment_reader o \
                     WHERE o.attachment_id = attachment.attachment_id) \
         AND NOT EXISTS (SELECT 1 FROM plan_task p \
                         WHERE p.instruction_attachment_id = attachment.attachment_id \
                            OR p.report_attachment_id = attachment.attachment_id)"
    };
}

/// The operator's bounds on attachments, in bytes and counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttachmentLimits {
    /// The longest one attachment.
    pub max_bytes: usize,
    /// The most attachments one window may have written and still kept.
    pub per_window: usize,
    /// The most bytes one window's kept attachments may come to.
    pub bytes_per_window: usize,
    /// The longest `length` one read may ask for.
    pub read_max_bytes: usize,
    /// The `length` of a read that names none.
    pub read_default_bytes: usize,
}

/// Why an attachment request was refused.
#[derive(Debug, Error)]
pub enum AttachmentError {
    /// No such attachment, or the caller may not read it. The two are not told
    /// apart, and the id is not carried.
    #[error("the attachment does not exist or this window cannot read it")]
    NotFound,
    /// The writing window has no row to bound the attachment's life by.
    #[error("this window has no row to keep an attachment with")]
    NoWindowRow,
    /// The window already keeps as many attachments as it may.
    #[error("this window already keeps the most attachments it may")]
    TooManyAttachments,
    /// The window's attachments would come to more bytes than they may.
    #[error("this window's attachments would exceed the bytes they may come to")]
    TooManyBytes,
    /// The text is empty, too long or holds a forbidden character.
    #[error("invalid attachment text: {0}")]
    InvalidText(MultilineTextError),
    /// An `offset` or `length` that no read can take.
    #[error("{0}")]
    InvalidRead(String),
    /// A readable attachment the caller did not write.
    #[error("only the window that wrote an attachment can delete it")]
    NotWriter,
    /// An append to a readable attachment the caller did not write.
    #[error("only the window that wrote an attachment can add to it")]
    NotAppender,
    /// An append to an attachment something has been pointed at.
    #[error("the attachment was passed on and can no longer change")]
    Sealed,
    /// A live window other than the writer can still read it.
    #[error("another live window can still read this attachment")]
    StillRead,
    /// A plan task points to it.
    #[error("a plan task still points to this attachment")]
    HeldByPlan,
    /// No randomness for a new id.
    #[error("failed to draw an attachment id")]
    NoRandomness,
    /// The stored text does not read back as what was written.
    #[error("a stored attachment does not read back")]
    Corrupt,
    /// Any underlying storage failure.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<rusqlite::Error> for AttachmentError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Store(error.into())
    }
}

/// Who asks to read an attachment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reader<'a> {
    /// A window, by its id: it reads what it has a reader row for.
    Window(&'a str),
    /// The operator's own connection, which reads any attachment there is.
    Approver,
}

/// What a write came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenAttachment {
    /// The id the text is read by.
    pub attachment_id: String,
    /// The text's length in bytes.
    pub total_bytes: u64,
}

/// One part of an attachment, cut at character boundaries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentSlice {
    /// Where the part starts.
    pub offset: u64,
    /// Where the next part starts; `None` once the text is read to its end.
    pub next_offset: Option<u64>,
    /// The whole text's length in bytes.
    pub total_bytes: u64,
    /// The part.
    pub text: String,
}

/// Who pointed at an attachment in an exchange.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReaderSource {
    /// A window, which must be able to read it.
    Window(String),
    /// The plan ledger, whose ids were checked when they were stored: the
    /// attachment only has to exist.
    Ledger,
}

/// A reader row an exchange is to add, for a window the exchange names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReaderGrant {
    /// The attachment pointed at.
    pub attachment_id: String,
    /// Who pointed at it.
    pub source: ReaderSource,
}

/// What [`grant_reader_in`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantOutcome {
    /// The window may read it; `new` when this call added the row.
    Granted {
        /// Whether the row was not there before.
        new: bool,
    },
    /// There is no such attachment, or the source cannot read it.
    NotReadable,
    /// The window to be granted has no row.
    NoWindowRow,
}

/// Whether `window_id` may read `attachment_id`, over `conn`, which may be
/// inside a transaction.
///
/// # Errors
///
/// Any SQLite failure.
pub fn readable_in(
    conn: &Connection,
    attachment_id: &str,
    window_id: &str,
) -> rusqlite::Result<bool> {
    conn.query_row_fixed(
        "SELECT EXISTS (SELECT 1 FROM attachment a JOIN attachment_reader r \
         ON r.attachment_id = a.attachment_id \
         WHERE a.attachment_id = ?1 AND r.window_id = ?2)",
        params![attachment_id, window_id],
        |row| row.get(0),
    )
}

fn exists_in(conn: &Connection, attachment_id: &str) -> rusqlite::Result<bool> {
    conn.query_row_fixed(
        "SELECT EXISTS (SELECT 1 FROM attachment WHERE attachment_id = ?1)",
        params![attachment_id],
        |row| row.get(0),
    )
}

/// Closes `attachment_id` to appends. For the transaction that points
/// something at it.
///
/// # Errors
///
/// Any SQLite failure.
pub fn seal_in(conn: &Connection, attachment_id: &str) -> rusqlite::Result<()> {
    conn.execute_fixed(
        "UPDATE attachment SET sealed = 1 WHERE attachment_id = ?1",
        params![attachment_id],
    )?;
    Ok(())
}

/// How many attachments `window_id` keeps, and their bytes.
fn written_by_in(conn: &Connection, window_id: &str) -> rusqlite::Result<(i64, i64)> {
    conn.query_row_fixed(
        "SELECT COUNT(*), COALESCE(SUM(bytes), 0) FROM attachment WHERE writer_window = ?1",
        params![window_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
}

fn window_has_row_in(conn: &Connection, window_id: &str) -> rusqlite::Result<bool> {
    conn.query_row_fixed(
        "SELECT EXISTS (SELECT 1 FROM windows WHERE window_id = ?1)",
        params![window_id],
        |row| row.get(0),
    )
}

/// Lets `to_window` read `attachment_id`, over `conn`, inside the transaction
/// of the exchange that points at it, and seals the attachment. Nothing is
/// written unless the answer is [`GrantOutcome::Granted`].
///
/// # Errors
///
/// Any SQLite failure.
pub fn grant_reader_in(
    conn: &Connection,
    attachment_id: &str,
    source: &ReaderSource,
    to_window: &str,
) -> rusqlite::Result<GrantOutcome> {
    let readable = match source {
        ReaderSource::Window(window_id) => readable_in(conn, attachment_id, window_id)?,
        ReaderSource::Ledger => exists_in(conn, attachment_id)?,
    };
    if !readable {
        return Ok(GrantOutcome::NotReadable);
    }
    if !window_has_row_in(conn, to_window)? {
        return Ok(GrantOutcome::NoWindowRow);
    }
    let added = conn.execute_fixed(
        "INSERT OR IGNORE INTO attachment_reader (attachment_id, window_id) VALUES (?1, ?2)",
        params![attachment_id, to_window],
    )?;
    seal_in(conn, attachment_id)?;
    Ok(GrantOutcome::Granted { new: added > 0 })
}

/// Takes `window_id`'s reader row back, and the attachment with it if nothing
/// else holds it.
///
/// # Errors
///
/// Any SQLite failure.
pub fn drop_reader_in(
    conn: &Connection,
    attachment_id: &str,
    window_id: &str,
) -> rusqlite::Result<()> {
    conn.execute_fixed(
        "DELETE FROM attachment_reader WHERE attachment_id = ?1 AND window_id = ?2",
        params![attachment_id, window_id],
    )?;
    sweep_unheld_in(conn, [attachment_id])
}

/// Removes those of `candidates` that neither a reader row nor a plan task
/// holds. For the transaction that stopped pointing at them.
///
/// # Errors
///
/// Any SQLite failure.
pub fn sweep_unheld_in<'a>(
    conn: &Connection,
    candidates: impl IntoIterator<Item = &'a str>,
) -> rusqlite::Result<()> {
    for attachment_id in candidates {
        conn.execute_fixed(
            concat!(
                "DELETE FROM attachment WHERE attachment_id = ?1 AND ",
                unheld!()
            ),
            params![attachment_id],
        )?;
    }
    Ok(())
}

fn new_attachment_id() -> Result<String, AttachmentError> {
    let mut bytes = [0u8; ATTACHMENT_ID_RANDOM_BYTES];
    // No counter fallback as plan ids have: a counter starts over with the
    // daemon and would meet the ids already stored.
    yagura_os::fill_random(&mut bytes).map_err(|_| AttachmentError::NoRandomness)?;
    Ok("a-".to_owned() + &to_lowercase_hex(&bytes))
}

fn is_continuation_byte(byte: u8) -> bool {
    byte & 0xc0 == 0x80
}

/// The part of a text of `total` bytes that a read of `length` bytes at
/// `offset` answers with. `chunk` is the text's bytes from `chunk_start`, up to
/// at least `offset + length + MAX_CHAR_BYTES` or the end.
fn cut_slice(
    chunk: &[u8],
    chunk_start: u64,
    offset: u64,
    length: u64,
    total: u64,
) -> Result<AttachmentSlice, AttachmentError> {
    if offset > total {
        return Err(AttachmentError::InvalidRead(format!(
            "offset {offset} is past the end of the attachment ({total} bytes)"
        )));
    }
    // Whether the byte at `at` is inside a character rather than its start.
    let inside = |at: u64| -> Result<bool, AttachmentError> {
        usize::try_from(at - chunk_start)
            .ok()
            .and_then(|index| chunk.get(index))
            .map(|byte| is_continuation_byte(*byte))
            .ok_or(AttachmentError::Corrupt)
    };
    if offset < total && inside(offset)? {
        let mut boundary = offset;
        while boundary > chunk_start && inside(boundary)? {
            boundary -= 1;
        }
        return Err(AttachmentError::InvalidRead(format!(
            "offset {offset} is not on a character boundary; the boundary before it is {boundary}"
        )));
    }
    let mut end = offset.saturating_add(length).min(total);
    while end > offset && end < total && inside(end)? {
        end -= 1;
    }
    // A length shorter than the character at `offset` still takes it whole, so
    // that a reader always moves on.
    if end == offset && offset < total {
        end += 1;
        while end < total && inside(end)? {
            end += 1;
        }
    }
    let range = usize::try_from(offset - chunk_start)
        .ok()
        .zip(usize::try_from(end - chunk_start).ok())
        .and_then(|(from, to)| chunk.get(from..to))
        .ok_or(AttachmentError::Corrupt)?;
    let text = std::str::from_utf8(range).map_err(|_| AttachmentError::Corrupt)?;
    Ok(AttachmentSlice {
        offset,
        next_offset: (end < total).then_some(end),
        total_bytes: total,
        text: text.to_owned(),
    })
}

/// A connection to the attachment tables.
#[derive(Debug)]
pub struct AttachmentStore {
    conn: Connection,
}

impl AttachmentStore {
    /// Opens (creating and migrating if needed) `db_path`.
    ///
    /// # Errors
    ///
    /// Any [`StoreError`] the shared migration path can return.
    pub fn open(db_path: &Path) -> Result<Self, StoreError> {
        let conn = store::open_migrated(db_path)?;
        Ok(Self { conn })
    }

    /// Keeps `text` for `window_id`, which alone may read it until an exchange
    /// points others at it. `text` is stored as given: line endings are the
    /// caller's to normalize.
    ///
    /// # Errors
    ///
    /// [`AttachmentError::InvalidText`], [`AttachmentError::NoWindowRow`],
    /// [`AttachmentError::TooManyAttachments`],
    /// [`AttachmentError::TooManyBytes`], [`AttachmentError::NoRandomness`] or
    /// [`AttachmentError::Store`]. Nothing is written then.
    pub fn write(
        &mut self,
        window_id: &str,
        text: &str,
        limits: &AttachmentLimits,
    ) -> Result<WrittenAttachment, AttachmentError> {
        validate_multiline_text(text, limits.max_bytes).map_err(AttachmentError::InvalidText)?;
        let attachment_id = new_attachment_id()?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !window_has_row_in(&tx, window_id)? {
            return Err(AttachmentError::NoWindowRow);
        }
        let (count, kept) = written_by_in(&tx, window_id)?;
        let bytes = i64::try_from(text.len()).unwrap_or(i64::MAX);
        if count >= i64::try_from(limits.per_window).unwrap_or(i64::MAX) {
            return Err(AttachmentError::TooManyAttachments);
        }
        if kept.saturating_add(bytes) > i64::try_from(limits.bytes_per_window).unwrap_or(i64::MAX) {
            return Err(AttachmentError::TooManyBytes);
        }
        tx.execute_fixed(
            "INSERT INTO attachment (attachment_id, writer_window, body, bytes) \
             VALUES (?1, ?2, ?3, ?4)",
            params![attachment_id, window_id, text.as_bytes(), bytes],
        )?;
        tx.execute_fixed(
            "INSERT INTO attachment_reader (attachment_id, window_id) VALUES (?1, ?2)",
            params![attachment_id, window_id],
        )?;
        tx.commit()?;
        Ok(WrittenAttachment {
            attachment_id,
            total_bytes: u64::try_from(text.len()).unwrap_or(u64::MAX),
        })
    }

    /// Adds `text` to the end of `attachment_id`, which `window_id` wrote and
    /// nothing has been pointed at yet. `total_bytes` is the length after.
    ///
    /// # Errors
    ///
    /// [`AttachmentError::InvalidText`] (also when the whole text would be too
    /// long), [`AttachmentError::NotFound`], [`AttachmentError::NotAppender`],
    /// [`AttachmentError::Sealed`], [`AttachmentError::TooManyBytes`] or
    /// [`AttachmentError::Store`]. Nothing is written then.
    pub fn append(
        &mut self,
        window_id: &str,
        attachment_id: &str,
        text: &str,
        limits: &AttachmentLimits,
    ) -> Result<WrittenAttachment, AttachmentError> {
        validate_multiline_text(text, limits.max_bytes).map_err(AttachmentError::InvalidText)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !readable_in(&tx, attachment_id, window_id)? {
            return Err(AttachmentError::NotFound);
        }
        let (writer, sealed, bytes): (String, bool, i64) = tx.query_row_fixed(
            "SELECT writer_window, sealed, bytes FROM attachment WHERE attachment_id = ?1",
            params![attachment_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        if writer != window_id {
            return Err(AttachmentError::NotAppender);
        }
        if sealed {
            return Err(AttachmentError::Sealed);
        }
        let added = i64::try_from(text.len()).unwrap_or(i64::MAX);
        let total = bytes.saturating_add(added);
        if total > i64::try_from(limits.max_bytes).unwrap_or(i64::MAX) {
            return Err(AttachmentError::InvalidText(MultilineTextError::TooLong {
                len: usize::try_from(total).unwrap_or(usize::MAX),
                max: limits.max_bytes,
            }));
        }
        let (_, kept) = written_by_in(&tx, window_id)?;
        if kept.saturating_add(added) > i64::try_from(limits.bytes_per_window).unwrap_or(i64::MAX) {
            return Err(AttachmentError::TooManyBytes);
        }
        // `||` yields TEXT even for blobs, and `substr` would then count
        // characters instead of bytes.
        tx.execute_fixed(
            "UPDATE attachment SET body = CAST(body || ?2 AS BLOB), bytes = ?3 \
             WHERE attachment_id = ?1",
            params![attachment_id, text.as_bytes(), total],
        )?;
        tx.commit()?;
        Ok(WrittenAttachment {
            attachment_id: attachment_id.to_owned(),
            total_bytes: u64::try_from(total).map_err(|_| AttachmentError::Corrupt)?,
        })
    }

    /// The part of `attachment_id` starting at byte `offset` (0 when `None`),
    /// of at most `length` bytes (the configured default when `None`) unless
    /// the one character there is longer. The arguments are judged only for a
    /// caller that may read it.
    ///
    /// # Errors
    ///
    /// [`AttachmentError::NotFound`], [`AttachmentError::InvalidRead`],
    /// [`AttachmentError::Corrupt`] or [`AttachmentError::Store`].
    pub fn read_slice(
        &self,
        reader: Reader<'_>,
        attachment_id: &str,
        offset: Option<u64>,
        length: Option<u64>,
        limits: &AttachmentLimits,
    ) -> Result<AttachmentSlice, AttachmentError> {
        let offset = offset.unwrap_or(0);
        let max = u64::try_from(limits.read_max_bytes).unwrap_or(u64::MAX);
        let default = u64::try_from(limits.read_default_bytes).unwrap_or(u64::MAX);
        let asked = length.unwrap_or(default);
        // Enough on both sides of the part to find the character boundaries.
        let chunk_start = offset.saturating_sub(MAX_CHAR_BYTES - 1);
        let wanted = (offset - chunk_start)
            .saturating_add(asked.min(max))
            .saturating_add(MAX_CHAR_BYTES);
        // SQLite's `substr` counts a blob in bytes, from 1.
        let from = i64::try_from(chunk_start.saturating_add(1)).unwrap_or(i64::MAX);
        let wanted = i64::try_from(wanted).unwrap_or(i64::MAX);
        let window_id = match reader {
            Reader::Window(window_id) => Some(window_id),
            Reader::Approver => None,
        };
        let found: Option<(i64, Vec<u8>)> = self
            .conn
            .query_row_fixed(
                "SELECT bytes, substr(body, ?2, ?3) FROM attachment \
                 WHERE attachment_id = ?1 AND (?4 IS NULL OR EXISTS \
                 (SELECT 1 FROM attachment_reader r \
                  WHERE r.attachment_id = ?1 AND r.window_id = ?4))",
                params![attachment_id, from, wanted, window_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((total, chunk)) = found else {
            return Err(AttachmentError::NotFound);
        };
        if asked == 0 || asked > max {
            return Err(AttachmentError::InvalidRead(format!(
                "length must be between 1 and {max}"
            )));
        }
        let total = u64::try_from(total).map_err(|_| AttachmentError::Corrupt)?;
        cut_slice(&chunk, chunk_start, offset, asked, total)
    }

    /// Removes an attachment for the window that wrote it. `is_alive` tells
    /// whether a window can still read: it is asked inside the transaction.
    ///
    /// # Errors
    ///
    /// [`AttachmentError::NotFound`], [`AttachmentError::NotWriter`],
    /// [`AttachmentError::HeldByPlan`], [`AttachmentError::StillRead`] or
    /// [`AttachmentError::Store`]. Nothing is removed then.
    pub fn delete(
        &mut self,
        window_id: &str,
        attachment_id: &str,
        is_alive: &dyn Fn(&str) -> bool,
    ) -> Result<(), AttachmentError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !readable_in(&tx, attachment_id, window_id)? {
            return Err(AttachmentError::NotFound);
        }
        let (writer, held_by_plan): (String, bool) = tx.query_row_fixed(
            "SELECT writer_window, EXISTS (SELECT 1 FROM plan_task p \
             WHERE p.instruction_attachment_id = attachment.attachment_id \
             OR p.report_attachment_id = attachment.attachment_id) \
             FROM attachment WHERE attachment_id = ?1",
            params![attachment_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        if writer != window_id {
            return Err(AttachmentError::NotWriter);
        }
        if held_by_plan {
            return Err(AttachmentError::HeldByPlan);
        }
        {
            let mut statement = tx.prepare_fixed(
                "SELECT window_id FROM attachment_reader \
                 WHERE attachment_id = ?1 AND window_id <> ?2",
            )?;
            let others = statement.query_map(params![attachment_id, window_id], |row| {
                row.get::<_, String>(0)
            })?;
            for other in others {
                if is_alive(&other?) {
                    return Err(AttachmentError::StillRead);
                }
            }
        }
        tx.execute_fixed(
            "DELETE FROM attachment_reader WHERE attachment_id = ?1",
            params![attachment_id],
        )?;
        tx.execute_fixed(
            "DELETE FROM attachment WHERE attachment_id = ?1",
            params![attachment_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Whether `window_id` may read `attachment_id`.
    ///
    /// # Errors
    ///
    /// [`StoreError`] from the underlying query.
    pub fn readable(&self, window_id: &str, attachment_id: &str) -> Result<bool, StoreError> {
        Ok(readable_in(&self.conn, attachment_id, window_id)?)
    }

    /// Whether `window_id` may read `attachment_id`, sealing it if so, in one
    /// transaction: for an exchange that is judged now and delivered later, so
    /// that the text cannot change in between. It stays sealed if the exchange
    /// then does not happen.
    ///
    /// # Errors
    ///
    /// [`StoreError`] from the underlying transaction.
    pub fn readable_then_seal(
        &mut self,
        window_id: &str,
        attachment_id: &str,
    ) -> Result<bool, StoreError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let readable = readable_in(&tx, attachment_id, window_id)?;
        if readable {
            seal_in(&tx, attachment_id)?;
        }
        tx.commit()?;
        Ok(readable)
    }

    /// [`grant_reader_in`] in a transaction of its own, for an exchange that
    /// is not recorded in the database.
    ///
    /// # Errors
    ///
    /// [`StoreError`] from the underlying transaction.
    pub fn grant(
        &mut self,
        grant: &ReaderGrant,
        to_window: &str,
    ) -> Result<GrantOutcome, StoreError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let outcome = grant_reader_in(&tx, &grant.attachment_id, &grant.source, to_window)?;
        tx.commit()?;
        Ok(outcome)
    }

    /// [`drop_reader_in`] in a transaction of its own: takes back a grant whose
    /// exchange did not happen.
    ///
    /// # Errors
    ///
    /// [`StoreError`] from the underlying transaction.
    pub fn drop_reader(&mut self, attachment_id: &str, window_id: &str) -> Result<(), StoreError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        drop_reader_in(&tx, attachment_id, window_id)?;
        tx.commit()?;
        Ok(())
    }
}
