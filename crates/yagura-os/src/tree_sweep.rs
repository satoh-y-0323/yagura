//! The rounds of a sweep that ends a window's process tree, shared by every
//! platform's owner of a tree.
//!
//! An owner reads the tree, ends what it has not ended yet, waits for an end
//! and reads again: [`run_owner`] closes once nothing is left to wait for,
//! at the limit, or after a bounded number of rounds that each ended
//! something new. What an owner reads, ends and waits on is its own
//! ([`OwnerRounds`]).

use std::io;
use std::time::{Duration, Instant};

/// The kill rounds that end something new a sweep runs at most: what stops a
/// tree that keeps growing as fast as it is ended.
pub(crate) const KILL_ROUNDS: usize = 64;

/// What a sweep could not finish.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TreeEndRest {
    /// Processes a send to failed. A process group or cgroup whose send
    /// failed is listed by the leader's id.
    pub unsent: Vec<u32>,
    /// Processes ended that had not ended when the owner's wait reached its
    /// limit.
    pub unended: Vec<u32>,
    /// Processes ended whose end the owner could not wait for.
    pub unwaited: usize,
}

/// Records `pid` as unsent once.
pub(crate) fn note_unsent(rest: &mut TreeEndRest, pid: u32) {
    if !rest.unsent.contains(&pid) {
        rest.unsent.push(pid);
    }
}

/// How the owner's wait turned out.
pub(crate) enum Waited {
    /// Some processes ended.
    Ended,
    /// Nothing is left that can be waited for.
    Nothing,
    /// The limit has passed.
    TimedOut,
}

/// The bounds of a sweep's rounds.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RoundLimits {
    /// The pause between the first, gentle round and the kill rounds.
    pub(crate) grace: Duration,
    /// How long the owner waits for the processes it ended, from its first
    /// kill round.
    pub(crate) limit: Duration,
    /// The kill rounds that end something new a sweep runs at most.
    pub(crate) rounds: usize,
}

/// The owner's side of a sweep, as each platform reads, ends and waits.
pub(crate) trait OwnerRounds {
    /// The gentle round (a termination request); whether one went out. An
    /// owner with no such step returns false.
    fn term_round(&mut self) -> io::Result<bool>;
    /// Reads the tree, watches and ends what it has not ended yet, and
    /// returns how many new processes it ended.
    fn kill_round(&mut self) -> io::Result<usize>;
    fn wait(&mut self, deadline: Option<Instant>) -> io::Result<Waited>;
    /// Records what the owner still waits for as not ended.
    fn leave_pending_unended(&mut self);
    /// Records what is left pending as not waited for.
    fn leave_pending_unwaited(&mut self);
}

/// The owner's rounds: after the gentle round and the grace period, ends
/// until a round finds nothing new, waits for an end and reads again; closes
/// once nothing is left to wait for, at the limit, or after `rounds` rounds
/// that ended something new.
pub(crate) fn run_owner(owner: &mut impl OwnerRounds, limits: &RoundLimits) -> io::Result<()> {
    if owner.term_round()? && !limits.grace.is_zero() {
        std::thread::sleep(limits.grace);
    }
    let deadline = Instant::now().checked_add(limits.limit);
    let mut rounds = 0;
    loop {
        if owner.kill_round()? > 0 {
            rounds += 1;
            if rounds >= limits.rounds {
                owner.leave_pending_unwaited();
                return Ok(());
            }
            continue;
        }
        match owner.wait(deadline)? {
            Waited::Ended => {}
            Waited::Nothing => {
                owner.leave_pending_unwaited();
                return Ok(());
            }
            Waited::TimedOut => {
                owner.leave_pending_unended();
                owner.kill_round()?;
                owner.leave_pending_unwaited();
                return Ok(());
            }
        }
    }
}
