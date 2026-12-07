//! Saving the role table together with the prompt files the save moves.
//!
//! A save frees the prompt places it touches (into `roles/removed/`), writes
//! `roles.toml`, then carries each renamed row's file to its new name. The
//! table's write is the commit point: a failure before it undoes the freeing,
//! and from it on the save only goes forward, so the answer and the direction
//! settling takes later can never point opposite ways.
//!
//! The order is: record the intent, free the places, write the table, mark the
//! record `committed`, carry the files, remove the record. The record is
//! `roles/.save-in-progress.json` (its leading dot keeps it out of the role
//! name space):
//!
//! ```json
//! {
//!   "version": 1,
//!   "stage": "pending",
//!   "stamp": "20261206-225110",
//!   "old_roles": "schema = 1\n\n[[role]]\nname = \"alpha\"\nprofile = \"p\"\n",
//!   "new_roles": "schema = 1\n\n[[role]]\nname = \"gamma\"\nprofile = \"p\"\n",
//!   "aside": [{ "name": "alpha", "leaf": "alpha-20261206-225110.md" }],
//!   "carry": [{ "from": "alpha", "to": "gamma" }]
//! }
//! ```
//!
//! `stage` is `pending` (the record is written; no file has been carried) or
//! `committed` (the table is written, the files are being carried). `old_roles`
//! is `null` when there was no `roles.toml`. Each `leaf` is a name in
//! `roles/removed/`.
//!
//! The file operations are behind [`SaveOps`] so a test can fail the n-th one;
//! the product passes [`DiskOps`]. A save that moves nothing writes the table
//! alone and needs no record.
//!
//! A record that is still on disk when no save is running belongs to a save
//! that did not finish. [`converge`] reads it and, from the stage and the table
//! in effect, goes forward (carries the files) or backward (puts the freed
//! files back); it can run any number of times. A file that cannot be moved
//! stays in `roles/removed/` and the record stays, so the next run moves it.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use yagura_protocol::PromptCarry;

use crate::config_file::{ConfigFileError, MAX_CONFIG_FILE_BYTES, read_config_file_up_to};
use crate::config_rewrite::{self, RewriteError};
use crate::role_prompt::{PromptPlaces, free_removed_leaf, is_removed_leaf, utc_stamp};
use crate::roles::{MAX_ROLE_ROWS, TableWrite, is_valid_role_name};

/// The save record's file name inside `roles/`.
const RECORD_FILE: &str = ".save-in-progress.json";

/// The record format's version.
const RECORD_VERSION: u32 = 1;

/// The most names a record can hold: a save touches the old rows, the new
/// rows and the carried names, each at most [`MAX_ROLE_ROWS`].
const MAX_RECORD_NAMES: usize = 3 * MAX_ROLE_ROWS;

/// The most bytes a record is read with: the two tables (each may double when
/// JSON escapes its quotes and line breaks) and a generous allowance per name.
const MAX_RECORD_BYTES: usize = 2 * 2 * MAX_CONFIG_FILE_BYTES + MAX_RECORD_NAMES * 512;

/// How far a save got, as the record on disk says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Stage {
    /// No file has been carried.
    Pending,
    /// The table is written; carrying has begun or may begin.
    Committed,
}

/// A prompt place freed into `roles/removed/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Aside {
    /// The role name whose place was freed.
    name: String,
    /// The file's name in `roles/removed/`.
    leaf: String,
}

/// A file carried from one role's freed place to another role's place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CarryMove {
    from: String,
    to: String,
}

/// The intent of a save, on disk while the save is in flight.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SaveRecord {
    version: u32,
    stage: Stage,
    stamp: String,
    old_roles: Option<String>,
    new_roles: String,
    aside: Vec<Aside>,
    carry: Vec<CarryMove>,
}

impl SaveRecord {
    fn leaf_of(&self, name: &str) -> Option<&str> {
        self.aside
            .iter()
            .find(|aside| aside.name == name)
            .map(|aside| aside.leaf.as_str())
    }

    /// Whether the record follows the rules a save writes it by. The record
    /// sits where its user can edit it, so nothing in it is used (as a file
    /// name in particular) before this passes.
    fn check(&self) -> Result<(), &'static str> {
        if self.version != RECORD_VERSION {
            return Err("an unsupported version");
        }
        if !is_stamp(&self.stamp) {
            return Err("a time stamp that is not YYYYMMDD-HHMMSS");
        }
        if self.aside.len() > MAX_RECORD_NAMES || self.carry.len() > MAX_RECORD_NAMES {
            return Err("more names than a save can touch");
        }
        let mut names = HashSet::new();
        let mut leaves = HashSet::new();
        for aside in &self.aside {
            if !is_valid_role_name(&aside.name)
                || !is_removed_leaf(&aside.leaf, &aside.name, &self.stamp)
            {
                return Err("a name or a file name that breaks the rules");
            }
            if !names.insert(aside.name.as_str()) || !leaves.insert(aside.leaf.as_str()) {
                return Err("a name or a file name twice");
            }
        }
        let mut targets = HashSet::new();
        for carry in &self.carry {
            if !names.contains(carry.from.as_str())
                || !is_valid_role_name(&carry.to)
                || carry.from == carry.to
                || !targets.insert(carry.to.as_str())
            {
                return Err("a carry that breaks the rules");
            }
        }
        Ok(())
    }
}

/// Whether `stamp` is `YYYYMMDD-HHMMSS`.
fn is_stamp(stamp: &str) -> bool {
    stamp.split_once('-').is_some_and(|(date, time)| {
        date.len() == 8
            && time.len() == 6
            && date.bytes().chain(time.bytes()).all(|b| b.is_ascii_digit())
    })
}

/// What a save moves: the places to free and the files to carry, decided
/// before anything is touched.
#[derive(Debug, Default)]
pub(crate) struct MovePlan {
    stamp: String,
    aside: Vec<Aside>,
    carry: Vec<CarryMove>,
}

impl MovePlan {
    /// The moves for saving a table whose rows were `before` into one whose
    /// rows are `after`, carrying as `carry` says; the free names in
    /// `removed/` are picked from `now`.
    ///
    /// The names a save touches are `before`, `after` and every carry's `from`
    /// and `to`. Each of them with something in its place (a file or a
    /// directory) that is not a row which kept its name is freed; a name in
    /// both tables is kept unless a carry mentions it. A file under any other
    /// name is left where it is. Only a carry whose `from` has something to
    /// carry is kept.
    ///
    /// Blocking.
    ///
    /// # Errors
    ///
    /// Any I/O error inspecting a place, or `AlreadyExists` when `removed/`
    /// has no free name for one.
    pub(crate) fn resolve(
        places: &PromptPlaces,
        before: &HashSet<String>,
        after: &HashSet<String>,
        carry: &[PromptCarry],
        now: SystemTime,
    ) -> io::Result<Self> {
        let stamp = utc_stamp(now);
        let mut aside = Vec::new();
        for name in names_to_free(before, after, carry) {
            if !present(&places.place(&name))? {
                continue;
            }
            let leaf = free_removed_leaf(places, &name, &stamp)?;
            aside.push(Aside { name, leaf });
        }
        let carry = carry
            .iter()
            .filter(|c| aside.iter().any(|a| a.name == c.from))
            .map(|c| CarryMove {
                from: c.from.clone(),
                to: c.to.clone(),
            })
            .collect();
        Ok(Self {
            stamp,
            aside,
            carry,
        })
    }

    fn is_empty(&self) -> bool {
        self.aside.is_empty()
    }
}

/// The names whose places a save frees, in name order.
fn names_to_free(
    before: &HashSet<String>,
    after: &HashSet<String>,
    carry: &[PromptCarry],
) -> Vec<String> {
    let carried: HashSet<&str> = carry
        .iter()
        .flat_map(|c| [c.from.as_str(), c.to.as_str()])
        .collect();
    let mut names: Vec<&str> = before
        .iter()
        .chain(after)
        .map(String::as_str)
        .chain(carried.iter().copied())
        .filter(|name| {
            is_valid_role_name(name)
                && (carried.contains(name) || !(before.contains(*name) && after.contains(*name)))
        })
        .collect();
    names.sort_unstable();
    names.dedup();
    names.into_iter().map(str::to_owned).collect()
}

/// The file operations a save is made of.
pub(crate) trait SaveOps {
    /// The prompt places the operations work on.
    fn places(&self) -> &PromptPlaces;
    /// Moves `from` to `to_dir/to_name`, never replacing anything.
    fn move_file(&self, from: &Path, to_dir: &Path, to_name: &str) -> io::Result<()>;
    /// Replaces `roles.toml` with `content`.
    fn write_table(&self, content: &str) -> io::Result<()>;
    /// Replaces the save record.
    fn write_record(&self, record: &SaveRecord) -> io::Result<()>;
    /// Removes the save record; one that is not there is not an error.
    fn remove_record(&self) -> io::Result<()>;
    /// Reads the save record left on disk.
    fn read_record(&self) -> io::Result<RecordRead>;
    /// Reads `roles.toml` as it is now.
    fn read_table(&self) -> io::Result<TableRead>;
}

/// What the save record's place holds.
#[derive(Debug)]
pub(crate) enum RecordRead {
    Absent,
    Present(SaveRecord),
    /// Something that is no record this code could have written, with why.
    Unusable(&'static str),
}

/// What `roles.toml` holds.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TableRead {
    Absent,
    Text(String),
    /// Too large or not UTF-8: no table a save could have written.
    Unusable,
}

/// The operations on the real files.
pub(crate) struct DiskOps {
    roles_path: PathBuf,
    places: PromptPlaces,
}

impl DiskOps {
    /// The operations for the table at `roles_path`.
    ///
    /// # Errors
    ///
    /// Any error resolving the table's folders.
    pub(crate) fn new(roles_path: &Path) -> io::Result<Self> {
        Ok(Self {
            roles_path: roles_path.to_path_buf(),
            places: PromptPlaces::of_table(roles_path)?,
        })
    }

    fn replace_table(&self, content: &str) -> io::Result<()> {
        config_rewrite::replace_file("roles", &self.roles_path, content).map_err(|err| match err {
            RewriteError::Io(err) => err,
            RewriteError::RewriteFailed => io::Error::new(
                io::ErrorKind::InvalidInput,
                "roles path has no parent directory or a non-UTF-8 file name",
            ),
        })
    }
}

#[allow(
    clippy::disallowed_methods,
    reason = "the move is reached only through ipc's RoleFiles, which clippy.toml enforces for the functions that build and run a save"
)]
impl SaveOps for DiskOps {
    fn places(&self) -> &PromptPlaces {
        &self.places
    }

    fn move_file(&self, from: &Path, to_dir: &Path, to_name: &str) -> io::Result<()> {
        yagura_os::move_config_no_replace(&self.places.dirs.base_dir, from, to_dir, to_name)
    }

    fn write_table(&self, content: &str) -> io::Result<()> {
        self.replace_table(content)
    }

    fn write_record(&self, record: &SaveRecord) -> io::Result<()> {
        let json = serde_json::to_string(record).map_err(io::Error::other)?;
        yagura_os::replace_config_file(
            &self.places.dirs.base_dir,
            &self.places.dirs.leaf_dir,
            RECORD_FILE,
            json,
        )
    }

    fn remove_record(&self) -> io::Result<()> {
        ignore_not_found(std::fs::remove_file(record_path(&self.places)))
    }

    fn read_record(&self) -> io::Result<RecordRead> {
        let path = record_path(&self.places);
        let bytes = match read_config_file_up_to(&path, MAX_RECORD_BYTES) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Ok(RecordRead::Absent),
            // Not a regular file (a folder, a pipe): no record this code could
            // have written, and nothing to read.
            Err(ConfigFileError::Io(err)) if err.kind() == io::ErrorKind::InvalidInput => {
                return Ok(RecordRead::Unusable("not a regular file"));
            }
            Err(ConfigFileError::Io(err)) => return Err(err),
            Err(ConfigFileError::TooLarge) => return Ok(RecordRead::Unusable("too large")),
        };
        Ok(match serde_json::from_slice(&bytes) {
            Ok(record) => RecordRead::Present(record),
            Err(_) => RecordRead::Unusable("not a save record"),
        })
    }

    fn read_table(&self) -> io::Result<TableRead> {
        match read_config_file_up_to(&self.roles_path, MAX_CONFIG_FILE_BYTES) {
            Ok(None) => Ok(TableRead::Absent),
            Ok(Some(bytes)) => {
                Ok(String::from_utf8(bytes).map_or(TableRead::Unusable, TableRead::Text))
            }
            Err(ConfigFileError::Io(err)) => Err(err),
            Err(ConfigFileError::TooLarge) => Ok(TableRead::Unusable),
        }
    }
}

/// Where the save record lives.
fn record_path(places: &PromptPlaces) -> PathBuf {
    places.dirs.leaf_dir.join(RECORD_FILE)
}

fn ignore_not_found(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// Whether anything (a file, a directory, a link) is at `path`.
fn present(path: &Path) -> io::Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(false)
        }
        Err(err) => Err(err),
    }
}

/// What a save came to, which is also what is in effect afterwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SaveOutcome {
    /// The new table is in effect and the save only goes forward from here.
    /// `waiting` names the rows whose file is in `roles/removed/`, not yet
    /// moved to the row's place; the record stays until the next
    /// [`converge`] moves them. Empty when every file is where it belongs.
    Saved { waiting: Vec<String> },
    /// The old table is in effect. `files_left` is true when some freed files
    /// are still in `roles/removed/`.
    NotSaved { files_left: bool },
}

/// Which way the files of a save move: carried to their new names
/// (`Forward`), put back where they were (`Backward`), or not moved at all
/// because the record cannot be trusted (`Drop`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    Forward,
    Backward,
    Drop,
}

/// Which of the two tables a save involves is in effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Table {
    Old,
    New,
    /// The two are the same text.
    Both,
    /// Neither: something wrote the table since.
    Neither,
}

/// The one rule that decides the direction, from the stage the record on disk
/// says and the table in effect. A save that fails and settling a record left
/// on disk both ask it, so they can never disagree.
///
/// Once the table is the new one (or the record says `committed`) the save is
/// past its commit point and only goes forward; a `pending` record carried
/// nothing, so a table that is still the old one is undone.
fn direction(stage: Stage, table: Table) -> Direction {
    match (stage, table) {
        (Stage::Pending, Table::New) | (Stage::Committed, Table::New | Table::Both) => {
            Direction::Forward
        }
        (Stage::Pending, Table::Old | Table::Both) => Direction::Backward,
        (_, Table::Neither) | (Stage::Committed, Table::Old) => Direction::Drop,
    }
}

/// Which of the record's two tables the table read from disk is.
fn table_in_effect(table: &TableRead, record: &SaveRecord) -> Table {
    let is_old = match (table, &record.old_roles) {
        (TableRead::Absent, None) => true,
        (TableRead::Text(text), Some(old)) => text == old,
        _ => false,
    };
    let is_new = matches!(table, TableRead::Text(text) if *text == record.new_roles);
    match (is_old, is_new) {
        (true, true) => Table::Both,
        (true, false) => Table::Old,
        (false, true) => Table::New,
        (false, false) => Table::Neither,
    }
}

/// The table in effect after a save wrote (or failed to write) `new`.
/// `replace_config_file` leaves its target alone when it fails.
fn table_after_write(previous: Option<&str>, new: &str, written: bool) -> Table {
    if previous == Some(new) {
        Table::Both
    } else if written {
        Table::New
    } else {
        Table::Old
    }
}

/// One file that is to move out of `roles/removed/` to a prompt place.
struct Transfer {
    /// The role whose place the file goes to.
    name: String,
    from: PathBuf,
    to: PathBuf,
}

/// The files `record` moves in `direction`, in the order they are tried:
/// carried files to their new names (`Forward`), freed files back to their
/// own places in reverse order (`Backward`).
fn transfers(places: &PromptPlaces, record: &SaveRecord, direction: Direction) -> Vec<Transfer> {
    let removed = places.removed_dir();
    match direction {
        Direction::Forward => record
            .carry
            .iter()
            .filter_map(|carry| {
                let leaf = record.leaf_of(&carry.from)?;
                Some(Transfer {
                    name: carry.to.clone(),
                    from: removed.join(leaf),
                    to: places.place(&carry.to),
                })
            })
            .collect(),
        Direction::Backward => record
            .aside
            .iter()
            .rev()
            .map(|aside| Transfer {
                name: aside.name.clone(),
                from: removed.join(&aside.leaf),
                to: places.place(&aside.name),
            })
            .collect(),
        Direction::Drop => Vec::new(),
    }
}

/// What a [`Transfer`] stands at.
enum Look {
    /// Nothing is in `removed/` any more.
    Done,
    /// The file is in `removed/` and the place it belongs to holds something
    /// else, which is never replaced.
    Blocked,
    /// The file is in `removed/` and its place is empty.
    Ready,
    /// The disk could not tell.
    Unknown(io::Error),
}

fn look(transfer: &Transfer) -> Look {
    match present(&transfer.from) {
        Ok(false) => return Look::Done,
        Ok(true) => {}
        Err(err) => return Look::Unknown(err),
    }
    match present(&transfer.to) {
        Ok(true) => Look::Blocked,
        Ok(false) => Look::Ready,
        Err(err) => Look::Unknown(err),
    }
}

/// How many of a record's files are not yet where `direction` puts them.
struct Survey {
    /// The rows whose file waits in `removed/` for its place (the place is
    /// empty, or the disk could not say, which counts as waiting).
    waiting: Vec<String>,
    /// Whether any file is still in `removed/`, a blocked one included.
    left: bool,
}

/// The one count of the files that wait to move into their places, whichever
/// way `direction` goes. A transfer the disk cannot tell about is logged (the
/// record's path, the file's path, the error) and counts as waiting.
fn survey(places: &PromptPlaces, record: &SaveRecord, direction: Direction) -> Survey {
    let mut survey = Survey {
        waiting: Vec::new(),
        left: false,
    };
    for transfer in transfers(places, record, direction) {
        match look(&transfer) {
            Look::Done => {}
            Look::Blocked => survey.left = true,
            Look::Ready => {
                survey.left = true;
                survey.waiting.push(transfer.name);
            }
            Look::Unknown(err) => {
                tracing::warn!(
                    error = %err,
                    record = %record_path(places).display(),
                    file = %transfer.from.display(),
                    "a prompt file could not be looked at and is counted as waiting"
                );
                survey.left = true;
                survey.waiting.push(transfer.name);
            }
        }
    }
    survey
}

/// How far a run of one direction got.
struct Went {
    waiting: Vec<String>,
    left: bool,
    /// The record is gone: every file is moved or left where its place is
    /// taken.
    settled: bool,
}

/// Moves every file of `record` in `direction` that is in `removed/` and has
/// an empty place, then removes the record when none waits. One file that
/// cannot move does not stop the others. The record's stage on disk must
/// already allow the direction (`committed` for `Forward`).
fn run(ops: &impl SaveOps, record: &SaveRecord, direction: Direction) -> Went {
    let places = ops.places();
    for transfer in transfers(places, record, direction) {
        match look(&transfer) {
            Look::Ready => {
                let to_name = PromptPlaces::file_name(&transfer.name);
                if let Err(err) = ops.move_file(&transfer.from, &places.dirs.leaf_dir, &to_name) {
                    tracing::warn!(
                        error = %err,
                        record = %record_path(places).display(),
                        from = %transfer.from.display(),
                        to = %transfer.to.display(),
                        "a prompt file could not be moved to its place"
                    );
                }
            }
            Look::Blocked => tracing::warn!(
                record = %record_path(places).display(),
                from = %transfer.from.display(),
                to = %transfer.to.display(),
                "a prompt file is not moved: its place is taken; it stays in removed/"
            ),
            Look::Done | Look::Unknown(_) => {}
        }
    }
    let Survey { waiting, left } = survey(places, record, direction);
    let settled = waiting.is_empty() && remove_record(ops, places);
    Went {
        waiting,
        left,
        settled,
    }
}

/// Removes the record; false (and logged) when that failed.
fn remove_record(ops: &impl SaveOps, places: &PromptPlaces) -> bool {
    match ops.remove_record() {
        Ok(()) => true,
        Err(err) => {
            tracing::warn!(
                error = %err,
                record = %record_path(places).display(),
                "the save record could not be removed"
            );
            false
        }
    }
}

/// Runs the save of `write` over the moves in `plan`; `previous` is the text
/// of `roles.toml` before the save (`None` when there was none).
///
/// The table's write is the commit point. A failure before it, or a table
/// write that fails, puts the freed files back and answers
/// [`SaveOutcome::NotSaved`]. Once the table is written the save only goes
/// forward: a failure after it answers [`SaveOutcome::Saved`] with the rows
/// whose file is not yet carried, and leaves the record for [`converge`].
/// Blocking.
pub(crate) fn execute(
    ops: &impl SaveOps,
    plan: &MovePlan,
    previous: Option<&str>,
    write: &TableWrite,
) -> SaveOutcome {
    if plan.is_empty() {
        return match ops.write_table(write.as_str()) {
            Ok(()) => SaveOutcome::Saved {
                waiting: Vec::new(),
            },
            Err(err) => {
                tracing::warn!(error = %err, "the role table could not be written");
                SaveOutcome::NotSaved { files_left: false }
            }
        };
    }
    let places = ops.places();
    let removed = places.removed_dir();
    let mut record = SaveRecord {
        version: RECORD_VERSION,
        stage: Stage::Pending,
        stamp: plan.stamp.clone(),
        old_roles: previous.map(str::to_owned),
        new_roles: write.as_str().to_owned(),
        aside: plan.aside.clone(),
        carry: plan.carry.clone(),
    };
    if let Err(err) = ops.write_record(&record) {
        tracing::warn!(error = %err, "the save record could not be written");
        return SaveOutcome::NotSaved { files_left: false };
    }
    for aside in &record.aside {
        if let Err(err) = ops.move_file(&places.place(&aside.name), &removed, &aside.leaf) {
            tracing::warn!(error = %err, "a prompt file could not be freed");
            return after_failure(
                ops,
                &record,
                table_after_write(previous, write.as_str(), false),
            );
        }
    }
    if let Err(err) = ops.write_table(write.as_str()) {
        tracing::warn!(error = %err, "the role table could not be written");
        return after_failure(
            ops,
            &record,
            table_after_write(previous, write.as_str(), false),
        );
    }
    let table = table_after_write(previous, write.as_str(), true);
    let committed = SaveRecord {
        stage: Stage::Committed,
        ..record.clone()
    };
    if let Err(err) = ops.write_record(&committed) {
        // Not tried again: the same write would fail the same way. The record
        // stays `pending`, so nothing is carried until a later run marks it.
        tracing::warn!(
            error = %err,
            record = %record_path(places).display(),
            "the save record could not be marked committed"
        );
        return after_failure(ops, &record, table);
    }
    record = committed;
    let went = run(ops, &record, Direction::Forward);
    SaveOutcome::Saved {
        waiting: went.waiting,
    }
}

/// The answer after a failure, with the stage on disk in `record` and the
/// table in effect: the direction is the one settling would take.
fn after_failure(ops: &impl SaveOps, record: &SaveRecord, table: Table) -> SaveOutcome {
    match direction(record.stage, table) {
        Direction::Forward => SaveOutcome::Saved {
            waiting: survey(ops.places(), record, Direction::Forward).waiting,
        },
        // `Drop` cannot follow a save's own failure (the table is one of the
        // two it wrote); the files are left alone either way.
        Direction::Backward | Direction::Drop => SaveOutcome::NotSaved {
            files_left: run(ops, record, Direction::Backward).left,
        },
    }
}

/// Whether a save record is still waiting for the next [`converge`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Convergence {
    /// No record is left: nothing was pending, or it has been settled.
    Settled,
    /// A record is left (the log names the files): a new save must not start.
    /// `waiting` names the rows whose file is in `removed/`, waiting for its
    /// place; it is empty when the record is left for another reason.
    Unfinished { waiting: Vec<String> },
}

impl Convergence {
    fn unfinished() -> Self {
        Self::Unfinished {
            waiting: Vec::new(),
        }
    }
}

/// Settles the save a stopped daemon left, if a record says one was running.
/// Safe to run again after any stop: every step looks at what is on disk
/// before it moves anything, and nothing is replaced.
///
/// The table in effect and the record's stage decide the direction (see
/// [`direction`]). A record that is not one this code could have written, or
/// that finds a table the save did not write (the user edited it while the
/// daemon was down), moves nothing and is dropped, the files it named staying
/// in `removed/`. A record whose table is the new one is carried forward (a
/// `pending` one is marked `committed` first, so a carry never runs under a
/// `pending` record); one whose table is the old one puts the freed files
/// back. The record is removed last, so a stop in the middle is settled by the
/// next run. Blocking.
pub(crate) fn converge(ops: &impl SaveOps) -> Convergence {
    let places = ops.places();
    let record = match ops.read_record() {
        Ok(RecordRead::Absent) => return Convergence::Settled,
        Ok(RecordRead::Present(record)) => record,
        Ok(RecordRead::Unusable(why)) => return drop_record(ops, why),
        Err(err) => {
            tracing::warn!(
                error = %err,
                record = %record_path(places).display(),
                "the save record could not be read"
            );
            return Convergence::unfinished();
        }
    };
    if let Err(why) = record.check() {
        return drop_record(ops, why);
    }
    let table = match ops.read_table() {
        Ok(table) => table,
        Err(err) => {
            tracing::warn!(
                error = %err,
                record = %record_path(places).display(),
                "the role table could not be read to settle a save"
            );
            return Convergence::unfinished();
        }
    };
    let direction = direction(record.stage, table_in_effect(&table, &record));
    let went = match direction {
        Direction::Drop => return drop_record(ops, "a table the save did not write"),
        Direction::Backward => run(ops, &record, direction),
        Direction::Forward => {
            let committed = SaveRecord {
                stage: Stage::Committed,
                ..record.clone()
            };
            if record.stage == Stage::Pending
                && let Err(err) = ops.write_record(&committed)
            {
                tracing::warn!(
                    error = %err,
                    record = %record_path(places).display(),
                    "the save record could not be marked committed"
                );
                return Convergence::Unfinished {
                    waiting: survey(places, &record, direction).waiting,
                };
            }
            run(ops, &committed, direction)
        }
    };
    if went.settled {
        Convergence::Settled
    } else {
        Convergence::Unfinished {
            waiting: went.waiting,
        }
    }
}

/// The rows whose file waits in `removed/` for its place, from the record and
/// the disk as they are now. Moves nothing and removes nothing, so it is safe
/// beside a save or a [`converge`] that is running; empty when no record is
/// left, when the record cannot be used, or when it cannot be read. Blocking.
pub(crate) fn pending_waiting(ops: &impl SaveOps) -> Vec<String> {
    let Ok(RecordRead::Present(record)) = ops.read_record() else {
        return Vec::new();
    };
    if record.check().is_err() {
        return Vec::new();
    }
    let Ok(table) = ops.read_table() else {
        return Vec::new();
    };
    let direction = direction(record.stage, table_in_effect(&table, &record));
    survey(ops.places(), &record, direction).waiting
}

/// Drops a record that is not to be used. Nothing it names is touched, so
/// the freed files stay in `removed/`.
fn drop_record(ops: &impl SaveOps, why: &str) -> Convergence {
    tracing::warn!(
        reason = why,
        record = %record_path(ops.places()).display(),
        "an earlier save record cannot be used and is dropped; the files it freed stay in roles/removed/"
    );
    if remove_record(ops, ops.places()) {
        Convergence::Settled
    } else {
        Convergence::unfinished()
    }
}

#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    reason = "the tests build the disk operations and run a save themselves, in a folder they own"
)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::{BTreeMap, BTreeSet};
    use std::time::{Duration, UNIX_EPOCH};

    use serde_json::json;
    use yagura_test_support::paths::TempDir;

    use super::*;
    use crate::roles::{RoleRow, RolesTable, prepare_save};

    /// What a prompt place holds before the save.
    #[derive(Clone, Copy)]
    enum Place {
        File(&'static str),
        /// A directory holding one file.
        Dir,
    }

    struct Scenario {
        label: &'static str,
        before: &'static [&'static str],
        after: &'static [&'static str],
        carry: &'static [(&'static str, &'static str)],
        places: &'static [(&'static str, Place)],
        /// Files `removed/` already holds before the save, as (role name,
        /// text): each is named as that role's file moved aside at the save's
        /// own time, so the save's move of the same name has to take another.
        removed: &'static [(&'static str, &'static str)],
    }

    /// The time every save in these tests runs at.
    const NOW_SECS: u64 = 1_709_251_199;

    fn now() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(NOW_SECS)
    }

    const SCENARIOS: &[Scenario] = &[
        Scenario {
            label: "rename",
            before: &["alpha", "beta"],
            after: &["gamma", "beta"],
            carry: &[("alpha", "gamma")],
            removed: &[],
            places: &[
                ("alpha", Place::File("alpha body")),
                ("beta", Place::File("beta body")),
            ],
        },
        Scenario {
            label: "swap in the same table",
            before: &["alpha", "beta"],
            after: &["alpha", "beta"],
            carry: &[("alpha", "beta"), ("beta", "alpha")],
            removed: &[],
            places: &[
                ("alpha", Place::File("alpha body")),
                ("beta", Place::File("beta body")),
            ],
        },
        Scenario {
            label: "swap and reorder",
            before: &["alpha", "beta"],
            after: &["beta", "alpha"],
            carry: &[("alpha", "beta"), ("beta", "alpha")],
            removed: &[],
            places: &[
                ("alpha", Place::File("alpha body")),
                ("beta", Place::File("beta body")),
            ],
        },
        Scenario {
            label: "delete",
            before: &["alpha", "beta"],
            after: &["alpha"],
            carry: &[],
            removed: &[],
            places: &[
                ("alpha", Place::File("alpha body")),
                ("beta", Place::File("beta body")),
            ],
        },
        Scenario {
            label: "new row over a stale file",
            before: &["alpha"],
            after: &["alpha", "gamma"],
            carry: &[],
            removed: &[],
            places: &[
                ("alpha", Place::File("alpha body")),
                ("gamma", Place::File("stale gamma")),
            ],
        },
        Scenario {
            label: "rename onto a stale file",
            before: &["alpha"],
            after: &["gamma"],
            carry: &[("alpha", "gamma")],
            removed: &[],
            places: &[
                ("alpha", Place::File("alpha body")),
                ("gamma", Place::File("stale gamma")),
            ],
        },
        Scenario {
            label: "a directory in a place",
            before: &["alpha", "beta"],
            after: &["alpha", "gamma"],
            carry: &[("beta", "gamma")],
            removed: &[],
            places: &[("alpha", Place::File("alpha body")), ("beta", Place::Dir)],
        },
        Scenario {
            label: "rename while the first free name in removed/ is taken",
            before: &["alpha", "beta"],
            after: &["gamma", "beta"],
            carry: &[("alpha", "gamma")],
            removed: &[("alpha", "an earlier alpha")],
            places: &[
                ("alpha", Place::File("alpha body")),
                ("beta", Place::File("beta body")),
            ],
        },
        Scenario {
            label: "nothing to move",
            before: &["alpha"],
            after: &["alpha"],
            carry: &[],
            removed: &[],
            places: &[],
        },
    ];

    fn table_text(names: &[&str]) -> String {
        let table = RolesTable {
            rows: names
                .iter()
                .map(|name| RoleRow {
                    name: (*name).to_owned(),
                    profile: "p".to_owned(),
                    model: None,
                    effort: None,
                })
                .collect(),
            default_role: None,
        };
        prepare_save(&table, |_| true)
            .expect("the table is valid")
            .as_str()
            .to_owned()
    }

    fn names(of: &[&str]) -> HashSet<String> {
        of.iter().map(|name| (*name).to_owned()).collect()
    }

    fn carry_of(sc: &Scenario) -> Vec<PromptCarry> {
        sc.carry
            .iter()
            .map(|(from, to)| PromptCarry {
                from: (*from).to_owned(),
                to: (*to).to_owned(),
            })
            .collect()
    }

    /// Every regular file under `root`, by path relative to it.
    fn snapshot(root: &Path) -> BTreeMap<String, Vec<u8>> {
        fn walk(dir: &Path, root: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries {
                let path = entry.expect("read an entry").path();
                if path.is_dir() {
                    walk(&path, root, out);
                } else {
                    let rel = path
                        .strip_prefix(root)
                        .expect("under the root")
                        .to_string_lossy()
                        .replace('\\', "/");
                    out.insert(rel, std::fs::read(&path).expect("read a file"));
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(root, root, &mut out);
        out
    }

    fn without_record(mut files: BTreeMap<String, Vec<u8>>) -> BTreeMap<String, Vec<u8>> {
        files.remove(&format!("roles/{RECORD_FILE}"));
        files
    }

    /// What is at `path`: nothing, a file's bytes, or a directory (with the
    /// bytes of the one file in it).
    fn fingerprint(path: &Path) -> Option<Vec<u8>> {
        let meta = std::fs::symlink_metadata(path).ok()?;
        if meta.is_dir() {
            let mut out = b"<dir>".to_vec();
            out.extend(std::fs::read(path.join("inner.txt")).unwrap_or_default());
            Some(out)
        } else {
            Some(std::fs::read(path).expect("read a place"))
        }
    }

    fn originals(sc: &Scenario) -> BTreeMap<&'static str, Vec<u8>> {
        sc.places
            .iter()
            .map(|(name, place)| {
                let bytes = match place {
                    Place::File(text) => text.as_bytes().to_vec(),
                    Place::Dir => {
                        let mut out = b"<dir>".to_vec();
                        out.extend(b"inner");
                        out
                    }
                };
                (*name, bytes)
            })
            .collect()
    }

    struct Setup {
        root: TempDir,
        roles_path: PathBuf,
        places: PromptPlaces,
    }

    fn setup(sc: &Scenario) -> Setup {
        let root = TempDir::new("yagura-role-save-unit", "run");
        let roles_path = root.path().join("roles.toml");
        std::fs::write(&roles_path, table_text(sc.before)).expect("write roles.toml");
        let places = PromptPlaces::of_table(&roles_path).expect("the places resolve");
        std::fs::create_dir_all(&places.dirs.leaf_dir).expect("create the prompt folder");
        for (name, place) in sc.places {
            let path = places.place(name);
            match place {
                Place::File(text) => std::fs::write(&path, text).expect("write a prompt"),
                Place::Dir => {
                    std::fs::create_dir(&path).expect("create a directory place");
                    std::fs::write(path.join("inner.txt"), "inner").expect("write inside it");
                }
            }
        }
        if !sc.removed.is_empty() {
            std::fs::create_dir_all(places.removed_dir()).expect("create removed/");
            for (name, text) in sc.removed {
                let leaf = format!("{name}-{}.md", utc_stamp(now()));
                std::fs::write(places.removed_dir().join(leaf), text).expect("write removed/");
            }
        }
        Setup {
            root,
            roles_path,
            places,
        }
    }

    /// Fails the operations whose 1-based numbers are in `fail_at`, after
    /// checking that the table in effect owns every place a row has.
    struct FaultyOps<'a> {
        inner: DiskOps,
        sc: &'a Scenario,
        places: &'a PromptPlaces,
        roles_path: &'a Path,
        fail_at: BTreeSet<usize>,
        count: Cell<usize>,
        log: RefCell<Vec<String>>,
        violations: RefCell<Vec<String>>,
    }

    impl FaultyOps<'_> {
        /// P8: a carry (a file freed from one row's place, put under another
        /// row's name) runs only while the record on disk says `committed`.
        fn check_carry_follows_commit(&self, from: &Path, to_dir: &Path, to_name: &str) {
            let stamp = utc_stamp(now());
            let from_removed = from.parent() == Some(self.places.removed_dir().as_path());
            let leaf = from
                .file_name()
                .and_then(|leaf| leaf.to_str())
                .unwrap_or("");
            let is_carry = from_removed
                && to_dir == self.places.dirs.leaf_dir
                && self.sc.carry.iter().any(|(carried, to)| {
                    to_name == PromptPlaces::file_name(to) && is_removed_leaf(leaf, carried, &stamp)
                });
            if !is_carry {
                return;
            }
            let on_disk = match self.inner.read_record() {
                Ok(RecordRead::Present(record)) => Some(record.stage),
                _ => None,
            };
            if on_disk != Some(Stage::Committed) {
                self.violations.borrow_mut().push(format!(
                    "move_file: {leaf} is carried to {to_name} while the record on disk is {on_disk:?}"
                ));
            }
        }

        /// P5: each row of the table in effect has, at its place, nothing or
        /// a file that belongs to that row.
        fn check_places(&self, what: &str) {
            let text = std::fs::read_to_string(self.roles_path).expect("read roles.toml");
            let old_active = text == table_text(self.sc.before);
            let new_active = text == table_text(self.sc.after);
            if !old_active && !new_active {
                self.violations
                    .borrow_mut()
                    .push(format!("{what}: roles.toml is neither table"));
            }
            let originals = originals(self.sc);
            let own = |name: &str| originals.get(name).map(Vec::as_slice);
            // Rows by name, with every content that may sit at the row's place.
            let mut rows: BTreeMap<&str, Vec<&[u8]>> = BTreeMap::new();
            if old_active {
                for name in self.sc.before {
                    rows.entry(name).or_default().extend(own(name));
                }
            }
            if new_active {
                for name in self.sc.after {
                    let carried_in = self.sc.carry.iter().find(|(_, to)| to == name);
                    let carried_away = self.sc.carry.iter().any(|(from, _)| from == name);
                    let allowed = if let Some((from, _)) = carried_in {
                        own(from)
                    } else if carried_away || !self.sc.before.contains(name) {
                        None
                    } else {
                        own(name)
                    };
                    rows.entry(name).or_default().extend(allowed);
                }
            }
            for (name, allowed) in rows {
                if let Some(held) = fingerprint(&self.places.place(name))
                    && !allowed.contains(&held.as_slice())
                {
                    self.violations
                        .borrow_mut()
                        .push(format!("{what}: the place of {name} holds a foreign file"));
                }
            }
        }

        fn step(&self, what: &str) -> io::Result<()> {
            self.check_places(what);
            let n = self.count.get() + 1;
            self.count.set(n);
            self.log.borrow_mut().push(what.to_owned());
            if self.fail_at.contains(&n) {
                Err(io::Error::other("injected failure"))
            } else {
                Ok(())
            }
        }
    }

    impl SaveOps for FaultyOps<'_> {
        fn places(&self) -> &PromptPlaces {
            self.places
        }

        fn move_file(&self, from: &Path, to_dir: &Path, to_name: &str) -> io::Result<()> {
            self.check_carry_follows_commit(from, to_dir, to_name);
            self.step("move_file")?;
            self.inner.move_file(from, to_dir, to_name)
        }

        fn write_table(&self, content: &str) -> io::Result<()> {
            self.step("write_table")?;
            self.inner.write_table(content)
        }

        fn write_record(&self, record: &SaveRecord) -> io::Result<()> {
            self.step(&format!("write_record({:?})", record.stage))?;
            self.inner.write_record(record)
        }

        fn remove_record(&self) -> io::Result<()> {
            self.step("remove_record")?;
            self.inner.remove_record()
        }

        fn read_record(&self) -> io::Result<RecordRead> {
            self.inner.read_record()
        }

        fn read_table(&self) -> io::Result<TableRead> {
            self.inner.read_table()
        }
    }

    /// The operations of a daemon that stops: from the `crash_at`-th write
    /// on, nothing reaches the disk, and what the save tries afterwards (its
    /// own undoing included) changes nothing.
    struct CrashOps {
        inner: DiskOps,
        crash_at: usize,
        count: Cell<usize>,
    }

    impl CrashOps {
        fn step(&self) -> io::Result<()> {
            let n = self.count.get() + 1;
            self.count.set(n);
            if n >= self.crash_at {
                Err(io::Error::other("the daemon stopped"))
            } else {
                Ok(())
            }
        }
    }

    impl SaveOps for CrashOps {
        fn places(&self) -> &PromptPlaces {
            self.inner.places()
        }

        fn move_file(&self, from: &Path, to_dir: &Path, to_name: &str) -> io::Result<()> {
            self.step()?;
            self.inner.move_file(from, to_dir, to_name)
        }

        fn write_table(&self, content: &str) -> io::Result<()> {
            self.step()?;
            self.inner.write_table(content)
        }

        fn write_record(&self, record: &SaveRecord) -> io::Result<()> {
            self.step()?;
            self.inner.write_record(record)
        }

        fn remove_record(&self) -> io::Result<()> {
            self.step()?;
            self.inner.remove_record()
        }

        fn read_record(&self) -> io::Result<RecordRead> {
            self.inner.read_record()
        }

        fn read_table(&self) -> io::Result<TableRead> {
            self.inner.read_table()
        }
    }

    struct Ran {
        outcome: SaveOutcome,
        log: Vec<String>,
        violations: Vec<String>,
        setup: Setup,
        initial: BTreeMap<String, Vec<u8>>,
    }

    /// The moves and the table of saving `sc`'s new table over its old one.
    fn plan_and_write(sc: &Scenario, setup: &Setup) -> (MovePlan, TableWrite, String) {
        let plan = MovePlan::resolve(
            &setup.places,
            &names(sc.before),
            &names(sc.after),
            &carry_of(sc),
            now(),
        )
        .expect("the plan resolves");
        let table = RolesTable {
            rows: sc
                .after
                .iter()
                .map(|name| RoleRow {
                    name: (*name).to_owned(),
                    profile: "p".to_owned(),
                    model: None,
                    effort: None,
                })
                .collect(),
            default_role: None,
        };
        let write = prepare_save(&table, |_| true).expect("the table is valid");
        let before_text = std::fs::read_to_string(&setup.roles_path).expect("read roles.toml");
        (plan, write, before_text)
    }

    fn run(sc: &Scenario, fail_at: &[usize]) -> Ran {
        let setup = setup(sc);
        let initial = snapshot(setup.root.path());
        let ops = FaultyOps {
            inner: DiskOps::new(&setup.roles_path).expect("build the operations"),
            sc,
            places: &setup.places,
            roles_path: &setup.roles_path,
            fail_at: fail_at.iter().copied().collect(),
            count: Cell::new(0),
            log: RefCell::default(),
            violations: RefCell::default(),
        };
        let (plan, write, before_text) = plan_and_write(sc, &setup);
        let outcome = execute(&ops, &plan, Some(&before_text), &write);
        let log = ops.log.into_inner();
        let violations = ops.violations.into_inner();
        Ran {
            outcome,
            log,
            violations,
            setup,
            initial,
        }
    }

    /// P1: every original place's content is somewhere in `roles/` or
    /// `removed/`, exactly once.
    fn assert_nothing_lost(sc: &Scenario, ran: &Ran, why: &str) {
        let leaf = &ran.setup.places.dirs.leaf_dir;
        let mut found: Vec<Vec<u8>> = Vec::new();
        for dir in [leaf.clone(), ran.setup.places.removed_dir()] {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries {
                let path = entry.expect("read an entry").path();
                let is_prompt = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.ends_with(".md"));
                if is_prompt && let Some(bytes) = fingerprint(&path) {
                    found.push(bytes);
                }
            }
        }
        found.sort();
        let mut expected: Vec<Vec<u8>> = originals(sc).into_values().collect();
        expected.extend(sc.removed.iter().map(|(_, text)| text.as_bytes().to_vec()));
        expected.sort();
        assert_eq!(found, expected, "{}: P1 ({why})", sc.label);
    }

    fn record_exists(ran: &Ran) -> bool {
        ran.setup.places.dirs.leaf_dir.join(RECORD_FILE).exists()
    }

    fn roles_text(ran: &Ran) -> String {
        std::fs::read_to_string(&ran.setup.roles_path).expect("read roles.toml")
    }

    /// P7: what the answer says is in effect is where settling leads (a saved
    /// save settles into what an untroubled one leaves), and settling again
    /// changes nothing. Settles with operations that never fail.
    fn assert_settling_leads_where_the_answer_says(
        sc: &Scenario,
        ran: &Ran,
        golden: &BTreeMap<String, Vec<u8>>,
        label: &str,
    ) {
        let saved = matches!(ran.outcome, SaveOutcome::Saved { .. });
        let ops = FaultyOps {
            inner: DiskOps::new(&ran.setup.roles_path).expect("build the operations"),
            sc,
            places: &ran.setup.places,
            roles_path: &ran.setup.roles_path,
            fail_at: BTreeSet::new(),
            count: Cell::new(0),
            log: RefCell::default(),
            violations: RefCell::default(),
        };
        let first = converge(&ops);
        let expected = table_text(if saved { sc.after } else { sc.before });
        assert_eq!(
            roles_text(ran),
            expected,
            "{label}: P7 (answered {:?}; settling leads elsewhere)",
            ran.outcome
        );
        let settled = snapshot(ran.setup.root.path());
        if saved {
            assert_eq!(
                without_record(settled.clone()),
                without_record(golden.clone()),
                "{label}: P7 (settling a saved save finishes it)"
            );
            assert_eq!(first, Convergence::Settled, "{label}: P7 (settled)");
        }
        let again = converge(&ops);
        assert_eq!(again, first, "{label}: P7 (settling again)");
        assert_eq!(
            snapshot(ran.setup.root.path()),
            settled,
            "{label}: P7 (settling again changes nothing)"
        );
        assert_eq!(
            ops.violations.into_inner(),
            Vec::<String>::new(),
            "{label}: P5/P8 while settling"
        );
    }

    /// Whether the file the scenario carries to row `to` is in `removed/`,
    /// under a name that file's role was freed by.
    fn carried_file_is_in_removed(sc: &Scenario, ran: &Ran, to: &str) -> bool {
        let Some((from, _)) = sc.carry.iter().find(|(_, carried_to)| *carried_to == to) else {
            return false;
        };
        let Some(bytes) = originals(sc).get(from).cloned() else {
            return false;
        };
        let stamp = utc_stamp(now());
        let Ok(entries) = std::fs::read_dir(ran.setup.places.removed_dir()) else {
            return false;
        };
        entries.filter_map(Result::ok).any(|entry| {
            let path = entry.path();
            path.file_name()
                .and_then(|leaf| leaf.to_str())
                .is_some_and(|leaf| is_removed_leaf(leaf, from, &stamp))
                && fingerprint(&path).as_deref() == Some(bytes.as_slice())
        })
    }

    /// The properties every ending shares.
    fn assert_ending(sc: &Scenario, ran: &Ran, golden: &BTreeMap<String, Vec<u8>>, why: &str) {
        let label = format!("{} ({why})", sc.label);
        assert_eq!(ran.violations, Vec::<String>::new(), "{label}: P5");
        assert_nothing_lost(sc, ran, why);
        let now = snapshot(ran.setup.root.path());
        match ran.outcome {
            SaveOutcome::Saved { ref waiting } => {
                assert_eq!(roles_text(ran), table_text(sc.after), "{label}: P4");
                if waiting.is_empty() {
                    assert_eq!(
                        without_record(now),
                        without_record(golden.clone()),
                        "{label}: a saved save leaves what an untroubled one does"
                    );
                } else {
                    assert!(
                        record_exists(ran),
                        "{label}: a save with files waiting keeps its record"
                    );
                    for name in waiting {
                        assert!(
                            fingerprint(&ran.setup.places.place(name)).is_none(),
                            "{label}: the place of {name} is empty"
                        );
                        assert!(
                            carried_file_is_in_removed(sc, ran, name),
                            "{label}: the file waiting for {name} is in removed/"
                        );
                    }
                }
            }
            SaveOutcome::NotSaved { files_left } => {
                assert_eq!(roles_text(ran), table_text(sc.before), "{label}: P4");
                if files_left {
                    assert!(record_exists(ran), "{label}: the record stays");
                } else {
                    assert_eq!(
                        without_record(now),
                        without_record(ran.initial.clone()),
                        "{label}: P6"
                    );
                }
            }
        }
        assert_settling_leads_where_the_answer_says(sc, ran, golden, &label);
    }

    /// The answer of a save that left nothing waiting.
    fn saved_whole() -> SaveOutcome {
        SaveOutcome::Saved {
            waiting: Vec::new(),
        }
    }

    fn golden(sc: &Scenario) -> (BTreeMap<String, Vec<u8>>, Vec<String>) {
        let ran = run(sc, &[]);
        assert_eq!(ran.outcome, saved_whole(), "{}", sc.label);
        assert!(!record_exists(&ran), "{}: no record is left", sc.label);
        assert_eq!(ran.violations, Vec::<String>::new(), "{}: P5", sc.label);
        (snapshot(ran.setup.root.path()), ran.log)
    }

    #[test]
    fn a_single_failure_before_the_commit_point_changes_nothing_and_after_it_saves() {
        for sc in SCENARIOS {
            let (golden, log) = golden(sc);
            // The table's write is the commit point; where the table's bytes do
            // not change, the record's `committed` mark is.
            let commit_op = if table_text(sc.before) == table_text(sc.after) {
                "write_record(Committed)"
            } else {
                "write_table"
            };
            let commit_point = log
                .iter()
                .position(|op| op == commit_op)
                .or_else(|| log.iter().position(|op| op == "write_table"))
                .map(|index| index + 1)
                .expect("the save writes the table");
            let marked_at = log
                .iter()
                .position(|op| op == "write_record(Committed)")
                .map(|index| index + 1);
            for n in 1..=log.len() {
                let ran = run(sc, &[n]);
                let why = format!("op {n} ({}) fails", log[n - 1]);
                assert_ending(sc, &ran, &golden, &why);
                let carried_to: Vec<String> =
                    sc.carry.iter().map(|(_, to)| (*to).to_owned()).collect();
                let expected = if n <= commit_point {
                    SaveOutcome::NotSaved { files_left: false }
                } else {
                    let waiting = match log[n - 1].as_str() {
                        // The save is over but the record's removal.
                        "remove_record" => Vec::new(),
                        // Nothing is carried while the record cannot say so.
                        "write_record(Committed)" => carried_to,
                        // The carries run in order, one move each.
                        _ => {
                            let index = n - marked_at.expect("a record is marked") - 1;
                            vec![carried_to[index].clone()]
                        }
                    };
                    SaveOutcome::Saved { waiting }
                };
                assert_eq!(ran.outcome, expected, "{}: {why}", sc.label);
            }
        }
    }

    #[test]
    fn a_failure_in_the_undoing_ends_in_a_state_that_is_still_safe() {
        for sc in SCENARIOS {
            let (golden, log) = golden(sc);
            for n in 1..=log.len() {
                let first = run(sc, &[n]);
                for m in (n + 1)..=first.log.len() {
                    let ran = run(sc, &[n, m]);
                    let why = format!(
                        "op {n} ({}) then op {m} ({}) fail",
                        first.log[n - 1],
                        first.log[m - 1]
                    );
                    assert_ending(sc, &ran, &golden, &why);
                }
            }
        }
    }

    #[test]
    fn a_save_that_stops_anywhere_is_finished_or_undone_by_settling_and_settling_again_changes_nothing()
     {
        for sc in SCENARIOS {
            let (golden, log) = golden(sc);
            let golden = without_record(golden);
            // The table's write is the commit point; where the table's bytes do
            // not change, the record's `committed` mark is.
            let commit_op = if table_text(sc.before) == table_text(sc.after) {
                "write_record(Committed)"
            } else {
                "write_table"
            };
            let commit_point = log
                .iter()
                .position(|op| op == commit_op)
                .or_else(|| log.iter().position(|op| op == "write_table"))
                .map(|index| index + 1)
                .expect("the save writes the table");
            for n in 1..=log.len() {
                let setup = setup(sc);
                let initial = without_record(snapshot(setup.root.path()));
                let crashing = CrashOps {
                    inner: DiskOps::new(&setup.roles_path).expect("build the operations"),
                    crash_at: n,
                    count: Cell::new(0),
                };
                let (plan, write, before_text) = plan_and_write(sc, &setup);
                execute(&crashing, &plan, Some(&before_text), &write);

                let ops = FaultyOps {
                    inner: DiskOps::new(&setup.roles_path).expect("build the operations"),
                    sc,
                    places: &setup.places,
                    roles_path: &setup.roles_path,
                    fail_at: BTreeSet::new(),
                    count: Cell::new(0),
                    log: RefCell::default(),
                    violations: RefCell::default(),
                };
                let why = format!("the daemon stopped before op {n} ({})", log[n - 1]);
                assert_eq!(converge(&ops), Convergence::Settled, "{}: {why}", sc.label);
                let violations = ops.violations.into_inner();
                let ran = Ran {
                    outcome: saved_whole(),
                    log: Vec::new(),
                    violations,
                    setup,
                    initial: BTreeMap::new(),
                };
                assert_eq!(
                    ran.violations,
                    Vec::<String>::new(),
                    "{}: {why}: P5",
                    sc.label
                );
                assert_nothing_lost(sc, &ran, &why);
                assert!(
                    !record_exists(&ran),
                    "{}: {why}: the record is gone",
                    sc.label
                );
                let settled = without_record(snapshot(ran.setup.root.path()));
                if n > commit_point {
                    assert_eq!(
                        settled, golden,
                        "{}: {why}: past the commit point the save is finished",
                        sc.label
                    );
                } else {
                    assert_eq!(
                        settled, initial,
                        "{}: {why}: before the commit point the save is undone",
                        sc.label
                    );
                }

                let again = DiskOps::new(&ran.setup.roles_path).expect("build the operations");
                assert_eq!(converge(&again), Convergence::Settled);
                assert_eq!(
                    without_record(snapshot(ran.setup.root.path())),
                    settled,
                    "{}: {why}: settling again changes nothing",
                    sc.label
                );
            }
        }
    }

    /// Writes `record` over the one the scenario's save left, with `sc`'s old
    /// table in effect, and settles. With `alpha_freed`, alpha's file is
    /// already in `removed/` under the name the records below give it.
    fn settle_with(
        sc: &Scenario,
        record: &serde_json::Value,
        alpha_freed: bool,
    ) -> (Convergence, Ran) {
        let setup = setup(sc);
        if alpha_freed {
            std::fs::create_dir_all(setup.places.removed_dir()).expect("create removed/");
            std::fs::rename(
                setup.places.place("alpha"),
                setup.places.removed_dir().join("alpha-20261206-225110.md"),
            )
            .expect("free alpha");
        }
        let record_path = setup.places.dirs.leaf_dir.join(RECORD_FILE);
        std::fs::write(&record_path, serde_json::to_vec(record).expect("serialize"))
            .expect("write the record");
        let initial = snapshot(setup.root.path());
        let ops = DiskOps::new(&setup.roles_path).expect("build the operations");
        let converged = converge(&ops);
        let ran = Ran {
            outcome: saved_whole(),
            log: Vec::new(),
            violations: Vec::new(),
            setup,
            initial,
        };
        (converged, ran)
    }

    #[test]
    fn a_record_this_code_could_not_have_written_is_dropped_and_moves_nothing() {
        let sc = &SCENARIOS[0];
        let good = |stage: &str| {
            json!({
                "version": 1,
                "stage": stage,
                "stamp": "20261206-225110",
                "old_roles": table_text(sc.before),
                "new_roles": table_text(sc.after),
                "aside": [{ "name": "alpha", "leaf": "alpha-20261206-225110.md" }],
                "carry": [{ "from": "alpha", "to": "gamma" }]
            })
        };
        let with = |key: &str, value: serde_json::Value| {
            let mut record = good("pending");
            record[key] = value;
            record
        };
        let too_many: Vec<serde_json::Value> = (0..=MAX_RECORD_NAMES)
            .map(|i| json!({ "name": format!("n{i}"), "leaf": format!("n{i}-20261206-225110.md") }))
            .collect();
        let cases = [
            ("a version from the future", with("version", json!(2))),
            ("a stamp that is no time", with("stamp", json!("yesterday"))),
            (
                "more names than a save can touch",
                with("aside", json!(too_many)),
            ),
            (
                "a leaf of another name",
                with(
                    "aside",
                    json!([{ "name": "alpha", "leaf": "beta-20261206-225110.md" }]),
                ),
            ),
            (
                "a leaf with a path",
                with(
                    "aside",
                    json!([{ "name": "alpha", "leaf": "../alpha-20261206-225110.md" }]),
                ),
            ),
            (
                "a carry from a name that was not freed",
                with("carry", json!([{ "from": "beta", "to": "gamma" }])),
            ),
            (
                "a carry onto itself",
                with("carry", json!([{ "from": "alpha", "to": "alpha" }])),
            ),
            ("an array", json!([1, 2, 3])),
        ];
        for (label, record) in cases {
            let (converged, ran) = settle_with(sc, &record, false);
            assert_eq!(converged, Convergence::Settled, "{label}");
            assert!(!record_exists(&ran), "{label}: the record is dropped");
            assert_eq!(
                snapshot(ran.setup.root.path()),
                without_record(ran.initial.clone()),
                "{label}: nothing moved"
            );
        }

        // The same record, well formed, is used (a control for the cases above).
        let (converged, ran) = settle_with(sc, &good("pending"), false);
        assert_eq!(converged, Convergence::Settled);
        assert!(!record_exists(&ran));

        // A record of a stage no save writes is dropped too, though what it
        // names is there to be moved; the same record at a stage a save writes
        // is used and puts the freed file back.
        let (converged, ran) = settle_with(sc, &with("stage", json!("rolling_back")), true);
        assert_eq!(converged, Convergence::Settled, "a stage no save writes");
        assert!(!record_exists(&ran), "a stage no save writes: dropped");
        assert_eq!(
            snapshot(ran.setup.root.path()),
            without_record(ran.initial.clone()),
            "a stage no save writes: nothing moved"
        );
        let (converged, ran) = settle_with(sc, &good("pending"), true);
        assert_eq!(converged, Convergence::Settled);
        assert_eq!(
            std::fs::read(ran.setup.places.place("alpha")).expect("alpha is put back"),
            b"alpha body"
        );

        let setup = setup(sc);
        std::fs::write(setup.places.dirs.leaf_dir.join(RECORD_FILE), b"{ not json")
            .expect("write a broken record");
        let ops = DiskOps::new(&setup.roles_path).expect("build the operations");
        assert_eq!(converge(&ops), Convergence::Settled);
        assert!(!setup.places.dirs.leaf_dir.join(RECORD_FILE).exists());
    }

    #[test]
    fn settling_a_pending_save_leaves_a_file_someone_put_at_the_carry_target() {
        let sc = &SCENARIOS[0];
        let record = json!({
            "version": 1,
            "stage": "pending",
            "stamp": "20261206-225110",
            "old_roles": table_text(sc.before),
            "new_roles": table_text(sc.after),
            "aside": [{ "name": "alpha", "leaf": "alpha-20261206-225110.md" }],
            "carry": [{ "from": "alpha", "to": "gamma" }]
        });
        let setup = setup(sc);
        std::fs::write(setup.places.place("gamma"), "put there by hand").expect("place a file");
        std::fs::write(
            setup.places.dirs.leaf_dir.join(RECORD_FILE),
            serde_json::to_vec(&record).expect("serialize"),
        )
        .expect("write the record");
        let ops = DiskOps::new(&setup.roles_path).expect("build the operations");

        assert_eq!(converge(&ops), Convergence::Settled);

        assert_eq!(
            std::fs::read(setup.places.place("gamma")).expect("the file stays"),
            b"put there by hand"
        );
        assert_eq!(
            std::fs::read(setup.places.place("alpha")).expect("alpha is where it was"),
            b"alpha body"
        );
    }

    fn alpha_record() -> SaveRecord {
        SaveRecord {
            version: RECORD_VERSION,
            stage: Stage::Committed,
            stamp: "20261206-225110".to_owned(),
            old_roles: None,
            new_roles: String::new(),
            aside: vec![Aside {
                name: "alpha".to_owned(),
                leaf: "alpha-20261206-225110.md".to_owned(),
            }],
            carry: vec![CarryMove {
                from: "alpha".to_owned(),
                to: "gamma".to_owned(),
            }],
        }
    }

    #[test]
    fn a_file_waiting_for_its_place_is_counted_the_same_way_going_either_direction() {
        let setup = setup(&SCENARIOS[0]);
        let places = &setup.places;
        let record = alpha_record();
        let waiting = |direction| survey(places, &record, direction).waiting;
        let left = |direction| survey(places, &record, direction).left;
        let freed = places.removed_dir().join("alpha-20261206-225110.md");

        // Nothing was freed: nothing waits, nothing is left.
        for direction in [Direction::Forward, Direction::Backward] {
            assert_eq!(waiting(direction), Vec::<String>::new());
            assert!(!left(direction));
        }

        // Freed, both places empty: the file waits for its place either way
        // (carried to `gamma`, or put back to `alpha`).
        std::fs::create_dir_all(places.removed_dir()).expect("create removed/");
        std::fs::rename(places.place("alpha"), &freed).expect("free alpha");
        assert_eq!(waiting(Direction::Forward), ["gamma"]);
        assert_eq!(waiting(Direction::Backward), ["alpha"]);
        assert!(left(Direction::Forward) && left(Direction::Backward));

        // `gamma` is taken: carrying has nowhere to go, putting back still does.
        std::fs::write(places.place("gamma"), "put there by hand").expect("take gamma");
        assert_eq!(waiting(Direction::Forward), Vec::<String>::new());
        assert!(left(Direction::Forward), "the file stays in removed/");
        assert_eq!(waiting(Direction::Backward), ["alpha"]);

        // `alpha` is taken too: nothing waits, the file stays in removed/.
        std::fs::write(places.place("alpha"), "put there by hand").expect("take alpha");
        assert_eq!(waiting(Direction::Backward), Vec::<String>::new());
        assert!(left(Direction::Backward));

        // Nothing is counted for a record that moves nothing.
        assert_eq!(waiting(Direction::Drop), Vec::<String>::new());
        assert!(!left(Direction::Drop));

        std::fs::remove_file(&freed).expect("remove the freed file");
        for direction in [Direction::Forward, Direction::Backward] {
            assert!(!left(direction));
        }
    }

    /// A place the disk cannot say anything about is counted as waiting, not
    /// as done. Needs a folder the test's user cannot look into, which a user
    /// with every right (root) always can: then there is nothing to measure.
    #[cfg(unix)]
    #[test]
    fn a_place_the_disk_cannot_be_looked_at_counts_as_waiting() {
        use std::os::unix::fs::PermissionsExt;

        let setup = setup(&SCENARIOS[0]);
        let places = &setup.places;
        let record = alpha_record();
        std::fs::create_dir_all(places.removed_dir()).expect("create removed/");
        std::fs::rename(
            places.place("alpha"),
            places.removed_dir().join("alpha-20261206-225110.md"),
        )
        .expect("free alpha");
        let folder = &places.dirs.leaf_dir;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o000))
            .expect("close the folder");
        let blind = std::fs::symlink_metadata(places.removed_dir()).is_err();
        let found = survey(places, &record, Direction::Backward);
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o755))
            .expect("open the folder");
        if !blind {
            return;
        }
        assert_eq!(found.waiting, ["alpha"]);
        assert!(found.left);
    }

    #[test]
    fn the_record_is_written_in_the_documented_form() {
        let root = TempDir::new("yagura-role-save-unit", "record");
        let roles_path = root.path().join("roles.toml");
        let ops = DiskOps::new(&roles_path).expect("build the operations");
        let record = SaveRecord {
            version: RECORD_VERSION,
            stage: Stage::Committed,
            stamp: "20261206-225110".to_owned(),
            old_roles: None,
            new_roles: "schema = 1\n".to_owned(),
            aside: vec![Aside {
                name: "alpha".to_owned(),
                leaf: "alpha-20261206-225110.md".to_owned(),
            }],
            carry: vec![CarryMove {
                from: "alpha".to_owned(),
                to: "gamma".to_owned(),
            }],
        };

        ops.write_record(&record).expect("write the record");

        let path = root.path().join("roles").join(RECORD_FILE);
        let written: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).expect("read the record"))
                .expect("the record is JSON");
        assert_eq!(
            written,
            json!({
                "version": 1,
                "stage": "committed",
                "stamp": "20261206-225110",
                "old_roles": null,
                "new_roles": "schema = 1\n",
                "aside": [{ "name": "alpha", "leaf": "alpha-20261206-225110.md" }],
                "carry": [{ "from": "alpha", "to": "gamma" }]
            })
        );
        let read_back: SaveRecord = serde_json::from_value(written).expect("read it back");
        assert_eq!(read_back, record);
    }
}
