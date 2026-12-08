//! What the installer's steps need from Windows to leave the install
//! directory writable: telling files apart by identity, choosing the
//! processes that run a given file, asking whether a file can be written or
//! deleted without doing either, cutting off the names an outside process
//! could start a file in use from, reading who started the installer, listing
//! the daemons' pipes by name, and ending processes.
//!
//! A process is chosen by the file its image is, never by its name, and only
//! when it belongs to the calling user (the installer's own account): a
//! process this cannot open is left alone. The user, the image and the start
//! are all read through one handle, and the chosen processes are held while
//! the file's names change: a process is chosen before a rename (the
//! operating system does not promise to find it by an image's name once that
//! name is gone) and ended after it, by the start that was read, never by an
//! id alone.

use std::ffi::OsString;
use std::fs::OpenOptions;
use std::os::windows::ffi::OsStringExt as _;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_HANDLE_EOF, ERROR_MORE_DATA, ERROR_PATH_NOT_FOUND, FILETIME, HANDLE,
};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_DISPOSITION_FLAG_DELETE,
    FILE_DISPOSITION_FLAG_DO_NOT_DELETE, FILE_DISPOSITION_INFO_EX, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_READ_ATTRIBUTES, FileDispositionInfoEx, FindClose, FindFirstFileNameW, FindNextFileNameW,
    GetFileInformationByHandle, GetVolumePathNameW, SetFileInformationByHandle,
};
use windows::Win32::System::RestartManager::{
    CCH_RM_SESSION_KEY, RM_UNIQUE_PROCESS, RmEndSession, RmForceShutdown, RmRegisterResources,
    RmShutdown, RmStartSession,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::core::{HSTRING, PWSTR};

use super::bounded_wait::{BoundedWait, MAX_HANDLES, wait_any};
use super::command_line::win32_error_to_io;
use super::tree_end::list_processes;
use super::{WindowsIpc, process_image_path_of, process_user_sid_of};
use crate::install_dir::{
    CutOff, INSTALLER_MARK_ENV, InstallerMode, Uncut, UncutReason, installer_mode_for_chain,
};
use crate::process_identity::{ProcessHandle, ProcessStart, created_ticks_of_handle};
use crate::retired_files::{PlaceError, move_aside_and_place};
use crate::tree_sweep::{
    KILL_ROUNDS, OwnerRounds, RoundLimits, TreeEndRest, Waited, note_unsent, run_owner,
};
use crate::window_lineage::windows_link_holds;
use crate::{Liveness, OsError, PeerAuth as _};

/// `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`: asking about a
/// file must not be what makes another open of it fail.
const SHARE_ALL: u32 = 0x7;
/// The most creators of a process the mode's chain follows: what stops a
/// cycle that reused ids could make.
const CHAIN_LIMIT: usize = 64;
/// Where the named pipes are listed.
const PIPE_DIRECTORY: &str = r"\\.\pipe\";

/// The volume and file id of the file at `path`, read through a handle that
/// asks for no access to its content.
fn file_identity(path: &Path) -> Option<(u32, u64)> {
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES.0)
        .share_mode(SHARE_ALL)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(path)
        .ok()?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open for the call and `info` is a live local.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle() as isize), &mut info) }.ok()?;
    Some((
        info.dwVolumeSerialNumber,
        u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow),
    ))
}

/// Whether `first` and `second` are one file: the same volume and file id,
/// however each is named. A file that cannot be opened is no one's twin.
#[must_use]
pub fn same_file(first: &Path, second: &Path) -> bool {
    match (file_identity(first), file_identity(second)) {
        (Some(first), Some(second)) => first == second,
        _ => false,
    }
}

/// A process chosen by its image: the handle it was checked through, held
/// until the process is ended or this is dropped, its id and its start. The
/// user, the image and the start were all read through that one handle.
#[derive(Debug)]
pub struct ChosenProcess {
    /// Keeps the process object, and so its id, from being taken over.
    _checked: OwnedHandle,
    pid: u32,
    created: u64,
}

impl ChosenProcess {
    /// The process id.
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.pid
    }
}

/// Opens `pid` once and chooses it when it belongs to `own` and its image is
/// one of `wanted`, reading all three facts through that handle.
fn choose(pid: u32, wanted: &[(u32, u64)], own: &str) -> Option<ChosenProcess> {
    // SAFETY: OpenProcess takes plain values and returns a new handle or an
    // error.
    let opened = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    // SAFETY: the handle was just returned to this function alone.
    let checked = unsafe { OwnedHandle::from_raw_handle(opened.0 as _) };
    let raw = HANDLE(checked.as_raw_handle() as isize);
    if process_user_sid_of(raw).ok()? != own {
        return None;
    }
    let identity = file_identity(&process_image_path_of(raw)?)?;
    if !wanted.contains(&identity) {
        return None;
    }
    let created = created_ticks_of_handle(&checked).ok()?;
    Some(ChosenProcess {
        _checked: checked,
        pid,
        created,
    })
}

/// The processes of the calling user whose image is the same file as one of
/// `images` (by identity, not by name). A process that cannot be opened or
/// read is not chosen. An image that is not there chooses nothing.
///
/// A process is found by the file its image is *now*: once the name it was
/// started from is renamed, the operating system does not promise to find it
/// by the new name, so choose before any name changes and keep the result
/// (see [`HeldImages`]).
///
/// # Errors
///
/// Returns an error when the calling user cannot be read or the processes
/// cannot be listed.
pub fn select_image_processes(images: &[PathBuf]) -> Result<Vec<ChosenProcess>, OsError> {
    let wanted: Vec<(u32, u64)> = images
        .iter()
        .filter_map(|path| file_identity(path))
        .collect();
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let own = WindowsIpc.current_user_id()?;
    Ok(list_processes()?
        .into_iter()
        .filter_map(|(pid, _)| choose(pid, &wanted, &own))
        .collect())
}

/// Whether `path` can be opened for writing, as the installer's `File` does.
/// Nothing is written or truncated.
#[must_use]
pub fn can_write(path: &Path) -> bool {
    OpenOptions::new().write(true).open(path).is_ok()
}

/// Whether `path` can be deleted now: the delete is asked for through the
/// file's own handle and then taken back, so the file stays. Opening a file
/// for delete succeeds even for an image a process runs, so only the request
/// itself tells.
///
/// If the delete cannot be taken back the file goes when the handle closes;
/// callers ask about files they are about to delete.
#[must_use]
pub fn can_delete(path: &Path) -> bool {
    let Ok(file) = OpenOptions::new()
        .access_mode(DELETE.0)
        .share_mode(SHARE_ALL)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(path)
    else {
        return false;
    };
    let handle = HANDLE(file.as_raw_handle() as isize);
    let set = |flags| {
        let info = FILE_DISPOSITION_INFO_EX { Flags: flags };
        // SAFETY: the handle is open for the call and `info` is a live local
        // of the size passed.
        unsafe {
            SetFileInformationByHandle(
                handle,
                FileDispositionInfoEx,
                std::ptr::from_ref(&info).cast(),
                size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
            )
        }
        .is_ok()
    };
    let deletable = set(FILE_DISPOSITION_FLAG_DELETE);
    if deletable && !set(FILE_DISPOSITION_FLAG_DO_NOT_DELETE) {
        tracing::warn!(path = %path.display(), "cannot take back a delete asked only to be tried");
    }
    deletable
}

/// Every name the file at `path` has, as an absolute path with the volume's
/// root in front (the OS returns each relative to its volume).
///
/// # Errors
///
/// Returns an error when the names cannot be listed, including when `path` is
/// not there.
pub fn file_names(path: &Path) -> Result<Vec<PathBuf>, OsError> {
    Ok(list_names(path)?)
}

/// Ends the enumeration of a file's names when dropped.
struct NameSearch(HANDLE);

impl Drop for NameSearch {
    fn drop(&mut self) {
        // SAFETY: the handle came from `FindFirstFileNameW` and is closed once.
        if let Err(error) = unsafe { FindClose(self.0) } {
            tracing::warn!(%error, "cannot end the search for a file's names");
        }
    }
}

/// Makes room for a name the OS said is `needed` characters long.
fn grow_for(buffer: &mut Vec<u16>, needed: u32) {
    let size = (needed as usize).max(buffer.len().saturating_mul(2));
    buffer.resize(size, 0);
}

/// The name in `buffer` up to its terminator.
fn name_in(buffer: &[u16]) -> &[u16] {
    let end = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    &buffer[..end]
}

fn list_names(path: &Path) -> std::io::Result<Vec<PathBuf>> {
    let wide = HSTRING::from(path.as_os_str());
    let mut root_buffer = vec![0u16; 1024];
    // SAFETY: both are live; the call writes within `root_buffer`'s length.
    unsafe { GetVolumePathNameW(&wide, &mut root_buffer) }
        .map_err(|error| win32_error_to_io(&error))?;
    let mut root = name_in(&root_buffer).to_vec();
    while root.last() == Some(&u16::from(b'\\')) {
        root.pop();
    }

    let mut buffer = vec![0u16; 260];
    let mut length;
    let search = loop {
        length = buffer.len() as u32;
        // SAFETY: `buffer` is live for the call and `length` is its size.
        match unsafe { FindFirstFileNameW(&wide, 0, &mut length, PWSTR(buffer.as_mut_ptr())) } {
            Ok(handle) => break NameSearch(handle),
            Err(error) if error.code() == ERROR_MORE_DATA.to_hresult() => {
                grow_for(&mut buffer, length);
            }
            Err(error) => return Err(win32_error_to_io(&error)),
        }
    };
    let mut names = Vec::new();
    loop {
        let mut full = root.clone();
        full.extend_from_slice(name_in(&buffer));
        names.push(PathBuf::from(OsString::from_wide(&full)));
        loop {
            length = buffer.len() as u32;
            // SAFETY: the search is open and `buffer` is live for the call.
            match unsafe { FindNextFileNameW(search.0, &mut length, PWSTR(buffer.as_mut_ptr())) } {
                Ok(()) => break,
                Err(error) if error.code() == ERROR_MORE_DATA.to_hresult() => {
                    grow_for(&mut buffer, length);
                }
                Err(error) if error.code() == ERROR_HANDLE_EOF.to_hresult() => return Ok(names),
                Err(error) => return Err(win32_error_to_io(&error)),
            }
        }
    }
}

/// Whether an error from listing names says the file is not there.
fn names_say_missing(error: &std::io::Error) -> bool {
    matches!(
        error.raw_os_error(),
        Some(code) if code == ERROR_FILE_NOT_FOUND.0 as i32 || code == ERROR_PATH_NOT_FOUND.0 as i32
    )
}

/// Moves the file at `path`, which a process may run, to a name beside it
/// (`<name>.old-<n>`) and puts a copy of it under its own name. The process
/// keeps running the moved file; the name holds a file nobody runs. `None`
/// when nothing was at `path`.
fn retire(path: &Path) -> Result<Option<PathBuf>, PlaceError> {
    move_aside_and_place(path, |retired| std::fs::copy(retired, path).map(drop))
}

/// The processes chosen by one file's image, held across a change of the
/// file's names. Holding them ends nothing.
#[derive(Debug)]
pub struct HeldImages {
    file: PathBuf,
    held: Vec<ChosenProcess>,
}

impl HeldImages {
    /// Chooses the processes of the calling user that run `file` and holds
    /// them. A `file` that is not there holds nothing.
    ///
    /// # Errors
    ///
    /// Returns an error when the calling user cannot be read or the processes
    /// cannot be listed.
    pub fn of(file: &Path) -> Result<Self, OsError> {
        Ok(Self {
            file: file.to_path_buf(),
            held: select_image_processes(&[file.to_path_buf()])?,
        })
    }

    /// Calls `rename` with the file while the processes stay held. They were
    /// chosen before `rename` runs, so they are found whatever the names are
    /// afterwards.
    pub fn rename_with<R>(self, rename: impl FnOnce(&Path) -> R) -> Renamed<R> {
        let outcome = rename(&self.file);
        Renamed {
            outcome,
            held: self.held,
        }
    }
}

/// What a rename returned and the processes held across it. Dropping it ends
/// nothing and closes the handles; [`Renamed::end`] ends them.
#[derive(Debug)]
#[must_use = "the held processes are ended only by `end`"]
pub struct Renamed<R> {
    outcome: R,
    held: Vec<ChosenProcess>,
}

impl<R> Renamed<R> {
    /// What the rename returned.
    #[must_use]
    pub fn outcome(&self) -> &R {
        &self.outcome
    }

    /// Ends every held process, by the start it was chosen with, before any
    /// choice is made again; then chooses again by `reselect` (nothing when it
    /// is empty) each round, so a process started meanwhile from one of those
    /// images is ended too. Waits for each to end, for up to `limit` from the
    /// first kill. What could not be ended or did not end in time is in the
    /// rest.
    ///
    /// # Errors
    ///
    /// Returns an error when the processes cannot be chosen again or waited
    /// for.
    pub fn end(self, reselect: &[PathBuf], limit: Duration) -> Result<TreeEndRest, OsError> {
        let held = self
            .held
            .into_iter()
            .map(|process| Held {
                pid: process.pid,
                created: process.created,
                phase: Phase::Unkilled { _checked: process },
            })
            .collect();
        end_held(reselect, held, limit)
    }
}

/// Cuts off the names of `held`'s file an outside process could start it
/// from: every name whose file name is `name` (ignoring case) and whose
/// directory is not `keep_dir` is replaced by a copy of the file, and the file
/// stays at the old name. A process keeps running the file it started from,
/// so what runs is no longer reachable by the name that was cut, while
/// `keep_dir`'s own name is never touched. Directories are compared by volume
/// and file id, so how `keep_dir` is spelled does not matter. The processes
/// were chosen before any name changed and stay held in the result.
///
/// A name that cannot be cut off is returned with why and left as it was; one
/// whose directory (or `keep_dir`) cannot be opened is left, never cut. A
/// file that is not there has no names and returns nothing; any other
/// failure to list them is returned as the file itself. This never fails.
pub fn cut_off_links(held: HeldImages, keep_dir: &Path, name: &str) -> Renamed<CutOff> {
    held.rename_with(|file| cut_off_names(file, keep_dir, name))
}

fn cut_off_names(file: &Path, keep_dir: &Path, name: &str) -> CutOff {
    let mut result = CutOff::default();
    let names = match list_names(file) {
        Ok(names) => names,
        Err(error) if names_say_missing(&error) => return result,
        Err(error) => {
            tracing::warn!(%error, file = %file.display(), "cannot list the names of a file");
            result.uncut.push(Uncut {
                path: file.to_path_buf(),
                reason: UncutReason::NotListed,
            });
            return result;
        }
    };
    let keep = file_identity(keep_dir);
    for link in names {
        let is_named = link
            .file_name()
            .is_some_and(|leaf| leaf.to_string_lossy().eq_ignore_ascii_case(name));
        if !is_named {
            continue;
        }
        let parent = link.parent().and_then(file_identity);
        let reason = match (parent, keep) {
            (Some(parent), Some(keep)) if parent == keep => continue,
            (Some(_), Some(_)) => match retire(&link) {
                Ok(Some(_)) => {
                    result.cut.push(link);
                    continue;
                }
                Ok(None) => continue,
                Err(error) => {
                    tracing::warn!(%error, link = %link.display(), "cannot cut off a name");
                    match error {
                        PlaceError::NotMovedAside(_) => UncutReason::NotMovedAside,
                        PlaceError::Restored(_) => UncutReason::NotPlacedRestored,
                        PlaceError::NotRestored { .. } => UncutReason::NotPlacedNotRestored,
                    }
                }
            },
            _ => UncutReason::ParentNotOpened,
        };
        result.uncut.push(Uncut { path: link, reason });
    }
    result
}

/// The mode of the installer step this process runs in, read from the mark
/// the installer put in the environment and this process's own chain of
/// creators. No mark, a broken one, or one the chain does not hold is
/// [`InstallerMode::Uninstall`].
#[must_use]
pub fn installer_mode_here() -> InstallerMode {
    let mark = std::env::var_os(INSTALLER_MARK_ENV).and_then(|value| value.into_string().ok());
    if mark.is_none() {
        return InstallerMode::Uninstall;
    }
    let (chain, complete) = creator_chain();
    installer_mode_for_chain(mark.as_deref(), &chain, complete)
}

/// The processes that created this one, nearest first, as `(id, creation
/// ticks)`, and whether the walk reached a certain end. An id that a later
/// process took over, a creator that has ended and the top of the tree end it
/// certainly; a creator that cannot be opened, or the depth limit, do not.
fn creator_chain() -> (Vec<(u32, u64)>, bool) {
    let mut chain = Vec::new();
    let Ok(Some(own)) = ProcessHandle::open_reading(std::process::id()) else {
        return (chain, false);
    };
    let mut child_created = own.created;
    let mut next = own.creator;
    while next != 0 {
        if chain.len() >= CHAIN_LIMIT {
            return (chain, false);
        }
        let parent = match ProcessHandle::open_reading(next) {
            Ok(Some(parent)) => parent,
            Ok(None) => break,
            Err(_) => return (chain, false),
        };
        // A creator never starts after its child: this id is another process's.
        if !windows_link_holds(parent.created, None, child_created) {
            break;
        }
        chain.push((next, parent.created));
        child_created = parent.created;
        next = parent.creator;
    }
    (chain, true)
}

/// The pipes of the calling user's daemons, as `\\.\pipe\<name>`: those named
/// as a daemon's endpoint (an instance's name, a hyphen and the user id). A
/// holder's pipe has more after the user id and is not one.
///
/// # Errors
///
/// Returns an error when the calling user cannot be read or the pipes cannot
/// be listed.
pub fn daemon_endpoint_pipes() -> Result<Vec<String>, OsError> {
    let suffix = format!("-{}", WindowsIpc.current_user_id()?);
    let mut found = Vec::new();
    for entry in std::fs::read_dir(PIPE_DIRECTORY)?.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name
            .strip_suffix(&suffix)
            .is_some_and(crate::is_bridge_server)
        {
            found.push(format!("{PIPE_DIRECTORY}{name}"));
        }
    }
    Ok(found)
}

/// A Restart Manager session, ended when dropped.
struct RestartSession(u32);

impl RestartSession {
    fn start() -> Result<Self, OsError> {
        let mut session = 0u32;
        let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
        // SAFETY: both are live locals; the key buffer has the room the call
        // documents (`CCH_RM_SESSION_KEY` characters and the terminator).
        unsafe { RmStartSession(&mut session, 0, PWSTR(key.as_mut_ptr())) }
            .map_err(|error| win32_error_to_io(&error))?;
        Ok(Self(session))
    }
}

impl Drop for RestartSession {
    fn drop(&mut self) {
        // SAFETY: the session was started by `start` and is ended once.
        if let Err(error) = unsafe { RmEndSession(self.0) } {
            tracing::warn!(%error, "cannot end the Restart Manager session");
        }
    }
}

/// Ends the GUI: the processes of the calling user whose image is one of
/// `images`, asked through the Restart Manager to close (the way a window
/// session ends) and ended if they do not. A process that does not run any of
/// them leaves nothing to do, and that is a success.
///
/// # Errors
///
/// Returns an error when the processes cannot be chosen or the Restart
/// Manager cannot register or shut them down.
pub fn shut_down_gui_images(images: &[PathBuf]) -> Result<(), OsError> {
    let processes: Vec<RM_UNIQUE_PROCESS> = select_image_processes(images)?
        .iter()
        .map(|chosen| RM_UNIQUE_PROCESS {
            dwProcessId: chosen.pid,
            ProcessStartTime: FILETIME {
                dwLowDateTime: chosen.created as u32,
                dwHighDateTime: (chosen.created >> 32) as u32,
            },
        })
        .collect();
    if processes.is_empty() {
        return Ok(());
    }
    let session = RestartSession::start()?;
    // SAFETY: the session is open and `processes` lives through the call.
    unsafe { RmRegisterResources(session.0, None, Some(&processes), None) }
        .map_err(|error| win32_error_to_io(&error))?;
    // SAFETY: the session is open; no status callback is given.
    unsafe { RmShutdown(session.0, RmForceShutdown.0 as u32, None) }
        .map_err(|error| win32_error_to_io(&error))?;
    Ok(())
}

/// Where a held process is in being ended.
enum Phase {
    /// Chosen, not yet ended; the handle it was chosen through stays open
    /// until the kill handle replaces it.
    Unkilled { _checked: ChosenProcess },
    /// The kill went out; its end is waited for.
    Waiting(ProcessHandle),
    /// Ended, or could not be.
    Done,
}

/// A process the images' owner has found, by id and start.
struct Held {
    pid: u32,
    created: u64,
    phase: Phase,
}

/// The rounds that end, or only wait for, the processes running a set of
/// images. A round ends what was held unended first, then chooses again, so
/// one started after the first is found too.
struct ImageOwner<'a> {
    images: &'a [PathBuf],
    held: Vec<Held>,
    rest: TreeEndRest,
}

/// Ends the process `pid` that started at `created`, opening the handle that
/// ends it by that start so an id taken over is never reached.
fn start_end(rest: &mut TreeEndRest, pid: u32, created: u64) -> Phase {
    match ProcessHandle::open(pid, &ProcessStart::from_creation_ticks(created)) {
        Ok(Some(handle)) => {
            if handle.kill().is_ok() {
                Phase::Waiting(handle)
            } else {
                note_unsent(rest, pid);
                Phase::Done
            }
        }
        Ok(None) => Phase::Done,
        Err(error) => {
            tracing::warn!(%error, pid, "cannot open a chosen process to end it");
            note_unsent(rest, pid);
            Phase::Done
        }
    }
}

impl ImageOwner<'_> {
    /// Takes in every end that has come, without waiting; whether any had.
    fn take_ends(&mut self) -> bool {
        let mut ended = false;
        for held in &mut self.held {
            if matches!(&held.phase, Phase::Waiting(handle) if handle.liveness() == Liveness::Dead)
            {
                held.phase = Phase::Done;
                ended = true;
            }
        }
        ended
    }
}

impl OwnerRounds for ImageOwner<'_> {
    /// Nothing to send: these processes cannot be asked to end here.
    fn term_round(&mut self) -> std::io::Result<bool> {
        Ok(false)
    }

    fn kill_round(&mut self) -> std::io::Result<usize> {
        let mut new = 0;
        for held in &mut self.held {
            if matches!(held.phase, Phase::Unkilled { .. }) {
                held.phase = start_end(&mut self.rest, held.pid, held.created);
                new += 1;
            }
        }
        if self.images.is_empty() {
            return Ok(new);
        }
        let chosen = select_image_processes(self.images).map_err(|error| match error {
            OsError::Io(error) => error,
            other => std::io::Error::other(other.to_string()),
        })?;
        for process in chosen {
            let (pid, created) = (process.pid, process.created);
            if self
                .held
                .iter()
                .any(|held| held.pid == pid && held.created == created)
            {
                continue;
            }
            let phase = start_end(&mut self.rest, pid, created);
            self.held.push(Held {
                pid,
                created,
                phase,
            });
            new += 1;
        }
        Ok(new)
    }

    fn wait(&mut self, deadline: Option<Instant>) -> std::io::Result<Waited> {
        loop {
            if self.take_ends() {
                return Ok(Waited::Ended);
            }
            let handles: Vec<HANDLE> = self
                .held
                .iter()
                .filter_map(|held| match &held.phase {
                    Phase::Waiting(handle) => Some(handle.raw_handle()),
                    _ => None,
                })
                .take(MAX_HANDLES)
                .collect();
            if handles.is_empty() {
                return Ok(Waited::Nothing);
            }
            // SAFETY: each handle is open until the process holding it is
            // dropped, which is after this call.
            if unsafe { wait_any(&handles, deadline) }? == BoundedWait::TimedOut {
                return Ok(Waited::TimedOut);
            }
        }
    }

    fn leave_pending_unended(&mut self) {
        for held in &mut self.held {
            if matches!(held.phase, Phase::Waiting(_)) {
                held.phase = Phase::Done;
                if !self.rest.unended.contains(&held.pid) {
                    self.rest.unended.push(held.pid);
                }
            }
        }
    }

    fn leave_pending_unwaited(&mut self) {
        for held in &mut self.held {
            if matches!(held.phase, Phase::Waiting(_)) {
                held.phase = Phase::Done;
                self.rest.unwaited += 1;
            }
        }
    }
}

/// Runs the rounds over `held` (not yet ended) and what `images` choose.
fn end_held(images: &[PathBuf], held: Vec<Held>, limit: Duration) -> Result<TreeEndRest, OsError> {
    let mut owner = ImageOwner {
        images,
        held,
        rest: TreeEndRest::default(),
    };
    let limits = RoundLimits {
        grace: Duration::ZERO,
        limit,
        rounds: KILL_ROUNDS,
    };
    run_owner(&mut owner, &limits)?;
    Ok(owner.rest)
}

/// Ends every process of the calling user whose image is one of `images` and
/// waits for each to end, for up to `limit` from the first end. Processes
/// that start meanwhile and run one are ended too. What could not be ended or
/// did not end in time is in the rest.
///
/// # Errors
///
/// Returns an error when the processes cannot be chosen or waited for.
pub fn end_image_processes(images: &[PathBuf], limit: Duration) -> Result<TreeEndRest, OsError> {
    end_held(images, Vec::new(), limit)
}
