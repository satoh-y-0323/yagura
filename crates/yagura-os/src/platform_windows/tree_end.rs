//! The sweep that ends a window's process tree on Windows.
//!
//! A window's job ends what is born inside it, but a descendant can be
//! outside it (a process the console host started on its own account, say).
//! So the sweep also follows the tree down from the leader by the creator
//! each process names, as the Unix sweep follows parents, and ends what it
//! reaches. Each process is told by the handle it was opened with: an edge
//! from a creator to a child counts only while the child was created within
//! the creator's life ([`windows_link_holds`]), so an id that has since
//! passed to another process is never taken for a creator. A handle is kept
//! until the sweep is over: it is what keeps an id from being reused, and
//! what an ended member's end time is read from.
//!
//! One window has one sweep, entered three ways by whichever threads end
//! the window: [`TreeSweep::kill_leader`] reads the tree and then kills the
//! leader (the only way the leader is killed, so no path can kill it before
//! the tree is read), [`TreeSweep::read_first`] reads it when nobody has,
//! and [`TreeSweep::run`] runs the rounds, once, whoever calls it.
//!
//! A process that ended before the tree was first read, and what it started
//! before it ended, is out of reach: nothing names it any more.

use std::collections::{HashMap, HashSet};
use std::io;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::SystemServices::MAXIMUM_WAIT_OBJECTS;
use windows::Win32::System::Threading::{INFINITE, WaitForMultipleObjects};

use super::child::ChildProcess;
use super::command_line::win32_error_to_io;
use super::job::JobObject;
use crate::process_identity::ProcessHandle;
use crate::tree_sweep::{
    KILL_ROUNDS, OwnerRounds, RoundLimits, TreeEndRest, Waited, note_unsent, run_owner,
};
use crate::window_lineage::{ProcessRow, window_members, windows_link_holds};
use crate::{Liveness, ReapGate};

/// `ERROR_NO_MORE_FILES`: the end of a process listing.
const NO_MORE_PROCESSES: i32 = 18;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A process the sweep holds a handle on.
struct Member {
    pid: u32,
    created: u64,
    /// The id of the process that created it.
    creator: u32,
    handle: ProcessHandle,
    killed: bool,
    /// Its end is waited for.
    waiting: bool,
}

impl Member {
    /// When it ended, `None` while it runs or when that cannot be read.
    fn exited(&self) -> Option<u64> {
        self.handle.exited_ticks().ok().flatten()
    }
}

/// The leader and the members read so far.
struct Roster {
    leader: Option<Member>,
    held: Vec<Member>,
}

impl Roster {
    /// Reads the tree again and holds each member not held yet: a process
    /// whose creator is the leader or a held member, by the edge rule.
    fn read_new(&mut self) -> io::Result<()> {
        let Some(leader) = &self.leader else {
            return Ok(());
        };
        let listed = list_processes()?;
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        for &(pid, creator) in &listed {
            children.entry(creator).or_default().push(pid);
        }

        // The listing only says where to look: each process it names under a
        // held one is opened, and its creator and creation read through its
        // handle, which is what the edge is judged by.
        let mut seen: HashSet<u32> = self.held.iter().map(|member| member.pid).collect();
        seen.insert(leader.pid);
        let mut parents: Vec<u32> = seen.iter().copied().collect();
        let mut opened: Vec<Member> = Vec::new();
        while let Some(parent) = parents.pop() {
            for &pid in children.get(&parent).map(Vec::as_slice).unwrap_or_default() {
                if !seen.insert(pid) {
                    continue;
                }
                parents.push(pid);
                // One that cannot be opened, or has ended, is no member.
                if let Ok(Some(process)) = ProcessHandle::open_reading(pid) {
                    opened.push(Member {
                        pid,
                        created: process.created,
                        creator: process.creator,
                        handle: process.handle,
                        killed: false,
                        waiting: false,
                    });
                }
            }
        }

        let mut lives: HashMap<u32, (u64, Option<u64>)> = HashMap::new();
        let mut rows = Vec::new();
        for member in self.held.iter().chain(&opened) {
            lives.insert(member.pid, (member.created, member.exited()));
            rows.push(ProcessRow {
                pid: member.pid,
                ppid: member.creator,
                sid: None,
            });
        }
        lives.insert(leader.pid, (leader.created, leader.exited()));
        let found: HashSet<u32> = window_members(&rows, leader.pid, |parent, child| {
            match (lives.get(&parent), lives.get(&child)) {
                (Some(&(created, exited)), Some(&(child_created, _))) => {
                    windows_link_holds(created, exited, child_created)
                }
                _ => false,
            }
        })
        .into_iter()
        .collect();
        opened.retain(|member| found.contains(&member.pid));
        self.held.extend(opened);
        Ok(())
    }

    fn members_mut(&mut self) -> impl Iterator<Item = &mut Member> {
        self.leader.iter_mut().chain(self.held.iter_mut())
    }
}

/// Every process, as `(id, creator's id)`, from one snapshot. The creator's
/// id is only where to look: the snapshot can name an id that has since
/// passed to another process.
fn list_processes() -> io::Result<Vec<(u32, u32)>> {
    // SAFETY: the call takes plain values and returns a new handle or an
    // error.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }
        .map_err(|error| win32_error_to_io(&error))?;
    // SAFETY: the handle was just returned to this function alone.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot.0 as _) };
    let handle = HANDLE(snapshot.as_raw_handle() as isize);

    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(std::mem::size_of::<PROCESSENTRY32W>())
            .map_err(|_| io::Error::other("PROCESSENTRY32W does not fit its size"))?,
        ..PROCESSENTRY32W::default()
    };
    let mut listed = Vec::new();
    // SAFETY: the snapshot is open for the call and `entry` is a live local
    // with its size set.
    let mut next = unsafe { Process32FirstW(handle, &mut entry) };
    loop {
        match next {
            Ok(()) => listed.push((entry.th32ProcessID, entry.th32ParentProcessID)),
            Err(error) => {
                let error = win32_error_to_io(&error);
                return if error.raw_os_error() == Some(NO_MORE_PROCESSES) {
                    Ok(listed)
                } else {
                    Err(error)
                };
            }
        }
        // SAFETY: as above.
        next = unsafe { Process32NextW(handle, &mut entry) };
    }
}

/// How far `deadline` is, as a wait's milliseconds rounded up; `None` once
/// it has passed. No deadline, or one too far off to count, waits for ever.
fn wait_millis(deadline: Option<Instant>) -> Option<u32> {
    let Some(deadline) = deadline else {
        return Some(INFINITE);
    };
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return None;
    }
    let millis = left
        .as_nanos()
        .div_ceil(Duration::from_millis(1).as_nanos());
    Some(u32::try_from(millis).unwrap_or(INFINITE))
}

/// The rounds of the sweep: what it has held, ended and waits for.
struct Owner<'a> {
    job: &'a JobObject,
    leader_pid: u32,
    roster: Roster,
    rest: TreeEndRest,
    job_ended: bool,
}

impl Owner<'_> {
    /// Takes in every end that has come, without waiting; whether any had.
    fn take_ends(&mut self) -> bool {
        let mut ended = false;
        for member in self.roster.members_mut().filter(|member| member.waiting) {
            if member.handle.liveness() == Liveness::Dead {
                member.waiting = false;
                ended = true;
            }
        }
        ended
    }
}

impl OwnerRounds for Owner<'_> {
    /// Nothing to send: ending a process here cannot be asked for gently.
    fn term_round(&mut self) -> io::Result<bool> {
        Ok(false)
    }

    fn kill_round(&mut self) -> io::Result<usize> {
        if !self.job_ended {
            self.job_ended = true;
            if self.job.terminate().is_err() {
                note_unsent(&mut self.rest, self.leader_pid);
            }
            if let Some(leader) = &mut self.roster.leader {
                leader.waiting = leader.handle.liveness() != Liveness::Dead;
            }
        }
        if let Err(error) = self.roster.read_new() {
            tracing::warn!(%error, "cannot read the window's process tree");
        }
        let mut ended = 0;
        for member in &mut self.roster.held {
            if member.killed {
                continue;
            }
            member.killed = true;
            match member.handle.kill() {
                Ok(()) => {
                    member.waiting = true;
                    ended += 1;
                }
                Err(_) => note_unsent(&mut self.rest, member.pid),
            }
        }
        Ok(ended)
    }

    fn wait(&mut self, deadline: Option<Instant>) -> io::Result<Waited> {
        loop {
            if self.take_ends() {
                return Ok(Waited::Ended);
            }
            // At most what one call can wait on; the rest take their turn.
            let handles: Vec<HANDLE> = self
                .roster
                .members_mut()
                .filter(|member| member.waiting)
                .take(MAXIMUM_WAIT_OBJECTS as usize)
                .map(|member| member.handle.raw_handle())
                .collect();
            if handles.is_empty() {
                return Ok(Waited::Nothing);
            }
            let Some(millis) = wait_millis(deadline) else {
                return Ok(Waited::TimedOut);
            };
            // SAFETY: each handle is open until the member holding it is
            // dropped, which is after this call.
            let event = unsafe { WaitForMultipleObjects(&handles, false, millis) };
            if event == WAIT_TIMEOUT {
                return Ok(Waited::TimedOut);
            }
            let signalled = event.0.wrapping_sub(WAIT_OBJECT_0.0);
            if event == WAIT_FAILED || signalled as usize >= handles.len() {
                return Err(io::Error::last_os_error());
            }
        }
    }

    fn leave_pending_unended(&mut self) {
        for member in self.roster.members_mut().filter(|member| member.waiting) {
            member.waiting = false;
            if !self.rest.unended.contains(&member.pid) {
                self.rest.unended.push(member.pid);
            }
        }
    }

    fn leave_pending_unwaited(&mut self) {
        for member in self.roster.members_mut().filter(|member| member.waiting) {
            member.waiting = false;
            self.rest.unwaited += 1;
        }
    }
}

/// Where a window's sweep is.
enum State {
    /// The tree has not been read.
    Unread,
    /// The tree is read; the rounds have not begun.
    Read(Roster),
    /// One caller is running the rounds.
    Running,
    /// The rounds are over.
    Ended(TreeEndRest),
}

/// The one sweep of a window's process tree: the leader, the job the leader
/// was started in, and where the sweep is.
pub struct TreeSweep {
    leader: ChildProcess,
    job: JobObject,
    state: Mutex<State>,
    ended: Condvar,
}

impl TreeSweep {
    /// The sweep of the tree `leader` leads, which `job` holds: ending the
    /// job ends what is inside it.
    #[must_use]
    pub fn new(leader: ChildProcess, job: JobObject) -> Self {
        Self {
            leader,
            job,
            state: Mutex::new(State::Unread),
            ended: Condvar::new(),
        }
    }

    /// Reads the tree if nobody has, then kills the leader under `gate`'s
    /// lock, unless it has been reaped through `gate`. A leader that has
    /// already exited is not an error. The tree is read first: once the
    /// leader is gone, what it started may end of itself, and with it the
    /// edges that lead below.
    ///
    /// # Errors
    ///
    /// Returns the operating system's error when the leader still runs and
    /// cannot be killed.
    pub fn kill_leader(&self, gate: &ReapGate) -> io::Result<()> {
        self.read_first();
        gate.signal_unless_reaped(|| self.leader.kill())
            .unwrap_or(Ok(()))
    }

    /// Reads the tree if nobody has; does nothing once it has been read or
    /// the rounds have begun. Waits for no process.
    pub fn read_first(&self) {
        let mut state = lock(&self.state);
        if matches!(*state, State::Unread) {
            *state = State::Read(self.read_roster());
        }
    }

    /// Ends the job and every member of the tree, round by round, and waits
    /// for them to end, within [`crate::TREE_END_LIMIT`]. The rounds run
    /// once, in whichever call comes first; any other call waits for them to
    /// end and returns the same rest, as does one after the end. Holds no
    /// lock while the rounds run.
    pub fn run(&self) -> TreeEndRest {
        let held = {
            let mut state = lock(&self.state);
            loop {
                match &*state {
                    State::Ended(rest) => return rest.clone(),
                    State::Running => {
                        state = self
                            .ended
                            .wait(state)
                            .unwrap_or_else(PoisonError::into_inner);
                    }
                    State::Unread | State::Read(_) => break,
                }
            }
            match std::mem::replace(&mut *state, State::Running) {
                State::Read(roster) => Some(roster),
                _ => None,
            }
        };
        let mut ending = Ending {
            sweep: self,
            rest: None,
        };
        let roster = held.unwrap_or_else(|| self.read_roster());
        let rest = self.sweep(roster);
        ending.rest = Some(rest.clone());
        rest
    }

    /// Ends the job now, without waiting. Ending it again does nothing.
    ///
    /// # Errors
    ///
    /// Returns the operating system's error when the job cannot be ended.
    pub fn end_job(&self) -> Result<(), crate::OsError> {
        self.job.terminate()
    }

    fn read_roster(&self) -> Roster {
        let leader = match self.leader.duplicate_handle() {
            Ok(handle) => {
                let handle = ProcessHandle::adopt(handle);
                match handle.created_ticks() {
                    Ok(created) => Some(Member {
                        pid: self.leader.id(),
                        created,
                        creator: 0,
                        handle,
                        killed: true,
                        waiting: false,
                    }),
                    Err(error) => {
                        tracing::warn!(%error, "cannot read when the window's leader started");
                        None
                    }
                }
            }
            Err(error) => {
                tracing::warn!(%error, "cannot hold the window's leader");
                None
            }
        };
        let mut roster = Roster {
            leader,
            held: Vec::new(),
        };
        if let Err(error) = roster.read_new() {
            tracing::warn!(%error, "cannot read the window's process tree");
        }
        roster
    }

    fn sweep(&self, roster: Roster) -> TreeEndRest {
        let mut owner = Owner {
            job: &self.job,
            leader_pid: self.leader.id(),
            roster,
            rest: TreeEndRest::default(),
            job_ended: false,
        };
        let limits = RoundLimits {
            grace: Duration::ZERO,
            limit: crate::TREE_END_LIMIT,
            rounds: KILL_ROUNDS,
        };
        if let Err(error) = run_owner(&mut owner, &limits) {
            tracing::warn!(%error, "cannot wait for the window's process tree to end");
            owner.leave_pending_unended();
        }
        owner.rest
    }
}

/// Publishes the end of the rounds when dropped, also when they unwind, so a
/// caller waiting for them is never left waiting.
struct Ending<'a> {
    sweep: &'a TreeSweep,
    /// `None` until the rounds return.
    rest: Option<TreeEndRest>,
}

impl Drop for Ending<'_> {
    fn drop(&mut self) {
        // Unwound rounds ended nothing known and waited for nothing.
        let rest = self.rest.take().unwrap_or_else(|| TreeEndRest {
            unwaited: 1,
            ..TreeEndRest::default()
        });
        *lock(&self.sweep.state) = State::Ended(rest);
        self.sweep.ended.notify_all();
    }
}

impl std::fmt::Debug for TreeSweep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TreeSweep")
            .field("leader", &self.leader.id())
            .finish_non_exhaustive()
    }
}
