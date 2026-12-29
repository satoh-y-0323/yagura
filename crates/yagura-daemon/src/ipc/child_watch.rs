//! Tells the window a window reports to when that window stops for its user:
//! it has waited for approval for a while, or it exited and still owes a
//! report. One task follows each window; [`super::report`] decides whom it
//! reports to and carries the event there.

use std::sync::{Arc, Weak};
use std::time::Duration;

use tokio::time::sleep_until;
use yagura_protocol::WindowEventKind;

use crate::window::{ApprovalWait, WindowEntry, WindowRegistry};

use super::plan::PlanRuntime;
use super::report::{ChildEvent, ReportInboxes, resolve_parent_of};

/// What every window's watch works with. Held strongly by the serving IPC
/// server alone: a watch that finds it gone tells nothing more.
pub(super) struct ChildWatch {
    registry: Arc<WindowRegistry>,
    reports: Arc<ReportInboxes>,
    ledger: Arc<PlanRuntime>,
}

/// The approval wait that was told, and where it was.
struct Told {
    /// [`ApprovalWait::wait`] of the wait, which is told once.
    wait: u64,
    /// The window told and the event; `None` when there was nobody to tell.
    to: Option<(String, Arc<ChildEvent>)>,
}

impl ChildWatch {
    /// Follows every window `registry` holds, and each it registers later.
    pub(super) fn install(
        registry: &Arc<WindowRegistry>,
        reports: Arc<ReportInboxes>,
        ledger: Arc<PlanRuntime>,
    ) -> Arc<Self> {
        let watch = Arc::new(Self {
            registry: Arc::clone(registry),
            reports,
            ledger,
        });
        let delay = Duration::from_secs(registry.config().approval_wait_notice_secs);
        let installed = Arc::downgrade(&watch);
        registry.set_child_watcher(Box::new(move |entry| {
            // Only unreachable outside a runtime (a drop during shutdown),
            // where nothing could be told anyway.
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                runtime.spawn(follow(
                    Weak::clone(&installed),
                    Arc::downgrade(entry),
                    delay,
                ));
            }
        }));
        watch
    }

    /// Tells the window `entry` reports to that `entry` waits for approval,
    /// unless `changed` says the wait may be over by the time that window is
    /// known: `None` then.
    async fn tell_waiting(
        &self,
        entry: &WindowEntry,
        wait: u64,
        changed: impl FnOnce() -> bool,
    ) -> Option<Told> {
        let parent = resolve_parent_of(&self.ledger, &self.registry, entry).await;
        if changed() {
            return None;
        }
        let to = parent.map(|parent| {
            let event = ChildEvent::new(entry, WindowEventKind::WaitingApproval);
            self.reports.raise(&parent, Arc::clone(&event));
            (parent, event)
        });
        Some(Told { wait, to })
    }

    /// Tells the window `entry` reported to that `entry` exited, when it
    /// still owes a report. Returns whether that is done, also when there was
    /// nobody to tell.
    async fn tell_exited(&self, entry: &WindowEntry) -> bool {
        // A daemon that stops ends its windows with it.
        let untold = || !self.registry.is_shutting_down() && entry.task_report().owed_at_exit();
        if !untold() {
            return false;
        }
        let parent = resolve_parent_of(&self.ledger, &self.registry, entry).await;
        // Asked again: a report on its way as the window exited may have
        // arrived meanwhile.
        if !untold() {
            return false;
        }
        match parent {
            Some(parent) => {
                let event = ChildEvent::new(entry, WindowEventKind::Exited);
                self.reports.raise(&parent, event);
            }
            None => entry.task_report().exit_told(),
        }
        true
    }

    /// Takes back what `told` told, once its wait is over.
    fn retract(&self, told: Option<Told>) {
        if let Some((parent, event)) = told.and_then(|told| told.to) {
            self.reports.retract(&parent, &event);
        }
    }
}

/// Follows one window until its entry is gone, telling an approval wait once
/// it was seen to wait for `delay`, and its exit once it owes a report. Keeps
/// whether it owes one in its row, for the next daemon that takes the window
/// back. Holds the entry only for a moment at a time, so it never keeps a
/// window alive.
async fn follow(watch: Weak<ChildWatch>, entry: Weak<WindowEntry>, delay: Duration) {
    let Some((mut approval, mut owed)) = entry
        .upgrade()
        .map(|entry| (entry.watch_approval(), entry.task_report().watch_owed()))
    else {
        return;
    };
    let mut told: Option<Told> = None;
    let mut exit_told = false;
    loop {
        let stands = *approval.borrow_and_update();
        if told
            .as_ref()
            .is_some_and(|told| stands.wait() != Some(told.wait))
            && let Some(watch) = watch.upgrade()
        {
            watch.retract(told.take());
        }
        let due = match stands {
            // One that owes no report may yet: the report it sent last can
            // still be refused.
            ApprovalWait::Exited if !exit_told => {
                let (Some(watch), Some(entry)) = (watch.upgrade(), entry.upgrade()) else {
                    return;
                };
                exit_told = watch.tell_exited(&entry).await;
                None
            }
            ApprovalWait::Waiting {
                wait,
                waited,
                since: Some(since),
            } if told.is_none() => since
                .checked_add(delay.saturating_sub(waited))
                .map(|due| (wait, due)),
            _ => None,
        };
        tokio::select! {
            // A wait that ended as it fell due is over.
            biased;
            changed = approval.changed() => if changed.is_err() {
                if let Some(watch) = watch.upgrade() {
                    watch.retract(told);
                }
                return;
            },
            changed = owed.changed() => {
                let Some(entry) = entry.upgrade().filter(|_| changed.is_ok()) else {
                    return;
                };
                entry.update_row();
            }
            wait = async {
                match due {
                    Some((wait, due)) => {
                        sleep_until(due).await;
                        wait
                    }
                    None => std::future::pending().await,
                }
            } => {
                let (Some(watch), Some(entry)) = (watch.upgrade(), entry.upgrade()) else {
                    return;
                };
                told = watch
                    .tell_waiting(&entry, wait, || approval.has_changed().unwrap_or(true))
                    .await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use yagura_protocol::{DetectedStatus, UnknownReason};

    use super::*;
    use crate::config::DaemonConfig;
    use crate::inbox::PushEnd;
    use crate::pty::PlayedHolder;
    use crate::window::{OpenWindowRequest, WindowProvenance};

    const UNKNOWN: DetectedStatus = DetectedStatus::Unknown(UnknownReason::NoRuleMatched);
    const DELAY: Duration = Duration::from_secs(30);
    const MOMENT: Duration = Duration::from_millis(1);

    /// A window and the one it opened, both followed, the clock paused.
    struct Family {
        registry: Arc<WindowRegistry>,
        parent: Arc<WindowEntry>,
        child: Arc<WindowEntry>,
        _watch: Arc<ChildWatch>,
        child_holder: Option<PlayedHolder>,
        _parent_holder: PlayedHolder,
    }

    impl Family {
        async fn open(delay: Duration) -> Self {
            let registry = Arc::new(WindowRegistry::new(DaemonConfig {
                approval_wait_notice_secs: delay.as_secs(),
                ..DaemonConfig::default()
            }));
            let watch = ChildWatch::install(
                &registry,
                Arc::new(ReportInboxes::new(Arc::clone(&registry))),
                Arc::new(PlanRuntime::disabled()),
            );
            let delivering = WindowProvenance {
                delivery: Some(crate::profile_delivery::ProfileDelivery {
                    output: crate::inbox::DoorOutputs::all(&crate::inbox::OutputForm::Plain),
                    max_bytes: crate::inbox::DEFAULT_MAX_BYTES,
                    wake: crate::profile_delivery::WakeMode::None,
                    wake_stream: yagura_protocol::DeliveryStream::Stderr,
                    wake_exit: crate::inbox::DEFAULT_WAKE_EXIT,
                    launch_prompt: None,
                    launch_context: None,
                }),
                ..WindowProvenance::default()
            };
            let (parent, parent_holder) = registry.open_played_with(played(), delivering).await;
            let (child, child_holder) = registry
                .open_played_with(
                    played(),
                    WindowProvenance {
                        opener: Some(parent.window_id),
                        ..WindowProvenance::default()
                    },
                )
                .await;
            tokio::time::pause();
            Self {
                registry,
                parent: parent.entry,
                child: child.entry,
                _watch: watch,
                child_holder: Some(child_holder),
                _parent_holder: parent_holder,
            }
        }

        /// Confirms `status` for the child, `after` the last one.
        async fn child_turns(&self, status: DetectedStatus, after: Duration) {
            // On a paused clock a sleep ends only once every task has settled.
            tokio::time::sleep(after).await;
            self.child.confirm(status);
        }

        /// How many notices wait for the parent once `after` passed.
        async fn waiting_after(&self, after: Duration) -> usize {
            tokio::time::sleep(after).await;
            self.parent.inbox().pending_count()
        }

        /// Ends the child, and returns once its exit was followed.
        async fn child_exits(&mut self) {
            drop(self.child_holder.take());
            let mut status = self.child.watch_status();
            status
                .wait_for(|at| at.status == DetectedStatus::Exited)
                .await
                .expect("the window ends");
            tokio::time::sleep(MOMENT).await;
        }

        /// Hands the parent's CLI what waits.
        fn take(&self) {
            let push = self.parent.inbox().begin_push().expect("a notice waits");
            self.parent.inbox().finish_push(push.id, PushEnd::Taken);
        }
    }

    fn played() -> OpenWindowRequest {
        OpenWindowRequest {
            command: vec!["played-child".to_owned()],
            cwd: None,
            name: None,
            vendor: None,
            detection: None,
            on_name_taken: Default::default(),
        }
    }

    #[tokio::test]
    async fn a_wait_for_approval_is_told_once_when_the_delay_has_passed() {
        let family = Family::open(DELAY).await;
        family
            .child_turns(DetectedStatus::WaitingApproval, MOMENT)
            .await;
        assert_eq!(family.waiting_after(DELAY - MOMENT).await, 0);
        assert_eq!(family.waiting_after(2 * MOMENT).await, 1);
        family.take();

        assert_eq!(family.waiting_after(10 * DELAY).await, 0);
        // The same wait after a status that could not be told.
        family.child_turns(UNKNOWN, MOMENT).await;
        family
            .child_turns(DetectedStatus::WaitingApproval, MOMENT)
            .await;
        assert_eq!(family.waiting_after(10 * DELAY).await, 0);

        family.child_turns(DetectedStatus::Running, MOMENT).await;
        family
            .child_turns(DetectedStatus::WaitingApproval, MOMENT)
            .await;
        assert_eq!(family.waiting_after(DELAY + MOMENT).await, 1, "a next wait");
    }

    #[tokio::test]
    async fn the_time_a_status_is_unknown_brings_no_notice_closer() {
        let family = Family::open(DELAY).await;
        assert_eq!(family.waiting_after(10 * DELAY).await, 0, "unknown so far");

        family
            .child_turns(DetectedStatus::WaitingApproval, MOMENT)
            .await;
        family.child_turns(UNKNOWN, 2 * DELAY / 3).await;
        assert_eq!(family.waiting_after(10 * DELAY).await, 0);
        family
            .child_turns(DetectedStatus::WaitingApproval, MOMENT)
            .await;
        assert_eq!(family.waiting_after(DELAY / 3 - MOMENT).await, 0);
        assert_eq!(family.waiting_after(2 * MOMENT).await, 1);
    }

    #[tokio::test]
    async fn a_wait_that_ends_is_not_told_or_its_notice_is_withdrawn() {
        let family = Family::open(DELAY).await;
        family
            .child_turns(DetectedStatus::WaitingApproval, MOMENT)
            .await;
        family
            .child_turns(DetectedStatus::Running, DELAY - MOMENT)
            .await;
        assert_eq!(family.waiting_after(10 * DELAY).await, 0);

        family
            .child_turns(DetectedStatus::WaitingApproval, MOMENT)
            .await;
        assert_eq!(family.waiting_after(DELAY + MOMENT).await, 1);
        family.child_turns(UNKNOWN, MOMENT).await;
        assert_eq!(family.waiting_after(DELAY).await, 1, "it may still wait");
        family.child_turns(DetectedStatus::Running, MOMENT).await;
        assert_eq!(family.waiting_after(MOMENT).await, 0);
    }

    #[tokio::test]
    async fn an_exit_takes_the_place_of_an_approval_notice_that_was_not_handed_over() {
        // Still waiting, and carried by a push that fails.
        for carried in [false, true] {
            let mut family = Family::open(Duration::ZERO).await;
            family
                .child_turns(DetectedStatus::WaitingApproval, MOMENT)
                .await;
            assert_eq!(family.waiting_after(MOMENT).await, 1);
            let push = carried.then(|| family.parent.inbox().begin_push().expect("it waits"));

            family.child_exits().await;
            if let Some(push) = push {
                family.parent.inbox().finish_push(push.id, PushEnd::Failed);
            }

            let left = family.parent.inbox().begin_push().expect("the exit waits");
            assert!(
                left.text.contains("exited") && !left.text.contains("approval"),
                "carried: {carried}: {}",
                left.text
            );
            tokio::time::resume();
        }
    }

    #[tokio::test]
    async fn a_window_that_ends_with_the_daemon_is_not_told() {
        let mut family = Family::open(Duration::ZERO).await;
        family.registry.terminate_all().await;
        family.child_exits().await;
        assert_eq!(family.parent.inbox().pending_count(), 0);
        assert!(family.child.task_report().owed());
        let probe = crate::inbox::Parcel::new("probe", "probe");
        assert!(
            family.parent.inbox().deposit(probe).is_empty(),
            "the parent's inbox would still take a notice"
        );
    }

    /// A next daemon finds the window exited too, and tells what it owes.
    #[tokio::test]
    async fn an_exit_that_was_told_or_has_nobody_to_tell_is_owed_no_more() {
        let mut told = Family::open(DELAY).await;
        assert!(told.child.task_report().owed());
        told.child_exits().await;
        assert_eq!(told.parent.inbox().pending_count(), 1);
        assert!(!told.child.task_report().owed(), "told");
        tokio::time::resume();

        let mut closed = Family::open(DELAY).await;
        closed.child.closers().add(closed.parent.window_id());
        closed.child_exits().await;
        assert_eq!(closed.parent.inbox().pending_count(), 0);
        assert!(!closed.child.task_report().owed(), "closed by its parent");
        tokio::time::resume();

        let alone = Family::open(DELAY).await;
        // Opening a window takes real time, which a paused clock runs ahead of.
        tokio::time::resume();
        let (orphan, holder) = alone.registry.open_played(played()).await;
        assert!(orphan.entry.task_report().owed());
        drop(holder);
        let mut owed = orphan.entry.task_report().watch_owed();
        owed.wait_for(|owed| !owed).await.expect("nobody to tell");
    }

    /// The clock is paused, so it moves on only once the watch has settled. One that never
    /// does would hold the test up for good: the limit is only there to get out of that.
    #[test]
    fn an_exit_after_a_line_that_started_nothing_is_not_told_and_the_watch_settles() {
        let (done, settled) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("a runtime");
            runtime.block_on(async {
                let mut family = Family::open(DELAY).await;
                let _ = family.child.task_report().reported();
                family
                    .child_turns(DetectedStatus::WaitingInput, MOMENT)
                    .await;
                let at = *family.child.watch_status().borrow();
                family.child.task_report().line_typed(&at);
                assert!(family.child.task_report().owed());

                family.child_exits().await;
                assert!(!family.child.task_report().owed());
                assert_eq!(family.waiting_after(DELAY).await, 0);
            });
            let _ = done.send(());
        });
        settled
            .recv_timeout(Duration::from_secs(30))
            .expect("the watch settles after the exit");
    }

    #[tokio::test]
    async fn an_exit_is_told_when_the_last_report_is_refused_after_it() {
        let mut family = Family::open(DELAY).await;
        let sent = family.child.task_report().reported();
        family.child_exits().await;
        assert_eq!(family.waiting_after(DELAY).await, 0);

        family.child.task_report().report_refused(sent);
        assert_eq!(family.waiting_after(MOMENT).await, 1);
        family.take();
        assert_eq!(family.waiting_after(DELAY).await, 0, "told once");
    }
}
