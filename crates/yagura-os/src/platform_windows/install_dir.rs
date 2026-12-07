//! What the installer's steps need from Windows to leave the install
//! directory writable: telling files apart by identity, choosing the
//! processes that run a given file, asking whether a file can be written or
//! deleted without doing either, moving a file in use aside, reading who
//! started the installer, finding the daemons' pipes, and ending processes.
//!
//! A process is chosen by the file its image is, never by its name, and only
//! when it belongs to the calling user (the installer's own account): a
//! process this cannot open is left alone.

use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_PIPE_BUSY, FILETIME, HANDLE};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_DISPOSITION_FLAG_DELETE,
    FILE_DISPOSITION_FLAG_DO_NOT_DELETE, FILE_DISPOSITION_INFO_EX, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_READ_ATTRIBUTES, FileDispositionInfoEx, GetFileInformationByHandle,
    SetFileInformationByHandle,
};
use windows::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows::Win32::System::RestartManager::{
    CCH_RM_SESSION_KEY, RM_UNIQUE_PROCESS, RmEndSession, RmForceShutdown, RmRegisterResources,
    RmShutdown, RmStartSession,
};
use windows::core::PWSTR;

use super::bounded_wait::{BoundedWait, MAX_HANDLES, wait_any};
use super::command_line::win32_error_to_io;
use super::tree_end::list_processes;
use super::{WindowsIpc, process_image_path, process_user_sid, wait_named_pipe};
use crate::install_dir::{INSTALLER_MARK_ENV, InstallerMode, installer_mode_for_chain};
use crate::process_identity::ProcessHandle;
use crate::retired_files::retired_path;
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
/// How long a daemon's pipe with every instance taken is waited for.
const PIPE_BUSY_WAIT: Duration = Duration::from_secs(3);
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

/// The ids of the processes of the calling user whose image is the same file
/// as one of `images` (by identity, not by name). A process that cannot be
/// opened or read is not chosen. An image that is not there chooses nothing.
///
/// # Errors
///
/// Returns an error when the calling user cannot be read or the processes
/// cannot be listed.
pub fn select_image_processes(images: &[PathBuf]) -> Result<Vec<u32>, OsError> {
    let wanted: Vec<(u32, u64)> = images
        .iter()
        .filter_map(|path| file_identity(path))
        .collect();
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let own = WindowsIpc.current_user_id()?;
    let chosen = list_processes()?
        .into_iter()
        .map(|(pid, _)| pid)
        .filter(|&pid| process_user_sid(pid).is_ok_and(|sid| sid == own))
        .filter(|&pid| {
            process_image_path(pid)
                .and_then(|path| file_identity(&path))
                .is_some_and(|identity| wanted.contains(&identity))
        })
        .collect();
    Ok(chosen)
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

/// Moves the file at `path`, which a process may run, to a name beside it
/// (`<name>.old-<n>`) and puts a copy of it under its own name. The process
/// keeps running the moved file; the name holds a file nobody runs.
///
/// Returns the name it was moved to.
///
/// # Errors
///
/// Returns an error when the file cannot be moved or copied. A copy that
/// fails puts the file back under its name first.
pub fn retire(path: &Path) -> Result<PathBuf, OsError> {
    let retired = retired_path(path);
    std::fs::rename(path, &retired)?;
    if let Err(error) = std::fs::copy(&retired, path) {
        let _ = std::fs::remove_file(path);
        if let Err(back) = std::fs::rename(&retired, path) {
            tracing::warn!(%back, path = %path.display(), "cannot put a file back under its name");
        }
        return Err(error.into());
    }
    Ok(retired)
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

/// The id of the process serving the pipe `name`, asked of the pipe itself,
/// or `None` when it cannot be opened or read. Opening takes one of the
/// pipe's instances for the moment and sends nothing.
#[must_use]
pub fn pipe_server_process_id(name: &str) -> Option<u32> {
    let deadline = Instant::now().checked_add(PIPE_BUSY_WAIT)?;
    let pipe = loop {
        match OpenOptions::new().read(true).write(true).open(name) {
            Ok(pipe) => break pipe,
            // Every instance is taken until the server offers the next one.
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) => {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return None;
                }
                wait_named_pipe(name, left);
            }
            Err(_) => return None,
        }
    };
    let mut pid = 0u32;
    // SAFETY: the pipe handle is open for the call and `pid` is a live local.
    unsafe { GetNamedPipeServerProcessId(HANDLE(pipe.as_raw_handle() as isize), &mut pid) }.ok()?;
    Some(pid)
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
    let mut processes = Vec::new();
    for pid in select_image_processes(images)? {
        // One that cannot be opened, or has ended since, is not ours to end.
        if let Ok(Some(opened)) = ProcessHandle::open_reading(pid) {
            processes.push(RM_UNIQUE_PROCESS {
                dwProcessId: pid,
                ProcessStartTime: FILETIME {
                    dwLowDateTime: opened.created as u32,
                    dwHighDateTime: (opened.created >> 32) as u32,
                },
            });
        }
    }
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

/// A process the images' owner has found.
struct Held {
    pid: u32,
    handle: ProcessHandle,
    waiting: bool,
}

/// The rounds that end, or only wait for, the processes running a set of
/// images. A round reads the processes again, so one started after the
/// first is found too.
struct ImageOwner<'a> {
    images: &'a [PathBuf],
    /// Whether a process found is ended (otherwise it is only waited for).
    kill: bool,
    held: Vec<Held>,
    rest: TreeEndRest,
}

impl ImageOwner<'_> {
    /// Takes in every end that has come, without waiting; whether any had.
    fn take_ends(&mut self) -> bool {
        let mut ended = false;
        for held in self.held.iter_mut().filter(|held| held.waiting) {
            if held.handle.liveness() == Liveness::Dead {
                held.waiting = false;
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
        let pids = select_image_processes(self.images).map_err(|error| match error {
            OsError::Io(error) => error,
            other => std::io::Error::other(other.to_string()),
        })?;
        let mut new = 0;
        for pid in pids {
            if self.held.iter().any(|held| held.pid == pid) {
                continue;
            }
            // One that cannot be opened, or has ended, is not ours to end.
            let Ok(Some(opened)) = ProcessHandle::open_reading(pid) else {
                continue;
            };
            let mut held = Held {
                pid,
                handle: opened.handle,
                waiting: true,
            };
            if self.kill {
                if held.handle.kill().is_err() {
                    note_unsent(&mut self.rest, pid);
                    held.waiting = false;
                }
                new += 1;
            }
            self.held.push(held);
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
                .filter(|held| held.waiting)
                .take(MAX_HANDLES)
                .map(|held| held.handle.raw_handle())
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
        for held in self.held.iter_mut().filter(|held| held.waiting) {
            held.waiting = false;
            if !self.rest.unended.contains(&held.pid) {
                self.rest.unended.push(held.pid);
            }
        }
    }

    fn leave_pending_unwaited(&mut self) {
        for held in self.held.iter_mut().filter(|held| held.waiting) {
            held.waiting = false;
            self.rest.unwaited += 1;
        }
    }
}

/// Runs the rounds over the processes running `images` and reports what was
/// left.
fn run_images(images: &[PathBuf], kill: bool, limit: Duration) -> Result<TreeEndRest, OsError> {
    let mut owner = ImageOwner {
        images,
        kill,
        held: Vec::new(),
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
    run_images(images, true, limit)
}

/// Waits, for up to `limit`, until no process of the calling user runs one of
/// `images`, ending none. What still ran at the limit is in the rest as
/// `unended`.
///
/// # Errors
///
/// Returns an error when the processes cannot be chosen or waited for.
pub fn wait_image_processes_gone(
    images: &[PathBuf],
    limit: Duration,
) -> Result<TreeEndRest, OsError> {
    run_images(images, false, limit)
}
