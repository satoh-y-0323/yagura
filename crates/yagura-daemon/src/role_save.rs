//! Saving the role table together with the prompt files the save moves.
//!
//! A save frees the prompt places it touches (into `roles/removed/`), writes
//! `roles.toml`, then carries each renamed row's file to its new name. The
//! table's write is the one commit point; everything before and after it is a
//! move that never replaces anything, so a failure undoes the moves in
//! reverse and the answer says what is in effect.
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
//! `stage` is `pending` (before the table is written), `committed` (the table
//! is written, the files are being carried) or `rolling_back` (a carry failed
//! and the save is being undone). `old_roles` is `null` when there was no
//! `roles.toml`. Each `leaf` is a name in `roles/removed/`.
//!
//! The file operations are behind [`SaveOps`] so a test can fail the n-th one;
//! the product passes [`DiskOps`]. A save that moves nothing writes the table
//! alone and needs no record.
//!
//! A record that is still on disk when no save is running belongs to a save
//! the daemon did not finish. [`converge`] reads it and, from the stage and
//! the table in effect, finishes the carry (`committed`) or undoes the save
//! (`pending`, `rolling_back`); it can run any number of times.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use yagura_protocol::PromptCarry;

use crate::config_file::{ConfigFileError, MAX_CONFIG_FILE_BYTES, read_config_file_up_to};
use crate::config_rewrite::{self, RewriteError};
use crate::role_prompt::{PromptPlaces, free_removed_leaf, utc_stamp};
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

/// How far a save got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Stage {
    Pending,
    Committed,
    RollingBack,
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

/// Whether `leaf` is a name `removed/` gives role `name`'s file at `stamp`:
/// `<name>-<stamp>[-<number>].md`.
fn is_removed_leaf(leaf: &str, name: &str, stamp: &str) -> bool {
    let Some(rest) = leaf
        .strip_prefix(name)
        .and_then(|rest| rest.strip_prefix('-'))
        .and_then(|rest| rest.strip_prefix(stamp))
        .and_then(|rest| rest.strip_suffix(".md"))
    else {
        return false;
    };
    rest.is_empty()
        || rest
            .strip_prefix('-')
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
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
    /// Moves `from` to `to_dir/to_name`, never replacing anything.
    fn move_file(&self, from: &Path, to_dir: &Path, to_name: &str) -> io::Result<()>;
    /// Replaces `roles.toml` with `content`.
    fn write_table(&self, content: &str) -> io::Result<()>;
    /// Puts `roles.toml` back as `previous` (removes it when there was none).
    fn restore_table(&self, previous: Option<&str>) -> io::Result<()>;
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
    /// A file that is no record this code could have written, with why.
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
    fn move_file(&self, from: &Path, to_dir: &Path, to_name: &str) -> io::Result<()> {
        yagura_os::move_config_no_replace(&self.places.dirs.base_dir, from, to_dir, to_name)
    }

    fn write_table(&self, content: &str) -> io::Result<()> {
        self.replace_table(content)
    }

    fn restore_table(&self, previous: Option<&str>) -> io::Result<()> {
        match previous {
            Some(text) => self.replace_table(text),
            None => ignore_not_found(std::fs::remove_file(&self.roles_path)),
        }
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
        ignore_not_found(std::fs::remove_file(
            self.places.dirs.leaf_dir.join(RECORD_FILE),
        ))
    }

    fn read_record(&self) -> io::Result<RecordRead> {
        let path = self.places.dirs.leaf_dir.join(RECORD_FILE);
        let bytes = match read_config_file_up_to(&path, MAX_RECORD_BYTES) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Ok(RecordRead::Absent),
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SaveOutcome {
    /// The new table is in effect and every file is where it belongs.
    Saved,
    /// The old table is in effect. `files_left` is true when some freed files
    /// could not be put back and are in `roles/removed/`.
    NotSaved { files_left: bool },
    /// The new table is in effect but a carried file could not be returned to
    /// `removed/`: it stays where the carry put it or in `removed/`, and the
    /// record stays for the next start to finish.
    Stuck,
}

/// Runs the save of `write` over the moves in `plan`; `previous` is the text
/// of `roles.toml` before the save (`None` when there was none).
///
/// The first failure stops the save and undoes what was done; see
/// [`SaveOutcome`] for what each ending leaves. Blocking.
pub(crate) fn execute(
    ops: &impl SaveOps,
    places: &PromptPlaces,
    plan: &MovePlan,
    previous: Option<&str>,
    write: &TableWrite,
) -> SaveOutcome {
    if plan.is_empty() {
        return match ops.write_table(write.as_str()) {
            Ok(()) => SaveOutcome::Saved,
            Err(err) => {
                tracing::warn!(error = %err, "the role table could not be written");
                SaveOutcome::NotSaved { files_left: false }
            }
        };
    }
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
        return roll_back(ops, places, &record, false);
    }
    for aside in &record.aside {
        if let Err(err) = ops.move_file(&places.place(&aside.name), &removed, &aside.leaf) {
            tracing::warn!(error = %err, "a prompt file could not be freed");
            return roll_back(ops, places, &record, false);
        }
    }
    if let Err(err) = ops.write_table(write.as_str()) {
        tracing::warn!(error = %err, "the role table could not be written");
        return roll_back(ops, places, &record, false);
    }
    record.stage = Stage::Committed;
    if let Err(err) = ops.write_record(&record) {
        tracing::warn!(error = %err, "the save record could not be marked committed");
        return roll_back(ops, places, &record, true);
    }
    for carry in &record.carry {
        let Some(leaf) = record.leaf_of(&carry.from) else {
            continue;
        };
        let moved = ops.move_file(
            &removed.join(leaf),
            &places.dirs.leaf_dir,
            &PromptPlaces::file_name(&carry.to),
        );
        if let Err(err) = moved {
            tracing::warn!(error = %err, "a prompt file could not be carried to its new name");
            record.stage = Stage::RollingBack;
            if let Err(err) = ops.write_record(&record) {
                tracing::warn!(error = %err, "the save record could not be marked rolling back");
                warn_left_in_removed(places, &record);
                return SaveOutcome::Stuck;
            }
            return roll_back(ops, places, &record, true);
        }
    }
    if let Err(err) = ops.remove_record() {
        tracing::warn!(error = %err, "the save record could not be removed");
    }
    SaveOutcome::Saved
}

/// How far [`undo`] got.
enum Undone {
    /// Every carried and freed file is back and the table is as it was.
    All,
    /// Some freed files are still in `removed/` (the others are back).
    FilesLeft,
    /// A carried file or the table could not be put back; nothing after it ran.
    Stuck,
}

/// Undoes a save from what is on disk: carried files go back to `removed/`,
/// the table goes back (when `table_is_new`), and freed files go back to
/// their places. It stops at the first carried file or the table that cannot
/// be put back, since going on would let a row's place hold another row's
/// file; a freed file that cannot be put back does not stop the others. The
/// record is left for the caller.
fn undo(
    ops: &impl SaveOps,
    places: &PromptPlaces,
    record: &SaveRecord,
    table_is_new: bool,
) -> Undone {
    let removed = places.removed_dir();
    // A carry starts only after the record says `committed`, so a record
    // still `pending` has carried nothing and what sits at a `to` is not ours.
    let carried_any = record.stage != Stage::Pending;
    for carry in record.carry.iter().rev().filter(|_| carried_any) {
        let Some(leaf) = record.leaf_of(&carry.from) else {
            continue;
        };
        let carried = places.place(&carry.to);
        // What is at `to` came from a carry only once `to`'s own file has been
        // freed; before that it is `to`'s original and stays.
        let to_freed = match record.leaf_of(&carry.to) {
            Some(to_leaf) => present(&removed.join(to_leaf)),
            None => Ok(true),
        };
        let back = match (present(&carried), present(&removed.join(leaf)), to_freed) {
            (Ok(true), Ok(false), Ok(true)) => ops.move_file(&carried, &removed, leaf),
            (Ok(_), Ok(_), Ok(_)) => continue,
            (Err(err), _, _) | (_, Err(err), _) | (_, _, Err(err)) => Err(err),
        };
        if let Err(err) = back {
            tracing::warn!(
                error = %err,
                from = %carried.display(),
                to = %removed.join(leaf).display(),
                "a carried prompt file could not be put back"
            );
            warn_left_in_removed(places, record);
            return Undone::Stuck;
        }
    }
    if table_is_new && let Err(err) = ops.restore_table(record.old_roles.as_deref()) {
        tracing::warn!(error = %err, "the role table could not be put back");
        warn_left_in_removed(places, record);
        return Undone::Stuck;
    }
    let mut files_left = false;
    for aside in record.aside.iter().rev() {
        let freed = removed.join(&aside.leaf);
        let place = places.place(&aside.name);
        let back = match (present(&freed), present(&place)) {
            (Ok(false), _) => continue,
            (Ok(true), Ok(false)) => ops.move_file(
                &freed,
                &places.dirs.leaf_dir,
                &PromptPlaces::file_name(&aside.name),
            ),
            (Ok(true), Ok(true)) => Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "the place is taken",
            )),
            (Err(err), _) | (_, Err(err)) => Err(err),
        };
        if let Err(err) = back {
            tracing::warn!(
                error = %err,
                from = %freed.display(),
                to = %place.display(),
                "a freed prompt file could not be put back"
            );
            files_left = true;
        }
    }
    if files_left {
        Undone::FilesLeft
    } else {
        Undone::All
    }
}

/// Undoes a save that failed in this process and removes its record once
/// everything is back; see [`undo`].
fn roll_back(
    ops: &impl SaveOps,
    places: &PromptPlaces,
    record: &SaveRecord,
    table_is_new: bool,
) -> SaveOutcome {
    match undo(ops, places, record, table_is_new) {
        Undone::Stuck => SaveOutcome::Stuck,
        Undone::FilesLeft => SaveOutcome::NotSaved { files_left: true },
        Undone::All => {
            if let Err(err) = ops.remove_record() {
                tracing::warn!(error = %err, "the save record could not be removed");
            }
            SaveOutcome::NotSaved { files_left: false }
        }
    }
}

/// Whether a save record is still waiting for the next [`converge`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Convergence {
    /// No record is left: nothing was pending, or it has been settled.
    Settled,
    /// A record is left (the log names the files): a new save must not start.
    Unfinished,
}

/// Settles the save a stopped daemon left, if a record says one was running.
/// Safe to run again after any stop: every step looks at what is on disk
/// before it moves anything, and nothing is replaced.
///
/// The table in effect decides what the record may be used for. A record
/// that is not one this code could have written, or that finds a table the
/// save did not write (the user edited it while the daemon was down), moves
/// nothing and is dropped, the files it named staying in `removed/`. A
/// `committed` record carries each file still in `removed/` to its new name;
/// a `pending` or `rolling_back` one undoes the save. The record is removed
/// last, so a stop in the middle is settled by the next run. Blocking.
pub(crate) fn converge(ops: &impl SaveOps, places: &PromptPlaces) -> Convergence {
    let record = match ops.read_record() {
        Ok(RecordRead::Absent) => return Convergence::Settled,
        Ok(RecordRead::Present(record)) => record,
        Ok(RecordRead::Unusable(why)) => return drop_record(ops, why),
        Err(err) => {
            tracing::warn!(error = %err, "the save record could not be read");
            return Convergence::Unfinished;
        }
    };
    if let Err(why) = record.check() {
        return drop_record(ops, why);
    }
    let table = match ops.read_table() {
        Ok(table) => table,
        Err(err) => {
            tracing::warn!(error = %err, "the role table could not be read to settle a save");
            return Convergence::Unfinished;
        }
    };
    let is_old = match (&table, &record.old_roles) {
        (TableRead::Absent, None) => true,
        (TableRead::Text(text), Some(old)) => text == old,
        _ => false,
    };
    let is_new = matches!(&table, TableRead::Text(text) if *text == record.new_roles);
    if record.stage == Stage::Committed {
        // The table is written before `committed` is, so a committed save
        // finds the new one; anything else was written since.
        if !is_new {
            return drop_record(ops, "a table the save did not write");
        }
        return finish(ops, places, &record);
    }
    if !is_old && !is_new {
        return drop_record(ops, "a table the save did not write");
    }
    match undo(ops, places, &record, is_new) {
        Undone::All => remove_settled_record(ops),
        Undone::FilesLeft | Undone::Stuck => Convergence::Unfinished,
    }
}

/// Carries every file of a `committed` record that is still in `removed/` to
/// its new name, then removes the record.
fn finish(ops: &impl SaveOps, places: &PromptPlaces, record: &SaveRecord) -> Convergence {
    let removed = places.removed_dir();
    for carry in &record.carry {
        let Some(leaf) = record.leaf_of(&carry.from) else {
            continue;
        };
        let from = removed.join(leaf);
        let to = places.place(&carry.to);
        let moved = match (present(&from), present(&to)) {
            (Ok(false), _) => continue,
            (Ok(true), Ok(false)) => ops.move_file(
                &from,
                &places.dirs.leaf_dir,
                &PromptPlaces::file_name(&carry.to),
            ),
            (Ok(true), Ok(true)) => {
                tracing::warn!(
                    from = %from.display(),
                    to = %to.display(),
                    "a prompt file is not carried: its new place is taken"
                );
                continue;
            }
            (Err(err), _) | (_, Err(err)) => Err(err),
        };
        if let Err(err) = moved {
            tracing::warn!(
                error = %err,
                from = %from.display(),
                to = %to.display(),
                "a prompt file could not be carried to its new name"
            );
            return Convergence::Unfinished;
        }
    }
    remove_settled_record(ops)
}

fn remove_settled_record(ops: &impl SaveOps) -> Convergence {
    match ops.remove_record() {
        Ok(()) => Convergence::Settled,
        Err(err) => {
            tracing::warn!(error = %err, "the save record could not be removed");
            Convergence::Unfinished
        }
    }
}

/// Drops a record that is not to be used. Nothing it names is touched, so
/// the freed files stay in `removed/`.
fn drop_record(ops: &impl SaveOps, why: &str) -> Convergence {
    tracing::warn!(
        reason = why,
        "an earlier save record cannot be used and is dropped; the files it freed stay in roles/removed/"
    );
    remove_settled_record(ops)
}

/// Names, in the log, each freed file that is still in `removed/` and the
/// place it belongs to.
fn warn_left_in_removed(places: &PromptPlaces, record: &SaveRecord) {
    let removed = places.removed_dir();
    for aside in &record.aside {
        let freed = removed.join(&aside.leaf);
        if present(&freed).unwrap_or(true) {
            tracing::warn!(
                from = %freed.display(),
                to = %places.place(&aside.name).display(),
                "a prompt file is still in removed/"
            );
        }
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
    }

    const SCENARIOS: &[Scenario] = &[
        Scenario {
            label: "rename",
            before: &["alpha", "beta"],
            after: &["gamma", "beta"],
            carry: &[("alpha", "gamma")],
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
            places: &[("alpha", Place::File("alpha body")), ("beta", Place::Dir)],
        },
        Scenario {
            label: "nothing to move",
            before: &["alpha"],
            after: &["alpha"],
            carry: &[],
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
        fn move_file(&self, from: &Path, to_dir: &Path, to_name: &str) -> io::Result<()> {
            self.step("move_file")?;
            self.inner.move_file(from, to_dir, to_name)
        }

        fn write_table(&self, content: &str) -> io::Result<()> {
            self.step("write_table")?;
            self.inner.write_table(content)
        }

        fn restore_table(&self, previous: Option<&str>) -> io::Result<()> {
            self.step("restore_table")?;
            self.inner.restore_table(previous)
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
        fn move_file(&self, from: &Path, to_dir: &Path, to_name: &str) -> io::Result<()> {
            self.step()?;
            self.inner.move_file(from, to_dir, to_name)
        }

        fn write_table(&self, content: &str) -> io::Result<()> {
            self.step()?;
            self.inner.write_table(content)
        }

        fn restore_table(&self, previous: Option<&str>) -> io::Result<()> {
            self.step()?;
            self.inner.restore_table(previous)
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
            UNIX_EPOCH + Duration::from_secs(1_709_251_199),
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
        let outcome = execute(&ops, &setup.places, &plan, Some(&before_text), &write);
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
        expected.sort();
        assert_eq!(found, expected, "{}: P1 ({why})", sc.label);
    }

    fn record_exists(ran: &Ran) -> bool {
        ran.setup.places.dirs.leaf_dir.join(RECORD_FILE).exists()
    }

    fn roles_text(ran: &Ran) -> String {
        std::fs::read_to_string(&ran.setup.roles_path).expect("read roles.toml")
    }

    /// The properties every ending shares.
    fn assert_ending(sc: &Scenario, ran: &Ran, golden: &BTreeMap<String, Vec<u8>>, why: &str) {
        let label = format!("{} ({why})", sc.label);
        assert_eq!(ran.violations, Vec::<String>::new(), "{label}: P5");
        assert_nothing_lost(sc, ran, why);
        let now = snapshot(ran.setup.root.path());
        match ran.outcome {
            SaveOutcome::Saved => {
                assert_eq!(roles_text(ran), table_text(sc.after), "{label}: P4");
                assert_eq!(
                    without_record(now),
                    without_record(golden.clone()),
                    "{label}: a saved save leaves what an untroubled one does"
                );
            }
            SaveOutcome::Stuck => {
                assert_eq!(roles_text(ran), table_text(sc.after), "{label}: P4");
                assert!(record_exists(ran), "{label}: a stuck save keeps its record");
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
    }

    fn golden(sc: &Scenario) -> (BTreeMap<String, Vec<u8>>, Vec<String>) {
        let ran = run(sc, &[]);
        assert_eq!(ran.outcome, SaveOutcome::Saved, "{}", sc.label);
        assert!(!record_exists(&ran), "{}: no record is left", sc.label);
        assert_eq!(ran.violations, Vec::<String>::new(), "{}: P5", sc.label);
        (snapshot(ran.setup.root.path()), ran.log)
    }

    #[test]
    fn every_single_failure_changes_nothing_or_only_loses_the_last_cleanup() {
        for sc in SCENARIOS {
            let (golden, log) = golden(sc);
            for n in 1..=log.len() {
                let ran = run(sc, &[n]);
                let why = format!("op {n} ({}) fails", log[n - 1]);
                assert_ending(sc, &ran, &golden, &why);
                let last_cleanup = n == log.len() && log[n - 1] == "remove_record";
                if last_cleanup {
                    assert_eq!(ran.outcome, SaveOutcome::Saved, "{}: {why}", sc.label);
                } else {
                    assert_eq!(
                        ran.outcome,
                        SaveOutcome::NotSaved { files_left: false },
                        "{}: {why}",
                        sc.label
                    );
                }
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
    fn a_failed_carry_marks_the_record_before_it_undoes_anything() {
        let sc = &SCENARIOS[0];
        let (_, log) = golden(sc);
        let carry_move = log
            .iter()
            .rposition(|op| op == "move_file")
            .expect("the save carries a file");
        let ran = run(sc, &[carry_move + 1]);
        let marked = ran
            .log
            .iter()
            .position(|op| op == "write_record(RollingBack)")
            .expect("the record is marked rolling back");
        let restored = ran
            .log
            .iter()
            .position(|op| op == "restore_table")
            .expect("the table is put back");
        assert!(marked < restored, "{:?}", ran.log);
    }

    #[test]
    fn a_save_that_stops_anywhere_is_finished_or_undone_by_settling_and_settling_again_changes_nothing()
     {
        for sc in SCENARIOS {
            let (golden, log) = golden(sc);
            let golden = without_record(golden);
            for n in 1..=log.len() {
                let setup = setup(sc);
                let initial = without_record(snapshot(setup.root.path()));
                let crashing = CrashOps {
                    inner: DiskOps::new(&setup.roles_path).expect("build the operations"),
                    crash_at: n,
                    count: Cell::new(0),
                };
                let (plan, write, before_text) = plan_and_write(sc, &setup);
                execute(&crashing, &setup.places, &plan, Some(&before_text), &write);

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
                assert_eq!(
                    converge(&ops, &setup.places),
                    Convergence::Settled,
                    "{}: {why}",
                    sc.label
                );
                let violations = ops.violations.into_inner();
                let ran = Ran {
                    outcome: SaveOutcome::Saved,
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
                assert!(
                    settled == initial || settled == golden,
                    "{}: {why}: neither the old state nor the saved one",
                    sc.label
                );

                let again = DiskOps::new(&ran.setup.roles_path).expect("build the operations");
                assert_eq!(converge(&again, &ran.setup.places), Convergence::Settled);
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
    /// table in effect, and settles.
    fn settle_with(sc: &Scenario, record: &serde_json::Value) -> (Convergence, Ran) {
        let setup = setup(sc);
        let record_path = setup.places.dirs.leaf_dir.join(RECORD_FILE);
        std::fs::write(&record_path, serde_json::to_vec(record).expect("serialize"))
            .expect("write the record");
        let initial = snapshot(setup.root.path());
        let ops = DiskOps::new(&setup.roles_path).expect("build the operations");
        let converged = converge(&ops, &setup.places);
        let ran = Ran {
            outcome: SaveOutcome::Saved,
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
            let (converged, ran) = settle_with(sc, &record);
            assert_eq!(converged, Convergence::Settled, "{label}");
            assert!(!record_exists(&ran), "{label}: the record is dropped");
            assert_eq!(
                snapshot(ran.setup.root.path()),
                without_record(ran.initial.clone()),
                "{label}: nothing moved"
            );
        }

        // The same record, well formed, is used (a control for the cases above).
        let (converged, ran) = settle_with(sc, &good("pending"));
        assert_eq!(converged, Convergence::Settled);
        assert!(!record_exists(&ran));

        let setup = setup(sc);
        std::fs::write(setup.places.dirs.leaf_dir.join(RECORD_FILE), b"{ not json")
            .expect("write a broken record");
        let ops = DiskOps::new(&setup.roles_path).expect("build the operations");
        assert_eq!(converge(&ops, &setup.places), Convergence::Settled);
        assert!(!setup.places.dirs.leaf_dir.join(RECORD_FILE).exists());
    }

    #[test]
    fn a_rolling_back_save_whose_only_carry_cannot_be_put_back_is_stuck_and_keeps_the_new_table() {
        // One carry (alpha to gamma) already landed; the first move of the
        // undoing, the carry's own return, fails.
        let sc = &SCENARIOS[0];
        let setup = setup(sc);
        let removed = setup.places.removed_dir();
        std::fs::create_dir_all(&removed).expect("create removed/");
        std::fs::rename(setup.places.place("alpha"), setup.places.place("gamma"))
            .expect("carry alpha to gamma");
        std::fs::write(&setup.roles_path, table_text(sc.after)).expect("write the new table");
        let record = json!({
            "version": 1,
            "stage": "rolling_back",
            "stamp": "20261206-225110",
            "old_roles": table_text(sc.before),
            "new_roles": table_text(sc.after),
            "aside": [{ "name": "alpha", "leaf": "alpha-20261206-225110.md" }],
            "carry": [{ "from": "alpha", "to": "gamma" }]
        });
        let record_path = setup.places.dirs.leaf_dir.join(RECORD_FILE);
        std::fs::write(
            &record_path,
            serde_json::to_vec(&record).expect("serialize"),
        )
        .expect("write the record");
        let ops = FaultyOps {
            inner: DiskOps::new(&setup.roles_path).expect("build the operations"),
            sc,
            places: &setup.places,
            roles_path: &setup.roles_path,
            fail_at: BTreeSet::from([1]),
            count: Cell::new(0),
            log: RefCell::default(),
            violations: RefCell::default(),
        };
        assert_eq!(converge(&ops, &setup.places), Convergence::Unfinished);
        assert_eq!(
            std::fs::read_to_string(&setup.roles_path).expect("read roles.toml"),
            table_text(sc.after),
            "the table is not put back over a carry that stayed"
        );
        assert_eq!(
            ops.log.into_inner(),
            ["move_file"],
            "nothing runs after the failed return"
        );
        assert!(record_path.exists(), "the record stays");
        assert_eq!(
            std::fs::read(setup.places.place("gamma")).expect("read gamma"),
            b"alpha body"
        );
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

        assert_eq!(converge(&ops, &setup.places), Convergence::Settled);

        assert_eq!(
            std::fs::read(setup.places.place("gamma")).expect("the file stays"),
            b"put there by hand"
        );
        assert_eq!(
            std::fs::read(setup.places.place("alpha")).expect("alpha is where it was"),
            b"alpha body"
        );
    }

    #[test]
    fn the_record_is_written_in_the_documented_form() {
        let root = TempDir::new("yagura-role-save-unit", "record");
        let roles_path = root.path().join("roles.toml");
        let ops = DiskOps::new(&roles_path).expect("build the operations");
        let record = SaveRecord {
            version: RECORD_VERSION,
            stage: Stage::RollingBack,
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
                "stage": "rolling_back",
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
