//! Taking back, as a daemon starts, the windows a previous daemon of its
//! instance left running, and removing the files of a holder that is gone.
//!
//! The start has two steps. Before the daemon accepts connections, the holders'
//! records, and whether the processes they name still run, decide which
//! windows are still there: each window whose holder runs (or whose holder the
//! OS cannot tell about) is registered at once, not connected and `Unknown`,
//! with the values its row keeps, or, without a row, with only its id until
//! its holder's launch record gives the values back. A window whose holder is
//! gone becomes `lost`, a restore candidate, and its holder's files are
//! removed. A `lost` row an earlier start offered is removed before the step
//! judges, once its holder's record is gone ([`expire_offered_candidates`]);
//! a record a `lost` row still has is cleared by the step without signalling
//! or waiting for anything ([`clear_lost_record`]). What the start sweeps away
//! afterwards is decided by the [`Remaining`] windows this step
//! returns. Once the daemon accepts
//! connections, each window's own link lets itself into its holder; no window
//! waits for another, and nothing waits for them all.

use std::collections::{BTreeSet, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rusqlite::types::Value;
use rusqlite::{Connection, TransactionBehavior, params};
use tokio::sync::watch;
use yagura_os::{Liveness, ProcessHandle, ProcessStart};
use yagura_protocol::holder::{
    HolderRecord, holder_record_path, is_plain_window_id, read_holder_record,
};

use crate::parcel_store::KeptReports;
use crate::sql::FixedSql;
use crate::store::StoreError;
use crate::window::WindowRegistry;
use crate::window_table::{RowState, StoredWindow, text_of};

/// The names of one holder's files.
pub(crate) struct HolderFiles<'a> {
    /// The instance argument the holder was started with: its id, empty for
    /// the default instance.
    // Read only where a holder's endpoint is a file to remove (Unix).
    #[cfg_attr(windows, allow(dead_code))]
    pub(crate) instance: &'a OsStr,
    pub(crate) holders_dir: &'a Path,
    pub(crate) window_id: &'a str,
}

#[cfg(unix)]
impl HolderFiles<'_> {
    fn to_owned(&self) -> OwnedHolderFiles {
        OwnedHolderFiles {
            instance: self.instance.to_owned(),
            holders_dir: self.holders_dir.to_owned(),
            window_id: self.window_id.to_owned(),
        }
    }
}

/// [`HolderFiles`] owned, to be carried to a thread of their own.
#[cfg(unix)]
struct OwnedHolderFiles {
    instance: std::ffi::OsString,
    holders_dir: PathBuf,
    window_id: String,
}

#[cfg(unix)]
impl OwnedHolderFiles {
    fn borrow(&self) -> HolderFiles<'_> {
        HolderFiles {
            instance: &self.instance,
            holders_dir: &self.holders_dir,
            window_id: &self.window_id,
        }
    }
}

/// What follows the known end of a window's holder, the same for the three
/// ways it is known to have ended (closed, killed here, or found gone): on
/// Unix, on a thread of its own, the holder's endpoint lock is taken once
/// every process holding it
/// (the holder and its watcher) has let it go; under that lock a record still
/// there has the child's tree ended from outside it, without waiting for any
/// of it, and the holder's files are removed. `keep` is held until then.
/// Nothing is waited for here: the caller has published what the window's
/// end makes known first.
///
/// The lock's wait has no bound and is never repeated: the kernel wakes it as
/// the last holder of the lock closes it. A watcher stopped from outside
/// keeps it, and the files, until it goes on (and removes them itself) or
/// dies. Paths are derived from the holders directory and the window id;
/// a record naming another endpoint, or that is a link, is left in place.
pub(crate) fn finish_after_holder<K: Send + 'static>(files: &HolderFiles<'_>, keep: K) {
    #[cfg(unix)]
    {
        let owned = files.to_owned();
        let started = std::thread::Builder::new()
            .name("holder-release".to_owned())
            .spawn(move || {
                finish_under_lock(&owned.borrow());
                drop(keep);
            });
        if let Err(error) = started {
            tracing::warn!(
                window_id = files.window_id,
                %error,
                "cannot start the thread that ends a gone holder's window; its files are left for \
                 the next start"
            );
        }
    }
    #[cfg(not(unix))]
    {
        // The holder's job ended the child's tree with it, and no lock guards
        // the record.
        remove_record_file(files);
        drop(keep);
    }
}

/// Removes the record of a holder's window unless it is a link: with no lock
/// to guard it (Windows), the record is all a holder leaves.
#[cfg(not(unix))]
fn remove_record_file(files: &HolderFiles<'_>) {
    if let Ok(record_path) = holder_record_path(files.holders_dir, files.window_id)
        && record_is_removable(files.window_id, &record_path)
        && let Err(error) = std::fs::remove_file(&record_path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(
            window_id = files.window_id,
            %error,
            "cannot remove a window holder's record"
        );
    }
}

/// Clears the files a `lost` row's holder left, for a holder that may still
/// run: `lost` only says the window is not taken back, so nothing is
/// signalled, nothing is waited for, and no thread is started.
///
/// On Unix the endpoint lock is tried, not waited for. Held, nothing is
/// removed, and the record keeps the row on offer at every start until the
/// lock is let go. The same holds when the record names another window or
/// endpoint or cannot be read, which only a record rewritten by the same
/// user does. Taken, the record, the socket and the lock file are removed.
/// On Windows the record is removed.
pub(crate) fn clear_lost_record(files: &HolderFiles<'_>) {
    #[cfg(unix)]
    clear_lost_record_under_lock(files);
    #[cfg(not(unix))]
    remove_record_file(files);
}

#[cfg(unix)]
fn clear_lost_record_under_lock(files: &HolderFiles<'_>) {
    use yagura_os::OsError;
    use yagura_os::platform_unix::lock_endpoint;

    let window_id = files.window_id;
    let Some(paths) = HolderPaths::with_files_left(files) else {
        return;
    };
    let lock = match lock_endpoint(paths.socket()) {
        Ok(lock) => lock,
        Err(OsError::EndpointHeld(_)) => {
            tracing::info!(
                window_id,
                "a lost window's holder files are in use; they are left for the next start"
            );
            return;
        }
        Err(error) => {
            tracing::warn!(window_id, %error, "cannot take a lost window's endpoint lock");
            return;
        }
    };
    if !record_is_removable(window_id, &paths.record_path) {
        return;
    }
    match read_record_naming(files, &paths.endpoint) {
        Ok(_) => {}
        Err(RecordProblem::Foreign) => return,
        Err(RecordProblem::Unreadable(error)) => {
            tracing::warn!(
                window_id,
                %error,
                "cannot read a window holder's record; its files are left in place"
            );
            return;
        }
    }
    remove_files_under_lock(window_id, &paths, lock);
}

/// The files a holder leaves: its record, and the endpoint's socket and lock
/// file. Derived from the holders directory and the window id, never read from
/// the record.
#[cfg(unix)]
struct HolderPaths {
    record_path: PathBuf,
    endpoint: String,
    lock_path: PathBuf,
}

#[cfg(unix)]
impl HolderPaths {
    /// The paths of `files`' holder, when any of the three is still there:
    /// taking the lock creates its file, so nothing is locked when nothing is left.
    fn with_files_left(files: &HolderFiles<'_>) -> Option<Self> {
        let record_path = holder_record_path(files.holders_dir, files.window_id).ok()?;
        let endpoint = derived_endpoint(files)?;
        let lock_path = yagura_os::platform_unix::endpoint_lock_path(Path::new(&endpoint));
        let paths = Self {
            record_path,
            endpoint,
            lock_path,
        };
        [
            paths.record_path.as_path(),
            paths.socket(),
            paths.lock_path.as_path(),
        ]
        .iter()
        .any(|path| std::fs::symlink_metadata(path).is_ok())
        .then_some(paths)
    }

    fn socket(&self) -> &Path {
        Path::new(&self.endpoint)
    }
}

/// Why a holder's record is not one to act on.
#[cfg(unix)]
enum RecordProblem {
    /// It names another window or endpoint (already logged).
    Foreign,
    Unreadable(std::io::Error),
}

/// The record `files`' holder left, when there is one and it names this window
/// and `endpoint`; `Ok(None)` when it is gone.
#[cfg(unix)]
fn read_record_naming(
    files: &HolderFiles<'_>,
    endpoint: &str,
) -> Result<Option<HolderRecord>, RecordProblem> {
    let window_id = files.window_id;
    match read_holder_record(files.holders_dir, window_id, yagura_os::open_regular_file) {
        Ok(record) if record.window_id != window_id || record.endpoint != endpoint => {
            tracing::warn!(
                window_id,
                "a window holder's record names another window or endpoint; its files are left in \
                 place"
            );
            Err(RecordProblem::Foreign)
        }
        Ok(record) => Ok(Some(record)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(RecordProblem::Unreadable(error)),
    }
}

/// Removes the holder's files while `lock` is held, unless its endpoint is
/// something other than a socket.
#[cfg(unix)]
fn remove_files_under_lock(
    window_id: &str,
    paths: &HolderPaths,
    lock: yagura_os::platform_unix::EndpointLock,
) {
    use std::os::unix::fs::FileTypeExt as _;

    if std::fs::symlink_metadata(paths.socket()).is_ok_and(|meta| !meta.file_type().is_socket()) {
        tracing::warn!(
            window_id,
            "a window holder's endpoint is not a socket; its files are left in place"
        );
        return;
    }
    if let Err(error) = yagura_os::platform_unix::remove_endpoint_files_under_lock(
        &paths.record_path,
        paths.socket(),
        &paths.lock_path,
    ) {
        tracing::warn!(window_id, %error, "cannot remove a window holder's files");
    }
    drop(lock);
}

/// Whether the record at `record_path` may be removed: it is not a link.
fn record_is_removable(window_id: &str, record_path: &Path) -> bool {
    match std::fs::symlink_metadata(record_path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            tracing::warn!(
                window_id,
                "a window holder's record is a link; it is left in place"
            );
            false
        }
        Ok(_) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        Err(error) => {
            tracing::warn!(window_id, %error, "cannot read a window holder's record");
            false
        }
    }
}

/// Blocking, without a bound: see [`finish_after_holder`].
#[cfg(unix)]
fn finish_under_lock(files: &HolderFiles<'_>) {
    use yagura_os::platform_unix::lock_endpoint_blocking;

    let window_id = files.window_id;
    let Some(paths) = HolderPaths::with_files_left(files) else {
        return;
    };
    let lock = match lock_endpoint_blocking(paths.socket()) {
        Ok(Some(lock)) => lock,
        // Its last holder removed the lock file on the way out, after the rest.
        Ok(None) => return,
        Err(error) => {
            tracing::warn!(window_id, %error, "cannot take a gone holder's endpoint lock");
            return;
        }
    };
    if !record_is_removable(window_id, &paths.record_path) {
        return;
    }
    match read_record_naming(files, &paths.endpoint) {
        Ok(Some(record)) => end_recorded_tree(window_id, &record),
        Ok(None) => {}
        Err(RecordProblem::Foreign) => return,
        Err(RecordProblem::Unreadable(error)) => {
            tracing::warn!(window_id, %error, "cannot read a window holder's record");
        }
    }
    remove_files_under_lock(window_id, &paths, lock);
}

/// The endpoint a window's holder serves, derived from the instance, the
/// user and the holders directory, never read from its record.
#[cfg(unix)]
fn derived_endpoint(files: &HolderFiles<'_>) -> Option<String> {
    use yagura_os::PeerAuth as _;

    let instance = (!files.instance.is_empty()).then_some(files.instance);
    let derived = yagura_os::resolve_instance_from(instance)
        .map_err(|error| error.to_string())
        .and_then(|namespace| {
            let user_id = yagura_os::PlatformIpc::default()
                .current_user_id()
                .map_err(|error| error.to_string())?;
            yagura_os::holder_endpoint(&user_id, &namespace, files.holders_dir, files.window_id)
                .map_err(|error| error.to_string())
        });
    match derived {
        Ok(endpoint) => Some(endpoint),
        Err(error) => {
            tracing::warn!(
                window_id = files.window_id,
                %error,
                "cannot name a window holder's endpoint"
            );
            None
        }
    }
}

/// A window whose holder may still run, as its record and the table name it.
pub(crate) struct Survivor {
    pub(crate) window_id: String,
    /// The window's row; `None` when the table has none for it.
    pub(crate) stored: Option<StoredWindow>,
    pub(crate) record: HolderRecord,
    /// The holder's process; `None` when the OS would not tell whether it
    /// runs, which is not taken for gone.
    pub(crate) holder: Option<ProcessHandle>,
    /// The window's credentials folder with the slot it records, which the
    /// window taken back owns.
    pub(crate) credentials: Option<crate::window::FoundFolder>,
}

/// The windows the first step of a start found still there: what the
/// start-up sweep keeps of theirs, while it clears what names any other
/// window.
#[derive(Debug, Default, Clone)]
pub struct Remaining {
    /// Windows whose holder runs or cannot be told about: taken back, being
    /// taken back, or left as they are.
    running: BTreeSet<String>,
    /// Windows whose row is `lost`: the restore candidates.
    lost: BTreeSet<String>,
}

impl Remaining {
    /// Whether the credentials file of `window_id` is kept: only a window
    /// whose holder may still run can use it.
    #[must_use]
    pub fn keeps_credentials_of(&self, window_id: &str) -> bool {
        self.running.contains(window_id)
    }

    /// Every window that remains, running or lost, in id order: whose plan
    /// ownership, task bindings and pending deliveries are kept.
    #[must_use]
    pub fn window_ids(&self) -> Vec<String> {
        self.running.union(&self.lost).cloned().collect()
    }

    /// Every row's window counted as remaining as it is, for a start that
    /// cannot judge any of them.
    fn unjudged(rows: &[StoredWindow]) -> Self {
        let mut remaining = Self::default();
        for row in rows {
            let ids = if row.state == RowState::Lost {
                &mut remaining.lost
            } else {
                &mut remaining.running
            };
            ids.insert(row.window_id.clone());
        }
        remaining
    }
}

/// The first step of the start: judges every window a previous daemon of the
/// instance left from its row and its holder's record, before the daemon
/// accepts connections. A window whose holder runs is registered, not
/// connected and `Unknown`, and its link lets itself into the holder once
/// `begin` turns `true`; a window whose holder is gone becomes `lost` and its
/// holder's files are removed, and those a `lost` row still has are cleared
/// without signalling or waiting for anything; an `opening` row whose holder
/// never started the child is removed. Returns the windows that remain.
///
/// # Errors
///
/// The judgment of the holders' records panicked: no window was judged, and the
/// start must not go on as if none were left.
pub async fn take_back_windows(
    registry: &Arc<WindowRegistry>,
    begin: watch::Receiver<bool>,
) -> Result<Remaining, tokio::task::JoinError> {
    let table = registry.window_table();
    let rows = match &table {
        Some(table) => table.rows().await,
        None => Vec::new(),
    };
    let unjudged = Remaining::unjudged(&rows);
    let Some(context) = registry.take_back_context() else {
        // Holders end with this daemon, so no record tells whether a row's
        // window still runs; every row stays as it is.
        return Ok(unjudged);
    };
    let credentials_dir = registry.config().mcp_config_dir.clone();
    let context_files = (context.instance.clone(), context.holders_dir.clone());
    #[cfg(feature = "fault-injection")]
    let faults = registry.config().faults.clone();
    let judged = tokio::task::spawn_blocking(move || {
        let judge = Judge {
            holders_dir: &context.holders_dir,
            instance: &context.instance,
            #[cfg(feature = "fault-injection")]
            faults: &faults,
        };
        let mut judged = judge.all(rows);
        if let Some(dir) = credentials_dir {
            give_credentials(&mut judged.survivors, &dir);
        }
        for window_id in &judged.lost_records {
            isolated(window_id, || {
                clear_lost_record(&HolderFiles {
                    instance: &context.instance,
                    holders_dir: &context.holders_dir,
                    window_id,
                });
            });
        }
        judged
    })
    .await?;
    if let Some(table) = &table {
        table
            .settle_start(judged.lost.clone(), judged.removed.clone())
            .await;
    }
    finish_gone_once_accepting(context_files, judged.gone, begin.clone());
    let mut remaining = Remaining {
        running: judged.left.into_iter().collect(),
        lost: judged.lost.into_iter().chain(judged.already_lost).collect(),
    };
    for survivor in judged.survivors {
        let window_id = survivor.window_id.clone();
        remaining.running.insert(window_id.clone());
        match registry.take_back(survivor, begin.clone()).await {
            Ok(()) => tracing::info!(window_id, "taking the window back"),
            Err(error) => {
                tracing::warn!(window_id, %error, "cannot take the window back; it is left as it is");
            }
        }
    }
    Ok(remaining)
}

/// The reports the store kept for each window taken back, read once as the
/// daemon starts; a `lost` window's stay in the store until its row is
/// removed, at the start after the one that offered it. A window's inbox
/// reads its own parcels as it is built.
pub(crate) async fn kept_reports(registry: &WindowRegistry) -> Vec<(String, KeptReports)> {
    let Some(store) = registry.parcel_store() else {
        return Vec::new();
    };
    let mut kept = Vec::new();
    for info in registry.list() {
        let reports = store.load_reports(&info.window_id).await;
        if reports.places.is_some() {
            kept.push((info.window_id, reports));
        }
    }
    kept
}

/// What judging the rows and records came to.
#[derive(Default)]
struct Judged {
    /// Windows whose holder runs or cannot be told about, to take back.
    survivors: Vec<Survivor>,
    /// Rows to mark `lost`: their holder is gone.
    lost: Vec<String>,
    /// Rows already `lost`.
    already_lost: Vec<String>,
    /// `opening` rows to remove: their window never started.
    removed: Vec<String>,
    /// Rows left as they are, since their record could not be read.
    left: Vec<String>,
    /// Windows whose holder is gone: what follows whose end is left until the
    /// daemon accepts connections.
    gone: Vec<String>,
    /// Windows whose row is `lost` and still has the record of a holder that
    /// may run: cleared at once, as there is no end to publish first.
    lost_records: Vec<String>,
}

impl Judged {
    /// A record no row names whose holder cannot be judged: its window is left
    /// as it is, if the record's name is a window's.
    fn leave_rowless(&mut self, window_id: String) {
        if is_plain_window_id(&window_id) {
            self.left.push(window_id);
        }
    }

    fn absorb(&mut self, other: Judged) {
        self.survivors.extend(other.survivors);
        self.lost.extend(other.lost);
        self.already_lost.extend(other.already_lost);
        self.removed.extend(other.removed);
        self.left.extend(other.left);
        self.gone.extend(other.gone);
        self.lost_records.extend(other.lost_records);
    }
}

/// Runs one window's step so that a panic in it stays with that window: the
/// caller falls back to the classification of a window it could not judge
/// instead of failing the whole start. `None` after a panic.
fn isolated<T>(window_id: &str, step: impl FnOnce() -> T + std::panic::UnwindSafe) -> Option<T> {
    match std::panic::catch_unwind(step) {
        Ok(value) => Some(value),
        Err(payload) => {
            let reason = payload
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                .unwrap_or("unknown panic");
            tracing::warn!(
                window_id,
                reason,
                "judging a window panicked; it is left as it is"
            );
            None
        }
    }
}

/// Whether a record's holder runs.
enum Holder {
    Gone,
    /// It runs, or the OS cannot tell; `None` when it cannot be named.
    Runs(Option<ProcessHandle>),
}

/// The holders directory the records are judged in.
struct Judge<'a> {
    holders_dir: &'a Path,
    // Read only to check a recorded scope's name (Linux).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    instance: &'a OsStr,
    #[cfg(feature = "fault-injection")]
    faults: &'a crate::fault_point::FaultPoints,
}

impl Judge<'_> {
    /// Judges `rows`, in the order their windows opened, then the records no
    /// row names, in name order.
    fn all(&self, rows: Vec<StoredWindow>) -> Judged {
        let named: HashSet<String> = rows.iter().map(|row| row.window_id.clone()).collect();
        let rowless = records_without_rows(self.holders_dir, &named);
        let mut judged = Judged::default();
        for row in rows {
            let window_id = row.window_id.clone();
            let state = row.state;
            match self.one_window(&window_id, |one| self.row(row, one)) {
                Some(one) => judged.absorb(one),
                // Judged as a record that cannot be read is: the window and
                // its files are left for the next start.
                None if state == RowState::Lost => judged.already_lost.push(window_id),
                None => judged.left.push(window_id),
            }
        }
        for window_id in rowless {
            match self.one_window(&window_id, |one| self.rowless(window_id.clone(), one)) {
                Some(one) => judged.absorb(one),
                None => judged.leave_rowless(window_id),
            }
        }
        judged
    }

    /// Runs `step` on a fresh [`Judged`] for one window, so a panic in it
    /// stays with that window; `None` after one.
    fn one_window(
        &self,
        window_id: &str,
        step: impl FnOnce(&mut Judged) + std::panic::UnwindSafe,
    ) -> Option<Judged> {
        isolated(window_id, || {
            let mut one = Judged::default();
            step(&mut one);
            #[cfg(feature = "fault-injection")]
            self.faults.panic_take_back_judgment_once();
            one
        })
    }

    fn row(&self, row: StoredWindow, judged: &mut Judged) {
        let window_id = row.window_id.clone();
        let record = match self.record(&window_id) {
            Ok(Some(record)) => record,
            // A row without a record: a window that never started its holder
            // (`opening`) or whose holder ended and removed its record.
            Ok(None) => {
                match row.state {
                    RowState::Opening => judged.removed.push(window_id),
                    RowState::Live => judged.lost.push(window_id),
                    RowState::Lost => judged.already_lost.push(window_id),
                }
                return;
            }
            Err(()) => {
                if row.state == RowState::Lost {
                    judged.already_lost.push(window_id);
                } else {
                    judged.left.push(window_id);
                }
                return;
            }
        };
        let holder = holder_of(&window_id, &record);
        match (row.state, holder) {
            (RowState::Lost, Holder::Gone) => {
                self.end_gone(&window_id, &record, Some(&row), judged);
                judged.already_lost.push(window_id);
            }
            // `lost` is an end, but this holder's end is not known: nothing
            // its record names is signalled or waited for to clear it.
            (RowState::Lost, Holder::Runs(_)) => {
                judged.lost_records.push(window_id.clone());
                judged.already_lost.push(window_id);
            }
            // A holder that has not started the child would start it on a
            // `Hello`; it ends by itself once its first `Hello` does not come.
            (RowState::Opening, holder) if record.child_pid.is_none() => {
                if matches!(holder, Holder::Gone) {
                    self.end_gone(&window_id, &record, Some(&row), judged);
                }
                judged.removed.push(window_id);
            }
            (_, Holder::Gone) => {
                self.end_gone(&window_id, &record, Some(&row), judged);
                judged.lost.push(window_id);
            }
            (_, Holder::Runs(_)) if record.child_pid.is_none() => judged.left.push(window_id),
            (_, Holder::Runs(holder)) => judged.survivors.push(Survivor {
                window_id,
                stored: Some(row),
                record,
                holder,
                credentials: None,
            }),
        }
    }

    fn rowless(&self, window_id: String, judged: &mut Judged) {
        let record = match self.record(&window_id) {
            Ok(Some(record)) => record,
            Ok(None) => return,
            // A record that cannot be read may be a running holder's: the
            // window is left as it is, as for a window with a row, so its
            // credentials folder and wake slot are kept.
            Err(()) => {
                judged.leave_rowless(window_id);
                return;
            }
        };
        match holder_of(&window_id, &record) {
            Holder::Gone => self.end_gone(&window_id, &record, None, judged),
            Holder::Runs(_) if record.child_pid.is_none() => {}
            Holder::Runs(holder) => judged.survivors.push(Survivor {
                window_id,
                stored: None,
                record,
                holder,
                credentials: None,
            }),
        }
    }

    /// `window_id`'s holder record; `None` when there is none, `Err` when it
    /// cannot be read or names another window.
    fn record(&self, window_id: &str) -> Result<Option<HolderRecord>, ()> {
        match read_holder_record(self.holders_dir, window_id, yagura_os::open_regular_file) {
            Ok(record) if record.window_id == window_id => Ok(Some(record)),
            Ok(_) => {
                tracing::warn!(window_id, "a window holder's record names another window");
                Err(())
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => {
                tracing::warn!(window_id, %error, "cannot read a window holder's record");
                Err(())
            }
        }
    }

    /// What is left of a window whose holder is gone: on Linux the user
    /// manager is asked to kill the child's scope, by the name its row (or,
    /// without a row, its record) keeps; then the window is handed to
    /// [`finish_after_holder`] once the daemon accepts connections. Its files
    /// go only after its tree is ended, so a daemon that dies first leaves
    /// them to the next start's judging.
    fn end_gone(
        &self,
        window_id: &str,
        record: &HolderRecord,
        row: Option<&StoredWindow>,
        judged: &mut Judged,
    ) {
        #[cfg(target_os = "linux")]
        if let Some(scope) = self.recorded_scope(window_id, record, row) {
            kill_scope(window_id, &scope);
        }
        #[cfg(not(target_os = "linux"))]
        let _ = (record, row);
        judged.gone.push(window_id.to_owned());
    }
}

impl Judge<'_> {
    /// The child's scope name a gone holder's window keeps: its row's, or its
    /// record's when it has no row, and only when it has the form of this
    /// instance's names, since any process of the user can write either.
    #[cfg(target_os = "linux")]
    fn recorded_scope(
        &self,
        window_id: &str,
        record: &HolderRecord,
        row: Option<&StoredWindow>,
    ) -> Option<String> {
        let scope = match row {
            Some(row) => row.child_scope.clone(),
            None => record.child_scope.clone(),
        }?;
        let instance = (!self.instance.is_empty()).then_some(self.instance);
        let ours = yagura_os::resolve_instance_from(instance).is_ok_and(|namespace| {
            yagura_os::platform_unix::is_window_scope_name(&namespace, &scope)
        });
        if !ours {
            tracing::warn!(
                window_id,
                "a window's recorded scope is not a name this instance makes; it is not ended by it"
            );
            return None;
        }
        Some(scope)
    }
}

/// Blocking: hands each of `survivors` the credentials folder in `config_dir`
/// whose file names its window.
fn give_credentials(survivors: &mut [Survivor], config_dir: &Path) {
    for found in crate::window::credentials_folders(config_dir) {
        let survivor = survivors
            .iter_mut()
            .find(|survivor| found.window_id.as_deref() == Some(survivor.window_id.as_str()));
        if let Some(survivor) = survivor {
            survivor.credentials = Some(found);
        }
    }
}

/// Whether the holder `record` names runs. A record from before the holder's
/// start was kept has only its pid: a pid no process has is gone, and one a
/// process has cannot be told from a reused one, so that holder is taken for
/// running without a handle.
fn holder_of(window_id: &str, record: &HolderRecord) -> Holder {
    let start = record
        .holder_start
        .as_deref()
        .and_then(|start| start.parse::<ProcessStart>().ok());
    let Some(start) = start else {
        return match yagura_os::process_start(record.holder_pid) {
            Ok(None) => Holder::Gone,
            Ok(Some(_)) => {
                tracing::warn!(
                    window_id,
                    pid = record.holder_pid,
                    "a window holder's record carries no start and its pid runs, so whether it is \
                     the holder cannot be told; the window is kept, unconnected"
                );
                Holder::Runs(None)
            }
            Err(error) => {
                tracing::warn!(window_id, %error, "whether a window's holder runs cannot be told");
                Holder::Runs(None)
            }
        };
    };
    match ProcessHandle::open(record.holder_pid, &start) {
        Ok(Some(holder)) if holder.liveness() == Liveness::Dead => Holder::Gone,
        Ok(Some(holder)) => Holder::Runs(Some(holder)),
        Ok(None) => Holder::Gone,
        Err(error) => {
            tracing::warn!(
                window_id,
                %error,
                "whether a window's holder runs cannot be told; the window is kept"
            );
            Holder::Runs(None)
        }
    }
}

/// Ends, from outside it, the tree whose leader is the child a holder's
/// `record` names, without waiting for any of it: only while that child
/// still runs as the process the record names, so nothing outside the
/// window is signalled.
#[cfg(unix)]
pub(crate) fn end_recorded_tree(window_id: &str, record: &HolderRecord) {
    let Some(child_pid) = record.child_pid.filter(|pid| *pid != 0) else {
        return;
    };
    let Some(start) = record
        .child_start
        .as_deref()
        .and_then(|start| start.parse::<ProcessStart>().ok())
    else {
        tracing::warn!(
            window_id,
            pid = child_pid,
            "a window holder's record carries no start of its child; its tree is not ended"
        );
        return;
    };
    match yagura_os::platform_unix::TreeEnd::not_parent(child_pid, start).run(&mut PlainSends) {
        Ok(rest) => {
            let left = rest.unsent.len() + rest.unended.len() + rest.unwaited;
            if left > 0 {
                tracing::warn!(
                    window_id,
                    child_pid,
                    left,
                    "part of a window's tree could not be signalled"
                );
            }
        }
        Err(error) => tracing::warn!(window_id, child_pid, %error, "cannot end a window's tree"),
    }
}

/// Sends as they are.
#[cfg(unix)]
struct PlainSends;

#[cfg(unix)]
impl yagura_os::platform_unix::TreeEndHooks for PlainSends {}

/// Hands each of the `gone` windows of the holders directory `files` names
/// (with its instance) to [`finish_after_holder`] once `begin` turns `true`.
fn finish_gone_once_accepting(
    (instance, holders_dir): (std::ffi::OsString, PathBuf),
    gone: Vec<String>,
    mut begin: watch::Receiver<bool>,
) {
    if gone.is_empty() {
        return;
    }
    tokio::spawn(async move {
        if begin.wait_for(|began| *began).await.is_err() {
            return;
        }
        for window_id in &gone {
            finish_after_holder(
                &HolderFiles {
                    instance: &instance,
                    holders_dir: &holders_dir,
                    window_id,
                },
                (),
            );
        }
    });
}

/// Asks the user manager, on a task of its own, to kill every process of the
/// scope `scope`; a scope already gone makes the answer an error, which is
/// only logged.
#[cfg(target_os = "linux")]
fn kill_scope(window_id: &str, scope: &str) {
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        tracing::warn!(
            window_id,
            "no runtime to ask the user manager to end a window's scope"
        );
        return;
    };
    let window_id = window_id.to_owned();
    let scope = scope.to_owned();
    runtime.spawn(async move {
        let answer = match yagura_os::platform_unix::UserManager::connect().await {
            Ok(manager) => manager.kill_unit(&scope).await,
            Err(error) => Err(error),
        };
        match answer {
            Ok(()) => tracing::info!(
                window_id,
                scope,
                "asked the user manager to kill the scope of a window whose holder is gone"
            ),
            Err(error) => tracing::info!(
                window_id,
                scope,
                %error,
                "the user manager did not kill the scope of a window whose holder is gone"
            ),
        }
    });
}

/// The window ids of the records in `holders_dir` that no row of the table
/// names, in name order.
fn records_without_rows(holders_dir: &Path, named: &HashSet<String>) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(holders_dir) else {
        return Vec::new();
    };
    let mut rowless: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension() != Some(OsStr::new("json")) {
                return None;
            }
            path.file_stem()
                .and_then(OsStr::to_str)
                .filter(|window_id| !named.contains(*window_id))
                .map(str::to_owned)
        })
        .collect();
    rowless.sort();
    rowless
}

/// Removes the `lost` rows an earlier start offered as restore candidates, so
/// a candidate is offered for one start of the daemon and not for good.
///
/// A row is removed only once its holder's record in `holders_dir` is gone: a
/// record left behind with no row would be judged as a holder with no row, and
/// a window that ended would come back as one. A row whose record is still
/// there stays, and the start's judging clears the record (see
/// [`take_back_windows`]), so the next start removes the row. With no
/// `holders_dir`, holders end with the daemon and leave no record, so every
/// offered row is removed. A row whose id does not read back as text is
/// removed too: no record can be named after it.
///
/// Returns how many rows were removed.
///
/// # Errors
///
/// [`StoreError::Sqlite`] when the store cannot be read or written; nothing is
/// removed then, and the next start tries again.
pub fn expire_offered_candidates(
    conn: &mut Connection,
    holders_dir: Option<&Path>,
) -> Result<usize, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let offered: Vec<(i64, Option<String>)> = {
        let mut statement = tx.prepare_fixed(
            "SELECT opened_seq, window_id FROM windows WHERE state = 'lost' AND offered = 1",
        )?;
        let mapped = statement.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, text_of(row.get_ref(1)?)))
        })?;
        mapped.collect::<Result<_, _>>()?
    };
    let mut expired = 0;
    for (opened_seq, window_id) in offered {
        if let (Some(holders_dir), Some(window_id)) = (holders_dir, window_id.as_deref())
            && record_is_there(holders_dir, window_id)
        {
            continue;
        }
        expired += tx.execute_fixed(
            "DELETE FROM windows WHERE opened_seq = ?1 AND state = 'lost' AND offered = 1",
            params![opened_seq],
        )?;
    }
    tx.commit()?;
    Ok(expired)
}

/// Whether `window_id`'s holder record may still be there: anything but a
/// path that is certainly absent.
fn record_is_there(holders_dir: &Path, window_id: &str) -> bool {
    match holder_record_path(holders_dir, window_id) {
        Ok(path) => !matches!(
            std::fs::symlink_metadata(path),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound
        ),
        // No record can carry a name that is not a window id.
        Err(_) => false,
    }
}

/// The slots a 0.3 store kept windows in: those open at its last write, and
/// those its last start rotated out of them.
const V0_3_SLOT_CURRENT: i64 = 0;
const V0_3_SLOT_PREV: i64 = 1;

/// The values of one 0.3 slot row, carried over verbatim: the reader of the
/// `lost` rows judges them as the untrusted input they are.
struct SlotRow {
    command_json: Value,
    cwd: Value,
    name: Value,
    vendor: Value,
    detection: Value,
    layout_json: Value,
    profile: Value,
    model: Value,
    effort: Value,
}

/// Moves, once, the windows a 0.3 store would have offered next for restoring
/// (its `current` slot when that holds a window, its `prev` slot otherwise)
/// into `lost` rows of the window table, each under a new window id no row and
/// no holder's files in `holders_dir` have, and drops the slot tables in the
/// same transaction: a store without them has been moved. Returns how many
/// windows were moved.
///
/// # Errors
///
/// [`StoreError::Sqlite`] when the store cannot be read or written; nothing is
/// moved then, and the next start tries again.
pub fn move_0_3_candidates(
    conn: &mut Connection,
    holders_dir: Option<&Path>,
) -> Result<usize, StoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let slot_tables: i64 = tx.query_row_fixed(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'snapshot_windows'",
        [],
        |row| row.get(0),
    )?;
    if slot_tables == 0 {
        return Ok(0);
    }
    let current: i64 = tx.query_row_fixed(
        "SELECT COUNT(*) FROM snapshot_windows WHERE slot = ?1",
        params![V0_3_SLOT_CURRENT],
        |row| row.get(0),
    )?;
    let slot = if current > 0 {
        V0_3_SLOT_CURRENT
    } else {
        V0_3_SLOT_PREV
    };
    let rows: Vec<SlotRow> = {
        let mut statement = tx.prepare_fixed(
            "SELECT command_json, cwd, name, vendor, detection, layout_json, profile, model, \
             effort FROM snapshot_windows WHERE slot = ?1 ORDER BY position",
        )?;
        let mapped = statement.query_map(params![slot], |row| {
            Ok(SlotRow {
                command_json: row.get(0)?,
                cwd: row.get(1)?,
                name: row.get(2)?,
                vendor: row.get(3)?,
                detection: row.get(4)?,
                layout_json: row.get(5)?,
                profile: row.get(6)?,
                model: row.get(7)?,
                effort: row.get(8)?,
            })
        })?;
        mapped.collect::<Result<_, _>>()?
    };
    let mut moved = 0;
    for row in rows {
        let has_row = |window_id: &str| {
            let count = tx.query_row_fixed(
                "SELECT COUNT(*) FROM windows WHERE window_id = ?1",
                params![window_id],
                |row| row.get::<_, i64>(0),
            );
            // An id that cannot be checked is treated as taken.
            !matches!(count, Ok(0))
        };
        let Some(window_id) = crate::window::free_window_id(holders_dir, has_row) else {
            tracing::warn!("no free window id for a window of the 0.3 store; it is not moved");
            continue;
        };
        tx.execute_fixed(
            "INSERT INTO windows (window_id, name, cwd, vendor, command_json, detection, profile, \
             model, effort, layout_json, credentials, state) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'env', 'lost')",
            params![
                window_id,
                row.name,
                row.cwd,
                row.vendor,
                row.command_json,
                row.detection,
                row.profile,
                row.model,
                row.effort,
                row.layout_json,
            ],
        )?;
        moved += 1;
    }
    tx.execute_batch_fixed(
        "DROP TABLE snapshot_windows; \
         DROP TABLE IF EXISTS snapshot_meta;",
    )?;
    tx.commit()?;
    Ok(moved)
}
