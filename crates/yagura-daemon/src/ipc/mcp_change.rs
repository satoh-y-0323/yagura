//! What the daemon knows about the one MCP registration change that can run
//! at a time, so a connection that did not start it (or that connected after
//! it ended) can still learn that it is running and how it ended.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::sync::OwnedSemaphorePermit;
use yagura_protocol::{
    DaemonPush, McpRegistrationAction, McpRegistrationStatusInfo, McpRegistrationStep,
    McpRunningChange,
};

use crate::approval::{ApprovalBroker, ApproverRegistration};

/// The outcome of one change: everything a result push carries.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct McpChangeOutcome {
    pub(crate) request_id: u64,
    pub(crate) profile: String,
    pub(crate) action: McpRegistrationAction,
    pub(crate) steps: Vec<McpRegistrationStep>,
    pub(crate) error: Option<String>,
    pub(crate) status: McpRegistrationStatusInfo,
}

impl McpChangeOutcome {
    /// The result push for this outcome. `replay` marks the copy sent to one
    /// connection right after it registers; the live completion sent to every
    /// approver is `false`. One builder serves both.
    pub(crate) fn push(&self, replay: bool) -> DaemonPush {
        DaemonPush::McpRegistrationResult {
            request_id: self.request_id,
            profile: self.profile.clone(),
            action: self.action,
            steps: self.steps.clone(),
            error: self.error.clone(),
            status: self.status.clone(),
            replay,
        }
    }
}

enum State {
    None,
    Running(McpRunningChange),
    Finished(Box<McpChangeOutcome>),
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The daemon's single record of the change in progress or the last one that
/// finished. Its lock is never held while pushing to an approver.
pub(crate) struct McpChangeLedger {
    state: Arc<Mutex<State>>,
}

impl McpChangeLedger {
    pub(crate) fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State::None)),
        }
    }

    /// Records `change` as running, together with the permit that admitted
    /// it. The ledger goes back to "none" when the returned value is dropped
    /// without [`RunningMcpChange::finish`], whichever way the task ended.
    pub(crate) fn begin(
        &self,
        permit: OwnedSemaphorePermit,
        change: McpRunningChange,
    ) -> RunningMcpChange {
        *lock(&self.state) = State::Running(change);
        RunningMcpChange {
            state: Arc::clone(&self.state),
            permit: Some(permit),
            finished: false,
        }
    }

    /// The change running now, if any.
    pub(crate) fn running(&self) -> Option<McpRunningChange> {
        match &*lock(&self.state) {
            State::Running(change) => Some(change.clone()),
            State::None | State::Finished(_) => None,
        }
    }

    /// The last finished outcome, if no newer change has begun. Takes the
    /// proof of an approver registration so the read cannot come before the
    /// approver is registered: an outcome finishing after that reaches it as a
    /// live push, and one finished before is found here.
    pub(crate) fn copy_for(
        &self,
        _registration: &ApproverRegistration,
    ) -> Option<McpChangeOutcome> {
        match &*lock(&self.state) {
            State::Finished(outcome) => Some(McpChangeOutcome::clone(outcome)),
            State::None | State::Running(_) => None,
        }
    }
}

/// A change that holds the daemon's only change slot and the ledger's
/// "running" record. Dropping it unfinished clears the record.
pub(crate) struct RunningMcpChange {
    state: Arc<Mutex<State>>,
    permit: Option<OwnedSemaphorePermit>,
    finished: bool,
}

impl RunningMcpChange {
    /// Ends the change: the ledger becomes "finished" first, then the slot is
    /// released, then every approver is pushed the live result.
    pub(crate) fn finish(mut self, outcome: McpChangeOutcome, broker: &ApprovalBroker) {
        let push = outcome.push(false);
        *lock(&self.state) = State::Finished(Box::new(outcome));
        self.finished = true;
        drop(self.permit.take());
        broker.notify_approvers(&push);
    }
}

impl Drop for RunningMcpChange {
    fn drop(&mut self) {
        if !self.finished {
            *lock(&self.state) = State::None;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::{Arc, Mutex, OnceLock};

    use tokio::sync::Semaphore;
    use yagura_protocol::{
        DaemonPush, McpRegistrationAction, McpRegistrationState, McpRegistrationStatusInfo,
        McpRunningChange,
    };

    use super::{McpChangeLedger, McpChangeOutcome};
    use crate::approval::{ApprovalBroker, ApproverRegistration, ApproverSink};

    fn running_change() -> McpRunningChange {
        McpRunningChange {
            request_id: 9,
            profile: "lima".to_string(),
            action: McpRegistrationAction::Register,
        }
    }

    fn outcome() -> McpChangeOutcome {
        McpChangeOutcome {
            request_id: 9,
            profile: "lima".to_string(),
            action: McpRegistrationAction::Register,
            steps: Vec::new(),
            error: None,
            status: McpRegistrationStatusInfo {
                profile: "lima".to_string(),
                state: McpRegistrationState::Registered,
                differs_in: Vec::new(),
                reason: None,
                add: None,
                remove: None,
                refused_by_claim: None,
            },
        }
    }

    fn one_permit() -> (Arc<Semaphore>, tokio::sync::OwnedSemaphorePermit) {
        let permits = Arc::new(Semaphore::new(1));
        let permit = Arc::clone(&permits)
            .try_acquire_owned()
            .expect("the only permit is free");
        (permits, permit)
    }

    /// What the ledger said, and what was pushed, at the moment a push
    /// reached this approver.
    #[derive(Debug, PartialEq)]
    struct Seen {
        running: Option<McpRunningChange>,
        copy: Option<McpChangeOutcome>,
        pushed: DaemonPush,
    }

    /// An approver that reads the ledger from inside `push`, with the proof
    /// of its own registration, the way a real approver's registration
    /// could race a completion.
    struct ReadsLedger {
        ledger: Arc<McpChangeLedger>,
        registration: Arc<OnceLock<ApproverRegistration>>,
        seen: Mutex<Vec<Seen>>,
    }

    impl ApproverSink for ReadsLedger {
        fn push(&self, msg: &DaemonPush) -> bool {
            let registration = self
                .registration
                .get()
                .expect("a push only comes after the approver registered");
            self.seen.lock().unwrap().push(Seen {
                running: self.ledger.running(),
                copy: self.ledger.copy_for(registration),
                pushed: msg.clone(),
            });
            true
        }
    }

    struct Quiet;

    impl ApproverSink for Quiet {
        fn push(&self, _msg: &DaemonPush) -> bool {
            true
        }
    }

    fn register_quiet(broker: &ApprovalBroker, conn: u64) -> ApproverRegistration {
        broker.register_approver(conn, Arc::new(Quiet))
    }

    #[test]
    fn a_finished_change_is_in_the_ledger_before_any_approver_is_pushed_to() {
        let broker = ApprovalBroker::new("nonce");
        let ledger = Arc::new(McpChangeLedger::new());
        let registration = Arc::new(OnceLock::new());
        let probe = Arc::new(ReadsLedger {
            ledger: Arc::clone(&ledger),
            registration: Arc::clone(&registration),
            seen: Mutex::new(Vec::new()),
        });
        let proof = broker.register_approver(1, Arc::clone(&probe) as Arc<dyn ApproverSink>);
        assert!(registration.set(proof).is_ok());

        let (_permits, permit) = one_permit();
        let running = ledger.begin(permit, running_change());
        running.finish(outcome(), &broker);

        let seen = probe.seen.lock().unwrap();
        assert_eq!(
            *seen,
            vec![Seen {
                running: None,
                copy: Some(outcome()),
                pushed: outcome().push(false),
            }],
            "the push must find the ledger already finished, and carry a live result"
        );
    }

    #[test]
    fn a_running_change_dropped_without_finishing_leaves_none_and_frees_its_permit() {
        let broker = ApprovalBroker::new("nonce");
        let proof = register_quiet(&broker, 1);
        let ledger = McpChangeLedger::new();

        let (permits, permit) = one_permit();
        let running = ledger.begin(permit, running_change());
        assert_eq!(permits.available_permits(), 0, "the change holds the slot");
        drop(running);
        assert_eq!(ledger.running(), None);
        assert_eq!(
            ledger.copy_for(&proof),
            None,
            "a change that never finished has no result to copy"
        );
        assert_eq!(permits.available_permits(), 1, "the slot is free again");

        let (permits, permit) = one_permit();
        let unwound = catch_unwind(AssertUnwindSafe(|| {
            let _running = ledger.begin(permit, running_change());
            panic!("the change's task panicked");
        }));
        assert!(unwound.is_err());
        assert_eq!(ledger.running(), None, "a panic leaves no running change");
        assert_eq!(permits.available_permits(), 1);
    }

    #[test]
    fn a_running_change_is_listed_without_a_copy_and_a_finished_one_is_copied_without_listing() {
        let broker = ApprovalBroker::new("nonce");
        let proof = register_quiet(&broker, 1);
        let ledger = McpChangeLedger::new();
        assert_eq!(ledger.running(), None);
        assert_eq!(ledger.copy_for(&proof), None);

        let (_permits, permit) = one_permit();
        let running = ledger.begin(permit, running_change());
        assert_eq!(ledger.running(), Some(running_change()));
        assert_eq!(
            ledger.copy_for(&proof),
            None,
            "a change still running has no result to copy"
        );

        running.finish(outcome(), &broker);
        assert_eq!(ledger.running(), None);
        assert_eq!(ledger.copy_for(&proof), Some(outcome()));
        assert_eq!(
            outcome().push(true),
            match outcome().push(false) {
                DaemonPush::McpRegistrationResult {
                    request_id,
                    profile,
                    action,
                    steps,
                    error,
                    status,
                    ..
                } => DaemonPush::McpRegistrationResult {
                    request_id,
                    profile,
                    action,
                    steps,
                    error,
                    status,
                    replay: true,
                },
                other => panic!("expected a result push, got {other:?}"),
            },
            "one builder makes the live push and the copy, differing only in replay"
        );
    }
}
