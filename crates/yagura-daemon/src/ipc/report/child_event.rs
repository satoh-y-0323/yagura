//! What happened to a window that reports to another one, on its way there:
//! it waits for approval, or it exited with no report of its latest work.
//!
//! An event reaches its reader once, by one of two ways: the answer of a
//! `wait_for_report`, or a fixed line put in the reader's inbox for its CLI.
//! Until either has it, the event is held here beside the reports, and a wait
//! that takes it withdraws the line first; a line a door or a push already
//! carries is left to them. An answer that reaches nobody puts its events
//! back, as it does its reports.
//!
//! A window that declares no delivery is handed no line, so an event is told
//! to it only while it waits.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tokio::sync::oneshot;
use yagura_protocol::{WindowEvent, WindowEventKind};

use crate::inbox::{Deposited, Parcel, ParcelEnd, SaveOutcome, Saving, Withdrawal};
use crate::ipc::notice_queue;
use crate::pty::lock_recover;
use crate::window::task_report::TaskReport;
use crate::window::{Closers, WindowEntry, WindowLiveness, child_notice_key};

use super::{Inbox, ReportInboxes};

/// One thing that happened to a window.
#[derive(Debug)]
pub(in crate::ipc) struct ChildEvent {
    window_id: String,
    kind: WindowEventKind,
    /// Lowered once it is over ([`ReportInboxes::retract`]): it is told to
    /// nobody after that.
    stands: AtomicBool,
    closers: Arc<Closers>,
    /// Where the window's exit is recorded as told.
    task_report: Arc<TaskReport>,
}

impl ChildEvent {
    pub(in crate::ipc) fn new(entry: &WindowEntry, kind: WindowEventKind) -> Arc<Self> {
        Arc::new(Self {
            window_id: entry.window_id().to_string(),
            kind,
            stands: AtomicBool::new(true),
            closers: Arc::clone(entry.closers()),
            task_report: Arc::clone(entry.task_report()),
        })
    }

    /// Whether `parent` is still to be told: the event is not over, and
    /// `parent` did not close the window itself.
    fn concerns(&self, parent: &str) -> bool {
        self.stands.load(Ordering::SeqCst) && !self.closers.contains(parent)
    }

    pub(super) fn wire(&self) -> WindowEvent {
        WindowEvent {
            window_id: self.window_id.clone(),
            event: self.kind,
        }
    }

    /// The line that tells the event. Only the window's id varies, so nothing
    /// the window wrote or was named reaches the reader's CLI.
    fn notice(&self) -> Parcel {
        let window_id = &self.window_id;
        let text = match self.kind {
            WindowEventKind::WaitingApproval => format!(
                "[yagura window] Window {window_id} is waiting for approval; it does not go on \
                 until the user answers it."
            ),
            WindowEventKind::Exited => format!(
                "[yagura window] Window {window_id} exited without a report of its latest work."
            ),
        };
        let parcel = Parcel::notice(child_notice_key(window_id), text).news();
        match self.kind {
            // A later daemon sees for itself whether the window still waits.
            WindowEventKind::WaitingApproval => parcel.unsaved(),
            WindowEventKind::Exited => parcel,
        }
    }
}

/// The line put in a reader's inbox for an event.
struct Line {
    deposited: Deposited,
    saving: Saving,
    event: Arc<ChildEvent>,
    /// Its number, as in [`HeldEvent`].
    notice: u64,
}

/// An event held for its reader's next wait.
pub(super) struct HeldEvent {
    event: Arc<ChildEvent>,
    /// The line put in the reader's inbox for it, by its number; `None` when
    /// there is none.
    notice: Option<u64>,
}

impl Inbox {
    /// Whether `event` is held with its line `notice`.
    fn holds_line(&self, event: &ChildEvent, notice: u64) -> bool {
        self.events
            .get(&event.window_id)
            .is_some_and(|held| held.notice == Some(notice))
    }
}

impl ReportInboxes {
    /// Tells the window `parent` of `event`: hands it to its oldest waiting
    /// `wait_for_report`, or puts the line that tells it in its inbox. Does
    /// nothing for a window that ended or declares no delivery.
    pub(in crate::ipc) fn raise(self: &Arc<Self>, parent: &str, event: Arc<ChildEvent>) {
        self.tell(parent, vec![event], false);
    }

    /// Puts `events`, taken by an answer that reached nobody, back.
    pub(super) fn put_back_events(self: &Arc<Self>, parent: &str, events: Vec<Arc<ChildEvent>>) {
        self.tell(parent, events, true);
    }

    /// [`Self::raise`] for each of `events` that is still to be told; `keep`
    /// holds them for the next wait of a window that is handed no line, as
    /// one of its waits took them.
    fn tell(self: &Arc<Self>, parent: &str, mut events: Vec<Arc<ChildEvent>>, keep: bool) {
        // Looked up before the inboxes' lock, which the registry's is never
        // taken under.
        let WindowLiveness::Alive(entry) = self.registry.liveness(parent) else {
            for event in &events {
                self.settle(event);
            }
            return;
        };
        let lines = {
            let mut inboxes = lock_recover(&self.inboxes);
            events.retain(|event| {
                let concerns = event.concerns(parent);
                if !concerns {
                    self.settle(event);
                }
                concerns
            });
            if events.is_empty() {
                return;
            }
            let inbox = inboxes.entry(parent.to_string()).or_default();
            let Some((_, events)) = self.offer(inbox, parent, Vec::new(), events) else {
                return;
            };
            let lines = self.hold_events(inbox, &entry, events, keep);
            if inbox.is_idle() {
                inboxes.remove(parent);
            }
            lines
        };
        for line in lines {
            let Line {
                deposited,
                saving,
                event,
                notice,
            } = line;
            if let Ok(end) = notice_queue::after_deposit(&self.registry, &entry, deposited) {
                self.follow_line(parent, event, notice, saving, end);
            } else {
                self.forget_event(parent, &event, notice);
                self.settle(&event);
            }
        }
        // Woken even for a window that is handed no line: its agent discards
        // what is held once the window ends.
        self.registry.wake_notices(&entry);
    }

    /// Records that `event` needs no telling by a later daemon: its reader has
    /// it, or it has none. An exit that comes with the daemon's own stop is
    /// recorded as nothing.
    pub(super) fn settle(&self, event: &ChildEvent) {
        if event.kind == WindowEventKind::Exited && !self.registry.is_shutting_down() {
            event.task_report.exit_told();
        }
    }

    /// Holds `events` in `inbox` for a later wait of `entry`, each with the
    /// line put in `entry`'s inbox for it. Called under the inboxes' lock, so
    /// a wait never finds one without the other.
    fn hold_events(
        &self,
        inbox: &mut Inbox,
        entry: &WindowEntry,
        events: Vec<Arc<ChildEvent>>,
        keep: bool,
    ) -> Vec<Line> {
        let mut lines = Vec::new();
        for event in events {
            let notice = entry.delivers().then(|| {
                let notice = self.next_notice.fetch_add(1, Ordering::Relaxed);
                let (deposited, saving) = entry.inbox().deposit_saved(event.notice());
                lines.push(Line {
                    deposited,
                    saving,
                    event: Arc::clone(&event),
                    notice,
                });
                notice
            });
            if notice.is_some() || keep {
                inbox
                    .events
                    .insert(event.window_id.clone(), HeldEvent { event, notice });
            } else {
                self.settle(&event);
            }
        }
        lines
    }

    /// Records `event` as told once its line, `notice`, is kept, which a next
    /// daemon hands over, or at the latest when the CLI took it; and stops
    /// holding it once the line left the inbox: the CLI took it, or it was
    /// withdrawn.
    fn follow_line(
        self: &Arc<Self>,
        parent: &str,
        event: Arc<ChildEvent>,
        notice: u64,
        saving: Saving,
        end: oneshot::Receiver<ParcelEnd>,
    ) {
        let inboxes = Arc::clone(self);
        let parent = parent.to_string();
        tokio::spawn(async move {
            if saving.outcome().await == SaveOutcome::Saved {
                // One a wait has taken meanwhile is told by that wait's
                // answer. None takes it while the lock is held.
                let held = lock_recover(&inboxes.inboxes);
                if held
                    .get(&parent)
                    .is_some_and(|inbox| inbox.holds_line(&event, notice))
                {
                    inboxes.settle(&event);
                }
            }
            // Whatever the end is, the line waits no more.
            if matches!(
                end.await,
                Ok(ParcelEnd::Taken | ParcelEnd::TakenRecorded | ParcelEnd::Closed)
            ) {
                inboxes.settle(&event);
            }
            inboxes.forget_event(&parent, &event, notice);
        });
    }

    fn forget_event(&self, parent: &str, event: &ChildEvent, notice: u64) {
        let mut inboxes = lock_recover(&self.inboxes);
        if let Some(inbox) = inboxes.get_mut(parent)
            && inbox.holds_line(event, notice)
        {
            inbox.events.remove(&event.window_id);
            if inbox.is_idle() {
                inboxes.remove(parent);
            }
        }
    }

    /// Takes back `event`, told to `parent`, once it is over: nobody is told
    /// of it any more, but for a door or a push already on its way.
    pub(in crate::ipc) fn retract(&self, parent: &str, event: &Arc<ChildEvent>) {
        event.stands.store(false, Ordering::SeqCst);
        let entry = self.registry.get(parent);
        let mut inboxes = lock_recover(&self.inboxes);
        if let Some(inbox) = inboxes.get_mut(parent)
            && inbox
                .events
                .get(&event.window_id)
                .is_some_and(|held| Arc::ptr_eq(&held.event, event))
        {
            inbox.events.remove(&event.window_id);
            if inbox.is_idle() {
                inboxes.remove(parent);
            }
        }
        if let Some(entry) = entry {
            entry.inbox().retract(&child_notice_key(&event.window_id));
        }
    }

    /// The events held in `inbox` for a wait of `parent` that comes now, each
    /// taken with its line. Called under the inboxes' lock.
    pub(super) fn take_events(
        inbox: &mut Inbox,
        parent: &str,
        entry: &WindowEntry,
    ) -> Vec<Arc<ChildEvent>> {
        let mut taken = Vec::new();
        inbox.events.retain(|window_id, held| {
            if held.notice.is_some() {
                match entry.inbox().withdraw(&child_notice_key(window_id)) {
                    Withdrawal::Removed => {}
                    // The CLI is being handed the line; it waits again, and
                    // so stays held, if that fails.
                    Withdrawal::UnderWay { .. } => return true,
                    Withdrawal::Gone => return false,
                }
            }
            if held.event.concerns(parent) {
                // Its line is gone, and the answer may not arrive.
                if held.event.kind == WindowEventKind::Exited {
                    held.event.task_report.exit_untold();
                }
                taken.push(Arc::clone(&held.event));
            }
            false
        });
        taken
    }
}
