//! Where a task window's last report to its plan's owner stands: still
//! waiting on a live owner, released by a new instruction, or left with no
//! reader. And whether the window, of a task or not, still owes a report.

use std::sync::Mutex;

use tokio::sync::watch;
use yagura_protocol::{DetectedStatus, ReportState, TaskReportMark};

use crate::pty::lock_recover;
use crate::waiter::StatusAt;

/// A change to what a task report waits on, made under its plan's lock.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ReportChange<'a> {
    /// The window's task binding ended: the report has no reader for good.
    Unbound,
    /// The plan named a new owner (alive when named): the report now waits
    /// on it.
    NewOwner(&'a str),
}

/// One window's count of new instructions, its typed-ahead mark, the mark its
/// last task report left and whether it owes a report. Memory only: a daemon
/// boot starts with none, but for the report owed, which the window's row
/// keeps.
///
/// A leaf lock: nothing else is locked while it is held.
#[derive(Debug, Default)]
pub(crate) struct TaskReport {
    state: Mutex<State>,
    /// Whether the window has sent no report since it opened, or since an
    /// instruction last arrived. An instruction typed ahead of a report
    /// counts as one the report answers: it was there when it was sent.
    owed: watch::Sender<bool>,
}

#[derive(Debug, Default)]
struct State {
    /// New instructions that reached the window's CLI. Never decreases.
    instructions: u64,
    /// One past the status generation an instruction last arrived at while
    /// the window was running or unknown; 0 for none.
    ahead_at: u64,
    /// One past the status generation the window last came to rest at
    /// (waiting for input or idle); 0 for none.
    rest_at: u64,
    /// The status generation at which a line was typed into the window, at
    /// rest and owing nothing, when that alone is why it owes a report now.
    typed_at: Option<u64>,
    /// The latest status generation at which the window was seen neither at
    /// rest nor exited.
    active_at: u64,
    mark: Option<Mark>,
}

/// What one task report left.
#[derive(Debug, Clone)]
struct Mark {
    /// The report's number in this window for this daemon boot, from 1.
    seq: u64,
    /// The owner the report was delivered to; `None` when none was alive.
    owner: Option<String>,
    /// [`State::instructions`] when the report was sent.
    instructions: u64,
    /// Why the report no longer stands whatever happens next; `None` while
    /// it may still stand.
    released: Option<Released>,
}

/// A report on its way, as [`TaskReport::reported`] recorded it.
#[derive(Debug)]
pub(crate) struct SentReport {
    was_owed: bool,
}

/// Why a report was released for good.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Released {
    /// An instruction typed ahead was still to be read when it was sent.
    TypedAhead,
    /// No owner was alive when it was sent, or the task binding ended.
    NoReader,
}

/// Whether a CLI in `status` has ended its turn and waits for a next line.
fn at_rest(status: DetectedStatus) -> bool {
    matches!(status, DetectedStatus::WaitingInput | DetectedStatus::Idle)
}

impl TaskReport {
    /// A window that never reported to this daemon; `owed` is whether it owes
    /// a report.
    pub(crate) fn new(owed: bool) -> Self {
        Self {
            state: Mutex::default(),
            owed: watch::Sender::new(owed),
        }
    }

    /// Whether the window owes a report.
    pub(crate) fn owed(&self) -> bool {
        *self.owed.borrow()
    }

    /// Whether the window, having exited, still owes a report. A line typed
    /// into it at rest, after which it was only ever seen at rest, started no
    /// work, so none is owed for it any more.
    pub(crate) fn owed_at_exit(&self) -> bool {
        let mut state = lock_recover(&self.state);
        if state
            .typed_at
            .take()
            .is_some_and(|typed_at| state.active_at <= typed_at)
        {
            self.owe(&mut state, false);
        }
        *self.owed.borrow()
    }

    /// Records in `state` whether a report is owed, for certain, and returns
    /// whether one was. Wakes the watchers only when that changes: one that
    /// follows an exited window asks again each time it is woken.
    fn owe(&self, state: &mut State, owed: bool) -> bool {
        state.typed_at = None;
        let mut was_owed = owed;
        self.owed.send_if_modified(|current| {
            was_owed = std::mem::replace(current, owed);
            was_owed != owed
        });
        was_owed
    }

    /// A receiver of whether the window owes a report.
    pub(crate) fn watch_owed(&self) -> watch::Receiver<bool> {
        self.owed.subscribe()
    }

    /// Records that the window sends a report, before it is delivered, so an
    /// exit right after it never finds it owed. A report that is refused after
    /// all is still owed as before ([`Self::report_refused`]).
    pub(crate) fn reported(&self) -> SentReport {
        SentReport {
            was_owed: self.owe(&mut lock_recover(&self.state), false),
        }
    }

    /// Records that the exit of the window, which owed a report, was told, or
    /// that there is nobody to tell: no other daemon tells it again.
    pub(crate) fn exit_told(&self) {
        self.owe(&mut lock_recover(&self.state), false);
    }

    /// Takes back [`Self::exit_told`]: the exit is on its way anew, and lost
    /// if the daemon ends before it arrives.
    pub(crate) fn exit_untold(&self) {
        self.owe(&mut lock_recover(&self.state), true);
    }

    /// Takes back what [`Self::reported`] recorded as `sent`, whatever
    /// arrived since then: the work it was about is still unreported.
    pub(crate) fn report_refused(&self, sent: SentReport) {
        if sent.was_owed {
            self.owe(&mut lock_recover(&self.state), true);
        }
    }

    /// Counts a new instruction in `state`; a report is owed for it when it
    /// hands the CLI `work`.
    fn instructed(&self, state: &mut State, work: bool) {
        state.instructions = state.instructions.saturating_add(1);
        if work {
            self.owe(state, true);
        }
    }

    /// Counts a new instruction handed to the CLI as it asked for one (a door
    /// read), which is never ahead of the CLI's turn. `work` is whether it
    /// hands the CLI any, rather than news of other windows alone.
    pub(crate) fn instruction_taken(&self, work: bool) {
        self.instructed(&mut lock_recover(&self.state), work);
    }

    /// Counts new work handed to the window's CLI (a message or a push; never
    /// an interrupt) while its confirmed status was `at`. One that arrives
    /// while the window runs, or while its status is unknown, may be read by
    /// the CLI only after a report sent later in the same turn, so that report
    /// is born released.
    pub(crate) fn instruction_arrived(&self, at: &StatusAt) {
        self.handed_over(at, true);
    }

    /// [`Self::instruction_arrived`] for a line submitted in the window's
    /// terminal. The answer to what the window asks its user is counted, but
    /// no report is owed for it: it goes on with the work it had.
    pub(crate) fn line_typed(&self, at: &StatusAt) {
        let mut state = lock_recover(&self.state);
        let owed = *self.owed.borrow();
        let started_nothing = state.typed_at.filter(|_| owed);
        let work = !matches!(
            at.status,
            DetectedStatus::WaitingApproval | DetectedStatus::Exited
        );
        self.arrived(&mut state, at, work);
        if at_rest(at.status) {
            state.typed_at = if owed {
                started_nothing
            } else {
                Some(at.generation)
            };
        }
    }

    /// [`Self::instruction_arrived`] for a push of the window's inbox; `work`
    /// is as for [`Self::instruction_taken`].
    pub(crate) fn handed_over(&self, at: &StatusAt, work: bool) {
        self.arrived(&mut lock_recover(&self.state), at, work);
    }

    fn arrived(&self, state: &mut State, at: &StatusAt, work: bool) {
        self.instructed(state, work);
        if matches!(
            at.status,
            DetectedStatus::Running | DetectedStatus::Unknown(_)
        ) {
            state.ahead_at = state.ahead_at.max(at.generation.saturating_add(1));
        }
    }

    /// Records the status `at` the window confirmed. One at which it comes to
    /// rest ends every instruction typed ahead before it.
    pub(crate) fn confirmed(&self, at: &StatusAt) {
        let mut state = lock_recover(&self.state);
        if at_rest(at.status) {
            state.rest_at = state.rest_at.max(at.generation.saturating_add(1));
        } else if at.status != DetectedStatus::Exited {
            state.active_at = state.active_at.max(at.generation);
        }
    }

    /// Leaves the mark of a task report delivered to `owner`, or to no one
    /// (`None`: the owner was not alive), under the next `seq`.
    pub(crate) fn place(&self, owner: Option<&str>) {
        let mut state = lock_recover(&self.state);
        let seq = state
            .mark
            .as_ref()
            .map_or(1, |mark| mark.seq.saturating_add(1));
        let typed_ahead = state.ahead_at > state.rest_at;
        let instructions = state.instructions;
        state.mark = Some(Mark {
            seq,
            owner: owner.map(str::to_string),
            instructions,
            // A report sent behind unread work is released by that work,
            // whether or not anyone would have read it.
            released: if typed_ahead {
                Some(Released::TypedAhead)
            } else if owner.is_none() {
                Some(Released::NoReader)
            } else {
                None
            },
        });
    }

    /// Applies `change` to the mark, if any. `owner_alive` tells whether the
    /// owner the mark waits on now is alive; it is called with no lock held.
    ///
    /// A new owner leaves a released report released. When it makes a report
    /// that did not stand stand again, the mark moves to the next `seq`, so
    /// a reader that saw it released accepts the change.
    pub(crate) fn apply(&self, change: ReportChange<'_>, owner_alive: impl FnOnce(&str) -> bool) {
        let previous_owner = {
            let mut state = lock_recover(&self.state);
            let Some(mark) = state.mark.as_mut() else {
                return;
            };
            if mark.released.is_some() {
                return;
            }
            if let ReportChange::Unbound = change {
                mark.released = Some(Released::NoReader);
                return;
            }
            mark.owner.clone()
        };
        let ReportChange::NewOwner(owner) = change else {
            return;
        };
        let was_alive = previous_owner.as_deref().is_some_and(owner_alive);
        let mut state = lock_recover(&self.state);
        let instructions = state.instructions;
        let Some(mark) = state.mark.as_mut() else {
            return;
        };
        let stood = was_alive && mark.instructions == instructions;
        mark.owner = Some(owner.to_string());
        if !stood && mark.instructions == instructions {
            mark.seq = mark.seq.saturating_add(1);
        }
    }

    /// The fact as it reads now, `owner_alive` telling whether the owner the
    /// report waits on is alive; `None` for a window that sent no task
    /// report in this daemon boot.
    pub(crate) fn fact(&self, owner_alive: impl FnOnce(&str) -> bool) -> Option<TaskReportMark> {
        let (mark, instructions) = {
            let state = lock_recover(&self.state);
            (state.mark.clone()?, state.instructions)
        };
        let instructed =
            mark.released == Some(Released::TypedAhead) || mark.instructions != instructions;
        // Checked first: a report an instruction released no longer waits on
        // anyone, so its reader's end changes nothing.
        let state = if instructed {
            ReportState::Instruction
        } else if mark.released.is_some() || !mark.owner.as_deref().is_some_and(owner_alive) {
            ReportState::NoReader
        } else {
            ReportState::Standing
        };
        Some(TaskReportMark {
            seq: mark.seq,
            state,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_is_owed_until_it_is_sent_and_again_for_a_later_instruction() {
        let report = TaskReport::new(true);
        report.instruction_taken(true);
        assert!(report.owed());
        let _ = report.reported();
        assert!(!report.owed());
        report.instruction_taken(false);
        assert!(!report.owed(), "news of another window asks for nothing");
        report.instruction_taken(true);
        assert!(report.owed());
    }

    #[test]
    fn a_refused_report_is_still_owed_but_never_owed_anew() {
        let report = TaskReport::new(true);
        let sent = report.reported();
        report.report_refused(sent);
        assert!(report.owed());

        // Neither news nor a line that may be nothing takes its place.
        let window = Reported::at(DetectedStatus::Idle);
        window.report.instruction_taken(true);
        let sent = window.report.reported();
        window.report.instruction_taken(false);
        window.typed();
        window.report.report_refused(sent);
        assert!(window.owed_once_exited());

        // One more report after an accepted one is owed by nobody.
        let _ = report.reported();
        let sent = report.reported();
        report.report_refused(sent);
        assert!(!report.owed());
    }

    /// A window that reported, and the statuses it is confirmed in.
    struct Reported {
        report: TaskReport,
        at: StatusAt,
    }

    impl Reported {
        fn at(status: DetectedStatus) -> Self {
            let now = tokio::time::Instant::now();
            let mut window = Self {
                report: TaskReport::new(true),
                at: StatusAt {
                    status,
                    changed_at: now,
                    evidence_since: now,
                    generation: 0,
                },
            };
            window.turns(status);
            let _ = window.report.reported();
            window
        }

        fn turns(&mut self, status: DetectedStatus) {
            self.at.status = status;
            self.at.generation += 1;
            self.report.confirmed(&self.at);
        }

        fn typed(&self) {
            self.report.line_typed(&self.at);
        }

        fn owed_once_exited(mut self) -> bool {
            self.turns(DetectedStatus::Exited);
            self.report.owed_at_exit()
        }
    }

    const UNKNOWN: DetectedStatus =
        DetectedStatus::Unknown(yagura_protocol::UnknownReason::NoRuleMatched);

    #[test]
    fn the_answer_to_an_approval_is_an_instruction_but_owes_no_report() {
        let window = Reported::at(DetectedStatus::WaitingApproval);
        let before = lock_recover(&window.report.state).instructions;
        window.typed();
        assert!(!window.report.owed());
        assert_eq!(lock_recover(&window.report.state).instructions, before + 1);
        // What the daemon itself hands over meanwhile is work.
        window.report.instruction_arrived(&window.at);
        assert!(window.owed_once_exited());
    }

    #[test]
    fn a_line_typed_into_a_window_that_stayed_at_rest_owes_no_report_at_the_exit() {
        for (typed_at, then) in [
            (DetectedStatus::Idle, DetectedStatus::WaitingInput),
            (DetectedStatus::WaitingInput, DetectedStatus::Idle),
        ] {
            let mut window = Reported::at(typed_at);
            window.typed();
            assert!(window.report.owed(), "it may have started work");
            window.typed();
            window.turns(then);
            window.typed();
            assert!(!window.owed_once_exited(), "typed at {typed_at:?}");
        }
    }

    #[test]
    fn a_typed_line_owes_a_report_unless_it_surely_started_nothing() {
        for rest in [DetectedStatus::Idle, DetectedStatus::WaitingInput] {
            for left_for in [
                DetectedStatus::Running,
                DetectedStatus::WaitingApproval,
                UNKNOWN,
            ] {
                let mut window = Reported::at(rest);
                window.typed();
                window.turns(left_for);
                window.turns(rest);
                window.typed();
                assert!(window.owed_once_exited(), "left {rest:?} for {left_for:?}");
            }
        }
        for typed_at in [DetectedStatus::Running, UNKNOWN] {
            let mut window = Reported::at(typed_at);
            window.typed();
            window.turns(DetectedStatus::Idle);
            window.typed();
            assert!(window.owed_once_exited(), "typed at {typed_at:?}");
        }
        // Handed over by the daemon, before the line or after it.
        for typed_first in [false, true] {
            let window = Reported::at(DetectedStatus::Idle);
            if typed_first {
                window.typed();
            }
            window.report.instruction_arrived(&window.at);
            window.typed();
            assert!(window.owed_once_exited(), "typed first: {typed_first}");
        }
    }

    #[test]
    fn a_line_typed_after_the_next_report_is_judged_by_what_followed_it() {
        let mut window = Reported::at(DetectedStatus::Idle);
        window.typed();
        window.turns(DetectedStatus::Running);
        let _ = window.report.reported();
        window.turns(DetectedStatus::Idle);
        window.typed();
        assert!(!window.owed_once_exited());
    }
}
