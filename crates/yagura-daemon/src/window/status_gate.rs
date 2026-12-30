//! The one place a window's confirmed status is written.

use std::sync::{Arc, Mutex};

use tokio::sync::{broadcast, watch};
use yagura_protocol::{
    DetectedStatus, StatusDetail, StatusDetailKind, UnknownReason, WindowStatus,
};

use super::approval_wait::ApprovalWait;
use super::task_report::TaskReport;
use super::{STATUS_BROADCAST_CAPACITY, window_status_wire};
use crate::detector::engine::{ConfirmedStatus, Dialog, Gone};
use crate::pty::lock_recover;
use crate::waiter::StatusAt;

/// What one write to a [`StatusGate`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Publication {
    /// A status other than `Exited` was published.
    Changed,
    /// `Exited` was published, for the first and only time.
    BecameExited,
    /// Nothing was published: the window had already exited, or the
    /// fail-safe status was already the current one.
    Dropped,
}

/// What a window reports to the GUI about its status: the published pair with
/// when the status began and what the CLI said about it, read as one value.
#[derive(Debug, Clone)]
pub(crate) struct StatusReport {
    pub(crate) at: StatusAt,
    /// See [`yagura_protocol::WindowInfo::status_at_ms`].
    pub(crate) at_ms: Option<u64>,
    pub(crate) detail: StatusDetail,
}

/// What a CLI's hook said with the status it reported.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Said {
    /// What it asks or does; `None` when the hook named nothing.
    pub line: Option<String>,
    /// Whether the CLI puts a question to the user, and does not ask for a
    /// permission. Said with `WaitingApproval` it is about that wait, and with
    /// any other status about the wait for approval that comes next.
    pub question: bool,
}

impl From<Option<String>> for Said {
    /// Words of anything but a question.
    fn from(line: Option<String>) -> Self {
        Self {
            line,
            question: false,
        }
    }
}

/// How long after a hook announced a question its dialog is still taken for
/// it. A CLI can refuse the question after the hook ran and report nothing
/// until its turn ends, and a dialog no hook named can come in between.
const ANNOUNCED_QUESTION_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);

/// A question a hook told of before the window was in a wait for it.
#[derive(Debug)]
struct Announced {
    at: tokio::time::Instant,
    at_ms: Option<u64>,
    /// When the CLI first reported anything after it.
    contradicted_at: Option<tokio::time::Instant>,
}

impl Announced {
    /// Whether a wait first seen at `seen_at`, not before the question, is
    /// the one for it.
    fn is_waited_for_since(&self, seen_at: tokio::time::Instant) -> bool {
        seen_at.saturating_duration_since(self.at) <= ANNOUNCED_QUESTION_LIMIT
            && self
                .contradicted_at
                .is_none_or(|contradicted_at| seen_at <= contradicted_at)
    }
}

/// The last thing a CLI's hooks said with one status.
#[derive(Debug)]
struct Told {
    status: WindowStatus,
    /// `None` when the hook named nothing.
    line: Option<String>,
    /// See [`Said::question`].
    question: bool,
    at: tokio::time::Instant,
    at_ms: Option<u64>,
    /// When another status was first reported after this question and before
    /// the window was seen to wait with it.
    contradicted_at: Option<tokio::time::Instant>,
    /// How many questions this one took the place of that had not been seen to
    /// go: the next ones seen to go are those.
    replaces: usize,
    /// How many of them have to go until no permission is left among them.
    until_permission_goes: usize,
}

impl Told {
    /// Whether the window waits for the answer to this question, and not
    /// still for a permission asked for before it.
    fn wants_answer(&self) -> bool {
        self.question && self.until_permission_goes == 0
    }
}

/// What the critical section guards besides the order of the writes.
struct Section {
    /// At most one for each status.
    told: Vec<Told>,
    /// The last question told of ahead of its wait.
    announced: Option<Announced>,
    /// Whether the dialog of the latest wait for approval is read as one that
    /// asks for a permission.
    permission_shows: bool,
    /// When the time nothing has been told about began.
    untold_since_ms: Option<u64>,
    report: StatusReport,
}

impl Section {
    fn told_with(&self, status: WindowStatus) -> Option<&Told> {
        self.told.iter().find(|told| told.status == status)
    }

    /// Marks every question the window is not seen to wait with yet as followed
    /// by a report of another `status`, `None` for a hook that reports none,
    /// and an announced one by any report.
    fn contradict_coming(&mut self, status: Option<WindowStatus>, now: tokio::time::Instant) {
        if let Some(announced) = &mut self.announced {
            announced.contradicted_at.get_or_insert(now);
        }
        let current = self.report.at.status.status();
        for told in &mut self.told {
            if is_question(told.status) && Some(told.status) != status && told.status != current {
                told.contradicted_at.get_or_insert(now);
            }
        }
    }

    /// Tells the announced question for `status`, first seen at `seen_at`, when
    /// that is the wait for it and no hook named the wait itself. It is dropped
    /// once the window is seen in a status neither it nor its wait has.
    fn follow_announced(&mut self, status: WindowStatus, seen_at: tokio::time::Instant) {
        let names_wait = self.told_with(WindowStatus::WaitingApproval).is_some();
        let ends = |announced: &mut Announced| match status {
            // A dialog that stood before the question, or a status confirmed late.
            _ if seen_at < announced.at => false,
            WindowStatus::Running => false,
            WindowStatus::WaitingApproval => !names_wait,
            _ => true,
        };
        if let Some(announced) = self.announced.take_if(ends)
            && status == WindowStatus::WaitingApproval
            && announced.is_waited_for_since(seen_at)
        {
            self.told.push(Told {
                status,
                line: None,
                question: true,
                at: announced.at,
                at_ms: announced.at_ms,
                contradicted_at: None,
                replaces: 0,
                until_permission_goes: 0,
            });
        }
    }

    /// Takes back the permission asked for before `gone_at` once a dialog of
    /// another kind shows in its place, and counts it as gone for a question
    /// that waits behind it.
    fn permission_went(&mut self, gone_at: tokio::time::Instant) {
        let status = WindowStatus::WaitingApproval;
        let Some(told) = self.told.iter_mut().find(|told| told.status == status) else {
            return;
        };
        if told.question {
            told.replaces = told.replaces.saturating_sub(told.until_permission_goes);
            told.until_permission_goes = 0;
        } else if told.replaces == 0 && told.at <= gone_at {
            self.take_told(status);
            self.untold_since_ms = unix_now_ms();
        }
    }

    /// Drops what was told with `status`; returns whether there was any.
    fn take_told(&mut self, status: WindowStatus) -> bool {
        let count = self.told.len();
        self.told.retain(|told| told.status != status);
        self.told.len() != count
    }

    /// Brings the report's detail in line with what was told and the current
    /// status; returns whether it changed.
    ///
    /// Only words the CLI said with this very status are shown: under any
    /// other they would be a guess.
    fn refresh_detail(&mut self) -> bool {
        let status = self.report.at.status.status();
        let told = detail_kind(status).zip(self.told_with(status));
        let (kind, text) = match told {
            Some((kind, told)) if told.line.is_some() => (kind, told.line.clone()),
            _ => (StatusDetailKind::None, None),
        };
        let at_ms = told.map_or(self.untold_since_ms, |(_, told)| told.at_ms);
        let wants_answer =
            !self.permission_shows && told.is_some_and(|(_, told)| told.wants_answer());
        let detail = &mut self.report.detail;
        if detail.kind == kind
            && detail.text == text
            && detail.at_ms == at_ms
            && detail.wants_answer == wants_answer
        {
            return false;
        }
        *detail = StatusDetail {
            seq: detail.seq.saturating_add(1),
            kind,
            text,
            at_ms,
            wants_answer,
        };
        true
    }
}

fn is_question(status: WindowStatus) -> bool {
    detail_kind(status) == Some(StatusDetailKind::Asks)
}

/// What a line said with `status` tells; `None` for a status a hook has
/// nothing to say about.
pub(crate) fn detail_kind(status: WindowStatus) -> Option<StatusDetailKind> {
    match status {
        WindowStatus::Running => Some(StatusDetailKind::Does),
        WindowStatus::WaitingApproval | WindowStatus::WaitingInput => Some(StatusDetailKind::Asks),
        WindowStatus::Interrupted
        | WindowStatus::Idle
        | WindowStatus::Exited
        | WindowStatus::Unknown => None,
    }
}

/// The wall clock in milliseconds since the Unix epoch, `None` when it is
/// set before it.
fn unix_now_ms() -> Option<u64> {
    let since_epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    u64::try_from(since_epoch.as_millis()).ok()
}

/// A window's confirmed-status sinks (the current value and the fan-out to
/// attach holders) behind one critical section.
///
/// Every write takes the section, so the fan-out order always matches the
/// generation order, and `Exited` is terminal: once published, every later
/// write is dropped before it touches any sink or logs.
pub(crate) struct StatusGate {
    current: watch::Sender<StatusAt>,
    changes: broadcast::Sender<StatusAt>,
    /// Every change of the report: each one of `changes`, and each change of
    /// the detail alone.
    reports: broadcast::Sender<StatusReport>,
    /// Told of every confirmed status, which tells what an instruction led to.
    task_report: Arc<TaskReport>,
    /// Where the window stands on waiting for approval, after every status
    /// published.
    approval_wait: watch::Sender<ApprovalWait>,
    // A std mutex: no write awaits, and none of it takes another lock but
    // the task report's, which is a leaf.
    section: Mutex<Section>,
}

impl StatusGate {
    /// A gate whose current value is `initial` as of `at`, generation 0,
    /// telling `task_report` of every confirmed rest.
    pub(crate) fn new(
        initial: DetectedStatus,
        at: tokio::time::Instant,
        task_report: Arc<TaskReport>,
    ) -> Self {
        let initial = StatusAt {
            status: initial,
            changed_at: at,
            evidence_since: at,
            generation: 0,
        };
        let (current, _) = watch::channel(initial);
        let (changes, _) = broadcast::channel(STATUS_BROADCAST_CAPACITY);
        let (reports, _) = broadcast::channel(STATUS_BROADCAST_CAPACITY);
        let now_ms = unix_now_ms();
        Self {
            current,
            changes,
            reports,
            task_report,
            approval_wait: watch::channel(ApprovalWait::Not.then(&initial)).0,
            section: Mutex::new(Section {
                told: Vec::new(),
                announced: None,
                permission_shows: false,
                untold_since_ms: now_ms,
                report: StatusReport {
                    at: initial,
                    at_ms: now_ms,
                    detail: StatusDetail {
                        seq: 0,
                        kind: StatusDetailKind::None,
                        text: None,
                        at_ms: now_ms,
                        wants_answer: false,
                    },
                },
            }),
        }
    }

    /// Publishes one confirmed status, unless the window has already exited.
    ///
    /// The status and the instant it changed go out as one value on the
    /// current value and then the fan-out, so an observer that has seen the new status can
    /// never read the previous change's age. Logs one `window status
    /// confirmed` event per published transition.
    pub(crate) fn publish(&self, window_id: &str, confirmed: ConfirmedStatus) -> Publication {
        let mut section = lock_recover(&self.section);
        if self.current.borrow().status == DetectedStatus::Exited {
            return Publication::Dropped;
        }
        self.publish_in_section(&mut section, window_id, confirmed)
    }

    /// Fail-safe backstop for a window whose detection stopped reporting:
    /// publishes `Unknown(DetectorStopped)`, unless the window has already
    /// exited or already reports exactly that. A window at a *different*
    /// `Unknown` reason is still overwritten, so the reason this backstop
    /// fired is never masked by the one before it.
    pub(crate) fn publish_loss(&self, window_id: &str) -> Publication {
        let stopped = DetectedStatus::Unknown(UnknownReason::DetectorStopped);
        let mut section = lock_recover(&self.section);
        let current = self.current.borrow().status;
        if current == DetectedStatus::Exited || current == stopped {
            return Publication::Dropped;
        }
        tracing::warn!(
            window_id = %window_id,
            "the detection driver stopped reporting for a live window; failing its status back \
             to unknown"
        );
        self.publish_in_section(
            &mut section,
            window_id,
            ConfirmedStatus {
                status: stopped,
                evidence_since: tokio::time::Instant::now(),
            },
        )
    }

    /// Keeps what the CLI `said` with the `status` its hook reported, in place
    /// of what it said with that status before. The report goes out when what
    /// it shows changed.
    ///
    /// A report of another status does not take back the question the window
    /// waits with: a tool that runs beside it, or a subagent, reports on its
    /// own. The question ends when the window leaves the status, when another
    /// takes its place, or when it is seen to go ([`Self::question_gone`]).
    /// One that takes the place of a permission is told as a question only
    /// once that permission is seen to go: its dialog shows first.
    ///
    /// A question said with another status than its wait's is kept until that
    /// wait is seen; what is told of a wait that already stands is not changed
    /// by it.
    ///
    /// Called before the detector is given the same report, so the words are
    /// never newer than the evidence of the status they came with.
    pub(crate) fn tell(&self, status: WindowStatus, said: impl Into<Said>) {
        let Said { line, question } = said.into();
        let announces = question && status != WindowStatus::WaitingApproval;
        let question = question && !announces;
        let now = tokio::time::Instant::now();
        let now_ms = unix_now_ms();
        let mut section = lock_recover(&self.section);
        let current = section.report.at.status.status();
        section.contradict_coming(Some(status), now);
        if announces {
            section.announced = Some(Announced {
                at: now,
                at_ms: now_ms,
                contradicted_at: None,
            });
        }
        if status != WindowStatus::Running && section.take_told(WindowStatus::Running) {
            section.untold_since_ms = now_ms;
        }
        let before = section.told_with(status);
        let same = before.map_or((None, false), |told| (told.line.as_ref(), told.question))
            == (line.as_ref(), question);
        // The same words again are the same work, and a second question
        // without words cannot be told from the first; the words of a
        // question are said each time it is asked.
        let goes_on = status == current && same && !(is_question(status) && line.is_some());
        if !goes_on {
            // Before the wait is seen, a question that another report followed
            // was answered already, and a second one without words may be the
            // same.
            let (replaces, until_permission_goes) = before
                .filter(|before| status == current || before.contradicted_at.is_none())
                .map_or((0, 0), |before| {
                    let another = line.is_some() || !same;
                    let replaces = before.replaces.saturating_add(usize::from(another));
                    if before.question {
                        (replaces, before.until_permission_goes)
                    } else {
                        (replaces, replaces)
                    }
                });
            section.take_told(status);
            section.told.push(Told {
                status,
                line,
                question,
                at: now,
                at_ms: now_ms,
                contradicted_at: None,
                replaces,
                until_permission_goes,
            });
        }
        if section.refresh_detail() {
            let _ = self.reports.send(section.report.clone());
        }
    }

    /// Takes back the words said with `status`, and what the CLI did if it now
    /// says something else, for a report of `status` that is not recorded.
    ///
    /// The report goes out only when words that show are taken back, so at
    /// most once for each time some were told.
    pub(crate) fn withdraw(&self, status: WindowStatus) {
        let now = tokio::time::Instant::now();
        let now_ms = unix_now_ms();
        let mut section = lock_recover(&self.section);
        section.contradict_coming(Some(status), now);
        for told in &mut section.told {
            if told.status == status || told.status == WindowStatus::Running {
                let had_line = told.line.take().is_some();
                if std::mem::take(&mut told.question) || had_line {
                    told.at_ms = now_ms;
                }
            }
        }
        if section.refresh_detail() {
            let _ = self.reports.send(section.report.clone());
        }
    }

    /// Notes a hook that reports no status, a tool's end for one: a question
    /// the window is not seen to wait with yet was answered or never shown.
    /// What the window waits with stays.
    pub(crate) fn other_hook_ran(&self) {
        let now = tokio::time::Instant::now();
        lock_recover(&self.section).contradict_coming(None, now);
    }

    /// Notes which dialog the wait for approval shows. While it asks for a
    /// permission no answer is wanted, whatever a hook told; a question told
    /// of stays, for when its own dialog shows. A dialog of another kind is
    /// never taken for a question by itself.
    pub(crate) fn dialog_shows(&self, dialog: Dialog) {
        let mut section = lock_recover(&self.section);
        if section.permission_shows == dialog.permission {
            return;
        }
        section.permission_shows = dialog.permission;
        if section.report.at.status != DetectedStatus::WaitingApproval {
            return;
        }
        if !dialog.permission {
            section.permission_went(dialog.since);
        }
        if section.refresh_detail() {
            let _ = self.reports.send(section.report.clone());
        }
    }

    /// Takes back the question the window waited with until `gone.at`, when
    /// the screen was seen without it, although the window has not left the
    /// status: the next question may show before that is confirmed, with no
    /// hook to name it. A dialog without words gives way to the next one too,
    /// which began now; an input field without words stays the same one. A
    /// question told of stays when what went was a permission's dialog.
    pub(crate) fn question_gone(&self, gone: Gone) {
        let gone_at = gone.at;
        let mut section = lock_recover(&self.section);
        let status = section.report.at.status.status();
        if !is_question(status) || section.report.at.changed_at > gone_at {
            return;
        }
        let standing = section.told.iter_mut().find(|told| told.status == status);
        let mut has_words = false;
        if let Some(told) = standing {
            if told.replaces > 0 {
                told.replaces -= 1;
                told.until_permission_goes = told.until_permission_goes.saturating_sub(1);
                if section.refresh_detail() {
                    let _ = self.reports.send(section.report.clone());
                }
                return;
            }
            if told.at > gone_at || (told.question && gone.permission) {
                return;
            }
            has_words = told.line.is_some();
        }
        if !has_words && status != WindowStatus::WaitingApproval {
            return;
        }
        section.take_told(status);
        section.untold_since_ms = unix_now_ms();
        if section.refresh_detail() {
            let _ = self.reports.send(section.report.clone());
        }
    }

    fn publish_in_section(
        &self,
        section: &mut Section,
        window_id: &str,
        confirmed: ConfirmedStatus,
    ) -> Publication {
        let now = tokio::time::Instant::now();
        let status = confirmed.status;
        // Never later than `changed_at`.
        let evidence_since = confirmed.evidence_since.min(now);
        // `send_modify` (not `send`): no receiver is kept alive and `send`
        // no-ops when there are none, and the new generation is derived from
        // the value being replaced while that value's write lock is held.
        let mut generation = 0;
        self.current.send_modify(|slot| {
            generation = slot.generation.saturating_add(1);
            *slot = StatusAt {
                status,
                changed_at: now,
                evidence_since,
                generation,
            };
        });
        let at = StatusAt {
            status,
            changed_at: now,
            evidence_since,
            generation,
        };
        self.task_report.confirmed(&at);
        let _ = self.changes.send(at);
        self.approval_wait
            .send_modify(|stands| *stands = stands.then(&at));
        // Unknown for another reason is still the same status.
        if section.report.at.status.status() != status.status() {
            section.report.at_ms = unix_now_ms();
            section.untold_since_ms = section.report.at_ms;
        }
        section.report.at = at;
        // Leaving a status ends what was said with it. A status whose evidence
        // is older than the words was only confirmed late, so they stay.
        section.told.retain_mut(|told| {
            if told.status != status.status() {
                return evidence_since < told.at;
            }
            // A wait first seen after the CLI reported something else may be
            // for a question no hook named.
            told.contradicted_at
                .take()
                .is_none_or(|contradicted_at| evidence_since <= contradicted_at)
        });
        section.follow_announced(status.status(), evidence_since);
        section.refresh_detail();
        let _ = self.reports.send(section.report.clone());
        let wire_status = window_status_wire(status.status());
        match status.unknown_reason() {
            Some(reason) => tracing::info!(
                window_id = %window_id,
                status = %wire_status,
                unknown_reason = %reason.as_wire(),
                "window status confirmed"
            ),
            None => tracing::info!(
                window_id = %window_id,
                status = %wire_status,
                "window status confirmed"
            ),
        }
        if status == DetectedStatus::Exited {
            Publication::BecameExited
        } else {
            Publication::Changed
        }
    }

    /// The current pair, read as one value.
    pub(crate) fn snapshot(&self) -> StatusAt {
        *self.current.borrow()
    }

    /// What the window reports to the GUI now, read as one value.
    pub(crate) fn report(&self) -> StatusReport {
        lock_recover(&self.section).report.clone()
    }

    /// A receiver of every change of [`StatusGate::report`], in order.
    pub(crate) fn subscribe_reports(&self) -> broadcast::Receiver<StatusReport> {
        self.reports.subscribe()
    }

    /// A receiver that always observes the latest pair.
    pub(crate) fn watch(&self) -> watch::Receiver<StatusAt> {
        self.current.subscribe()
    }

    /// A receiver of where the window stands on waiting for approval.
    pub(crate) fn watch_approval(&self) -> watch::Receiver<ApprovalWait> {
        self.approval_wait.subscribe()
    }

    /// A receiver of every published pair, in generation order.
    pub(crate) fn subscribe(&self) -> broadcast::Receiver<StatusAt> {
        self.changes.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// A gate plus a subscriber on its fan-out, its pair set well in the past
    /// so that "the timestamp moved" is decidable whatever the clock's
    /// resolution.
    struct Probe {
        gate: StatusGate,
        fanout: broadcast::Receiver<StatusAt>,
        initial_changed_at: tokio::time::Instant,
    }

    impl Probe {
        fn new(status: DetectedStatus) -> Self {
            let initial_changed_at = tokio::time::Instant::now()
                .checked_sub(Duration::from_secs(60))
                .expect("the test clock must support a 60s offset into the past");
            let gate = StatusGate::new(status, initial_changed_at, Arc::default());
            let fanout = gate.subscribe();
            Self {
                gate,
                fanout,
                initial_changed_at,
            }
        }

        fn publish(&self, status: DetectedStatus) -> Publication {
            self.gate.publish(
                "w-test",
                ConfirmedStatus {
                    status,
                    evidence_since: tokio::time::Instant::now(),
                },
            )
        }

        fn fanned_out_status(&mut self) -> Option<DetectedStatus> {
            self.fanout.try_recv().ok().map(|at| at.status)
        }

        fn timestamp_moved(&self) -> bool {
            self.gate.snapshot().changed_at > self.initial_changed_at
        }
    }

    #[test]
    fn publish_loss_fails_a_live_window_back_to_unknown() {
        let mut probe = Probe::new(DetectedStatus::Running);

        assert_eq!(probe.gate.publish_loss("w-test"), Publication::Changed);

        let stopped = DetectedStatus::Unknown(UnknownReason::DetectorStopped);
        assert_eq!(probe.gate.snapshot().status, stopped);
        assert_eq!(probe.fanned_out_status(), Some(stopped));
        assert!(
            probe.timestamp_moved(),
            "the fail-safe transition is a status change and must move the change instant"
        );
    }

    #[test]
    fn publish_loss_never_overwrites_an_exited_window() {
        let mut probe = Probe::new(DetectedStatus::Exited);

        assert_eq!(probe.gate.publish_loss("w-test"), Publication::Dropped);

        assert_eq!(probe.gate.snapshot().status, DetectedStatus::Exited);
        assert_eq!(probe.fanned_out_status(), None, "nothing may be fanned out");
        assert!(!probe.timestamp_moved(), "the change instant must stay put");
    }

    #[test]
    fn publish_loss_is_idempotent_once_the_window_is_already_unknown() {
        let mut probe = Probe::new(DetectedStatus::Running);

        probe.gate.publish_loss("w-test");
        let stopped = DetectedStatus::Unknown(UnknownReason::DetectorStopped);
        assert_eq!(probe.fanned_out_status(), Some(stopped));

        assert_eq!(probe.gate.publish_loss("w-test"), Publication::Dropped);

        assert_eq!(probe.gate.snapshot().status, stopped);
        assert_eq!(
            probe.fanned_out_status(),
            None,
            "a second call at Unknown(DetectorStopped) must fan out nothing"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn publish_restarts_the_age_at_every_transition_on_the_paused_clock() {
        let opened_at = tokio::time::Instant::now();
        let gate = StatusGate::new(DetectedStatus::Running, opened_at, Arc::default());
        let mut fanout = gate.subscribe();
        let publish = |status: DetectedStatus| {
            gate.publish(
                "w-test",
                ConfirmedStatus {
                    status,
                    evidence_since: tokio::time::Instant::now(),
                },
            );
        };

        tokio::time::advance(Duration::from_secs(5)).await;
        assert_eq!(
            gate.snapshot().since_ms(tokio::time::Instant::now()),
            5_000,
            "the age of the opening status grows with the clock"
        );

        publish(DetectedStatus::Idle);
        assert_eq!(gate.snapshot().since_ms(tokio::time::Instant::now()), 0);
        tokio::time::advance(Duration::from_millis(250)).await;
        assert_eq!(gate.snapshot().since_ms(tokio::time::Instant::now()), 250);

        publish(DetectedStatus::Running);
        assert_eq!(
            gate.snapshot().since_ms(tokio::time::Instant::now()),
            0,
            "a new transition must restart the age"
        );
        let fanned_out = fanout.try_recv().and_then(|_| fanout.try_recv());
        assert_eq!(
            fanned_out.map(|at| at.since_ms(tokio::time::Instant::now())),
            Ok(0),
            "the fan-out value must carry the same restarted age"
        );
    }

    #[test]
    fn nothing_published_after_exited_reaches_any_sink() {
        let mut probe = Probe::new(DetectedStatus::Exited);
        let before = probe.gate.snapshot();

        assert_eq!(probe.publish(DetectedStatus::Running), Publication::Dropped);
        assert_eq!(
            probe.publish(DetectedStatus::WaitingInput),
            Publication::Dropped
        );
        assert_eq!(probe.gate.publish_loss("w-test"), Publication::Dropped);

        let after = probe.gate.snapshot();
        assert_eq!(after.status, DetectedStatus::Exited);
        assert_eq!(after.changed_at, before.changed_at);
        assert_eq!(after.generation, before.generation);
        assert_eq!(probe.fanned_out_status(), None, "nothing may be fanned out");
    }

    /// The kind and the text of the detail the gate reports now.
    fn detail(gate: &StatusGate) -> (StatusDetailKind, Option<String>) {
        let StatusDetail { kind, text, .. } = gate.report().detail;
        (kind, text)
    }

    /// A time no clock gives, so that a renewed one is told apart at once.
    const LONG_AGO_MS: Option<u64> = Some(1);

    /// Makes every time the gate holds [`LONG_AGO_MS`].
    fn age(gate: &StatusGate) {
        let mut section = lock_recover(&gate.section);
        section.report.at_ms = LONG_AGO_MS;
        section.report.detail.at_ms = LONG_AGO_MS;
        section.untold_since_ms = LONG_AGO_MS;
        for told in &mut section.told {
            told.at_ms = LONG_AGO_MS;
        }
    }

    /// Whether the time what is told began is still the aged one.
    fn detail_is_aged(gate: &StatusGate) -> bool {
        gate.report().detail.at_ms == LONG_AGO_MS
    }

    /// A dialog of a kind no rule names, gone at `at`.
    fn went(at: tokio::time::Instant) -> Gone {
        Gone {
            at,
            permission: false,
        }
    }

    fn asks(text: &str) -> (StatusDetailKind, Option<String>) {
        (StatusDetailKind::Asks, Some(text.into()))
    }

    const NOTHING: (StatusDetailKind, Option<String>) = (StatusDetailKind::None, None);

    /// A gate waiting for approval, whose CLI asked `question`.
    fn asked(question: &str) -> Probe {
        let probe = Probe::new(DetectedStatus::Running);
        let line = Some(question.into());
        probe.gate.tell(WindowStatus::WaitingApproval, line);
        probe.publish(DetectedStatus::WaitingApproval);
        assert_eq!(detail(&probe.gate), asks(question));
        probe
    }

    #[test]
    fn a_status_keeps_the_time_it_began_until_the_window_leaves_it() {
        let probe = Probe::new(DetectedStatus::Unknown(UnknownReason::NotYetJudged));
        age(&probe.gate);

        probe.publish(DetectedStatus::Unknown(UnknownReason::ScreenLost));
        probe.gate.tell(WindowStatus::Running, Some("x".into()));
        assert_eq!(probe.gate.report().at_ms, LONG_AGO_MS, "still unknown");
        assert!(detail_is_aged(&probe.gate));

        probe.publish(DetectedStatus::WaitingApproval);
        let report = probe.gate.report();
        assert!(report.at_ms > LONG_AGO_MS);
        assert_eq!(report.detail.at_ms, report.at_ms, "nothing told since then");

        age(&probe.gate);
        for tool in ["one", "two"] {
            let line = Some(tool.into());
            probe.gate.tell(WindowStatus::WaitingApproval, line);
        }
        assert_eq!(
            probe.gate.report().at_ms,
            LONG_AGO_MS,
            "the questions of one status do not begin it anew"
        );
    }

    #[test]
    fn the_time_of_a_question_is_its_own_while_the_status_stays() {
        let probe = asked("rm x");
        age(&probe.gate);
        let tell = |line: Option<&str>| {
            probe
                .gate
                .tell(WindowStatus::WaitingApproval, line.map(str::to_string));
        };
        tell(Some("rm y"));
        assert_eq!(detail(&probe.gate), asks("rm y"));
        assert!(!detail_is_aged(&probe.gate), "another question");

        age(&probe.gate);
        tell(Some("rm y"));
        assert!(!detail_is_aged(&probe.gate), "the same words asked again");

        age(&probe.gate);
        tell(None);
        assert_eq!(detail(&probe.gate), NOTHING);
        assert!(!detail_is_aged(&probe.gate), "a question without words");

        age(&probe.gate);
        tell(None);
        assert!(detail_is_aged(&probe.gate), "nothing says it is another");
        assert_eq!(probe.gate.report().at_ms, LONG_AGO_MS);
    }

    #[test]
    fn a_question_stays_while_other_tools_report_and_ends_with_its_wait() {
        for (line, next) in [
            (None, NOTHING),
            (
                Some("make"),
                (StatusDetailKind::Does, Some("make".to_string())),
            ),
        ] {
            let probe = asked("rm x");
            age(&probe.gate);
            probe
                .gate
                .tell(WindowStatus::Running, line.map(str::to_string));
            probe.gate.tell(WindowStatus::WaitingInput, None);
            probe
                .gate
                .tell(WindowStatus::Running, line.map(str::to_string));
            assert_eq!(detail(&probe.gate), asks("rm x"));
            assert!(detail_is_aged(&probe.gate));

            probe.publish(DetectedStatus::Running);
            assert_eq!(detail(&probe.gate), next, "what runs is told at once");
            probe.publish(DetectedStatus::WaitingApproval);
            assert_eq!(detail(&probe.gate), NOTHING, "the question was answered");
        }
    }

    /// The next dialog can show before leaving the status is confirmed.
    #[test]
    fn a_question_seen_to_go_is_not_told_for_the_next_dialog() {
        let now = tokio::time::Instant::now;
        let probe = asked("rm x");
        let before = now()
            .checked_sub(Duration::from_secs(1))
            .expect("the test clock supports a 1s offset");
        probe.gate.question_gone(went(before));
        assert_eq!(
            detail(&probe.gate),
            asks("rm x"),
            "an earlier question went"
        );

        age(&probe.gate);
        probe.gate.tell(WindowStatus::Running, None);
        probe.gate.question_gone(went(now()));
        assert_eq!(detail(&probe.gate), NOTHING);
        assert!(!detail_is_aged(&probe.gate), "what shows next began since");
        assert_eq!(probe.gate.report().at_ms, LONG_AGO_MS);

        // Without words a dialog still gives way to the next one, reported or
        // not; an input field does not.
        for (status, restarts) in [
            (DetectedStatus::WaitingInput, false),
            (DetectedStatus::WaitingApproval, true),
        ] {
            for reports in 0..3 {
                probe.publish(DetectedStatus::Running);
                for _ in 0..reports {
                    probe.gate.tell(status.status(), None);
                }
                probe.publish(status);
                age(&probe.gate);
                probe.gate.question_gone(went(now()));
                assert_eq!(
                    detail_is_aged(&probe.gate),
                    !restarts,
                    "{status:?} after {reports} reports"
                );
                assert_eq!(probe.gate.report().at_ms, LONG_AGO_MS);
            }
        }

        // The next question's hook can come before the first is seen to go.
        for question in ["rm y", "rm yy", "rm z"] {
            let line = Some(question.into());
            probe.gate.tell(WindowStatus::WaitingApproval, line);
        }
        for gone in ["the first", "the second"] {
            probe.gate.question_gone(went(now()));
            assert_eq!(detail(&probe.gate), asks("rm z"), "{gone} one went");
        }
        probe.gate.question_gone(went(now()));
        assert_eq!(detail(&probe.gate), NOTHING, "and then the last");

        // Nothing but a question goes this way.
        let probe = Probe::new(DetectedStatus::Running);
        let line = Some("make".into());
        probe.gate.tell(WindowStatus::Running, line);
        probe.gate.question_gone(went(now()));
        let does = (StatusDetailKind::Does, Some("make".to_string()));
        assert_eq!(detail(&probe.gate), does);
    }

    /// Both dialogs of two tools can be asked for before the first is confirmed.
    #[test]
    fn a_question_that_followed_another_before_the_wait_was_seen_outlasts_the_first() {
        let tell = |probe: &Probe, question: &str| {
            let line = Some(question.into());
            probe.gate.tell(WindowStatus::WaitingApproval, line);
        };
        let gone = |probe: &Probe| {
            let now = tokio::time::Instant::now();
            probe.gate.question_gone(went(now));
            detail(&probe.gate)
        };
        let evidence_since = tokio::time::Instant::now();
        let probe = Probe::new(DetectedStatus::Running);
        tell(&probe, "rm x");
        tell(&probe, "rm y");
        let confirmed = ConfirmedStatus {
            status: DetectedStatus::WaitingApproval,
            evidence_since,
        };
        probe.gate.publish("w-test", confirmed);
        assert_eq!(gone(&probe), asks("rm y"), "the first one went");
        assert_eq!(gone(&probe), NOTHING, "and then the last");

        // One that another report followed was answered before it was seen.
        let probe = Probe::new(DetectedStatus::Running);
        tell(&probe, "rm x");
        probe.gate.tell(WindowStatus::Running, None);
        tell(&probe, "rm y");
        probe.publish(DetectedStatus::WaitingApproval);
        assert_eq!(detail(&probe.gate), asks("rm y"));
        assert_eq!(gone(&probe), NOTHING);
    }

    /// A tool beside it can report between the question and the confirmation of its wait.
    #[tokio::test(start_paused = true)]
    async fn a_wait_seen_only_after_another_report_is_not_given_the_question_before_it() {
        for (seen_first, told) in [(true, asks("rm x")), (false, NOTHING)] {
            let probe = Probe::new(DetectedStatus::Running);
            let line = Some("rm x".into());
            probe.gate.tell(WindowStatus::WaitingApproval, line);
            let seen = tokio::time::Instant::now();
            tokio::time::advance(Duration::from_millis(1)).await;
            probe.gate.tell(WindowStatus::Running, None);
            tokio::time::advance(Duration::from_millis(1)).await;
            let evidence_since = if seen_first {
                seen
            } else {
                tokio::time::Instant::now()
            };
            probe.gate.publish(
                "w-test",
                ConfirmedStatus {
                    status: DetectedStatus::WaitingApproval,
                    evidence_since,
                },
            );
            assert_eq!(detail(&probe.gate), told, "seen first: {seen_first}");
        }
    }

    /// The refused reports are not limited, so what they send out has to be.
    #[test]
    fn words_are_withdrawn_once_however_many_reports_are_refused() {
        let probe = asked("rm x");
        let mut reports = probe.gate.subscribe_reports();
        for _ in 0..3 {
            probe.gate.withdraw(WindowStatus::Running);
            assert_eq!(detail(&probe.gate), asks("rm x"), "another tool's report");
        }
        age(&probe.gate);
        for _ in 0..3 {
            probe.gate.withdraw(WindowStatus::WaitingApproval);
        }
        assert_eq!(detail(&probe.gate), NOTHING);
        assert!(!detail_is_aged(&probe.gate));
        assert!(reports.try_recv().is_ok(), "the words were taken back");
        assert!(reports.try_recv().is_err(), "and there were no more");

        // Work the CLI no longer does is taken back too, and only once.
        let probe = Probe::new(DetectedStatus::Running);
        let mut reports = probe.gate.subscribe_reports();
        probe.gate.tell(WindowStatus::Running, Some("make".into()));
        for _ in 0..3 {
            probe.gate.withdraw(WindowStatus::WaitingInput);
            probe.gate.withdraw(WindowStatus::Running);
        }
        assert_eq!(detail(&probe.gate), NOTHING);
        let sent = std::iter::from_fn(|| reports.try_recv().ok()).count();
        assert_eq!(sent, 2, "told, and taken back");
    }

    /// What happens to a window in one case of a test.
    type Step<'a> = &'a dyn Fn(&Probe);

    fn wants_answer(gate: &StatusGate) -> bool {
        gate.report().detail.wants_answer
    }

    fn question(line: Option<&str>) -> Said {
        Said {
            line: line.map(str::to_string),
            question: true,
        }
    }

    #[test]
    fn a_question_is_told_as_one_only_for_its_own_wait() {
        use DetectedStatus::{Running, WaitingApproval};
        let gone = |probe: &Probe| probe.gate.question_gone(went(tokio::time::Instant::now()));
        for line in [None, Some("Which one?")] {
            let ends: [(&str, Step); 6] = [
                ("a permission takes its place", &|probe| {
                    let line = line.map(str::to_string);
                    probe.gate.tell(WindowStatus::WaitingApproval, line);
                }),
                ("a report that is not recorded", &|probe| {
                    probe.gate.withdraw(WindowStatus::WaitingApproval);
                }),
                ("its dialog went", &gone),
                ("the window works", &|probe| {
                    probe.publish(Running);
                }),
                ("the next wait is of another dialog", &|probe| {
                    probe.publish(Running);
                    probe.publish(WaitingApproval);
                }),
                ("the screen was lost in between", &|probe| {
                    probe.publish(DetectedStatus::Unknown(UnknownReason::ScreenLost));
                    probe.publish(WaitingApproval);
                }),
            ];
            for (how, end) in ends {
                let probe = Probe::new(Running);
                probe
                    .gate
                    .tell(WindowStatus::WaitingApproval, question(line));
                assert!(!wants_answer(&probe.gate), "it does not wait yet");
                probe.publish(WaitingApproval);
                assert!(wants_answer(&probe.gate), "{line:?}");
                probe.gate.tell(WindowStatus::Running, None);
                assert!(wants_answer(&probe.gate), "another tool's report");
                let mut reports = probe.gate.subscribe_reports();
                end(&probe);
                assert!(!wants_answer(&probe.gate), "{line:?}: {how}");
                assert!(reports.try_recv().is_ok(), "{line:?}: {how}, untold");
            }
        }
    }

    /// The dialogs of two agents of a window show one after the other, as they were asked for.
    #[test]
    fn a_question_after_a_permission_is_told_as_one_once_the_permission_went() {
        const PERMISSION: bool = false;
        const QUESTION: bool = true;
        // What was asked for, and whether an answer is wanted then and after each dialog that went.
        let cases: [(&[bool], &[bool]); 5] = [
            (&[PERMISSION, QUESTION], &[false, true, false]),
            (&[QUESTION, PERMISSION], &[false, false]),
            (&[PERMISSION, QUESTION, QUESTION], &[false, true, true]),
            (&[PERMISSION, PERMISSION, QUESTION], &[false, false, true]),
            (&[QUESTION, PERMISSION, QUESTION], &[false, false, true]),
        ];
        for (asked, wanted) in cases {
            for is_seen_first in [true, false] {
                let probe = Probe::new(DetectedStatus::Running);
                let wait = || probe.publish(DetectedStatus::WaitingApproval);
                if is_seen_first {
                    wait();
                }
                for (nth, question) in asked.iter().copied().enumerate() {
                    let line = Some(nth.to_string());
                    let said = Said { line, question };
                    probe.gate.tell(WindowStatus::WaitingApproval, said);
                }
                if !is_seen_first {
                    wait();
                }
                let last = (asked.len() - 1).to_string();
                assert_eq!(detail(&probe.gate), asks(&last), "{asked:?}");
                let mut reports = probe.gate.subscribe_reports();
                for (gone, wants) in wanted.iter().copied().enumerate() {
                    let which = format!("{asked:?}, seen first: {is_seen_first}, {gone} went");
                    assert_eq!(wants_answer(&probe.gate), wants, "{which}");
                    if gone > 0 && wants != wanted[gone - 1] {
                        assert!(reports.try_recv().is_ok(), "{which}: untold");
                    }
                    probe.gate.question_gone(went(tokio::time::Instant::now()));
                }
            }
        }
    }

    /// The hook that names the question can report `running`, before its dialog shows.
    #[tokio::test(start_paused = true)]
    async fn a_question_told_ahead_is_for_the_wait_that_follows_it_and_no_other() {
        use DetectedStatus::{Running, WaitingApproval, WaitingInput};
        let asks = || question(Some("ask"));
        let tell = |probe: &Probe, status, said: Said| probe.gate.tell(status, said);
        let cases: [(&str, Step, Duration, bool); 9] = [
            ("its dialog shows", &|_| {}, Duration::ZERO, true),
            (
                "the report itself is what the window runs by",
                &|probe| {
                    probe.publish(Running);
                },
                Duration::ZERO,
                true,
            ),
            (
                "it was refused and the CLI goes on",
                &|probe| tell(probe, WindowStatus::Running, Said::default()),
                Duration::ZERO,
                false,
            ),
            (
                "it was refused and the turn ended",
                &|probe| tell(probe, WindowStatus::WaitingInput, Said::default()),
                Duration::ZERO,
                false,
            ),
            (
                "a report after it was not recorded",
                &|probe| probe.gate.withdraw(WindowStatus::Running),
                Duration::ZERO,
                false,
            ),
            (
                "it was refused without a report, and a dialog no hook names shows",
                &|_| {},
                ANNOUNCED_QUESTION_LIMIT,
                false,
            ),
            (
                "the window left what it was told with",
                &|probe| {
                    probe.publish(WaitingInput);
                },
                Duration::ZERO,
                false,
            ),
            (
                "a permission is asked for",
                &|probe| tell(probe, WindowStatus::WaitingApproval, Said::default()),
                Duration::ZERO,
                false,
            ),
            (
                "another question takes its place",
                &|probe| tell(probe, WindowStatus::Running, question(None)),
                Duration::ZERO,
                true,
            ),
        ];
        for (how, then, shown_after, expected) in cases {
            let probe = Probe::new(Running);
            tell(&probe, WindowStatus::Running, asks());
            assert!(!wants_answer(&probe.gate), "{how}: it does not wait yet");
            tokio::time::advance(Duration::from_millis(1)).await;
            then(&probe);
            tokio::time::advance(Duration::from_millis(1) + shown_after).await;
            probe.publish(WaitingApproval);
            assert_eq!(wants_answer(&probe.gate), expected, "{how}");
            assert_eq!(
                detail(&probe.gate),
                NOTHING,
                "{how}: its words were of a tool"
            );

            probe.publish(Running);
            probe.publish(WaitingApproval);
            assert!(!wants_answer(&probe.gate), "{how}: the wait after that");
        }

        // A dialog that stood before it is not its own; the next one is.
        for is_confirmed in [true, false] {
            let probe = if is_confirmed {
                asked("rm x")
            } else {
                Probe::new(Running)
            };
            let evidence_since = tokio::time::Instant::now();
            tokio::time::advance(Duration::from_millis(1)).await;
            tell(&probe, WindowStatus::Running, asks());
            if !is_confirmed {
                probe.gate.publish(
                    "w-test",
                    ConfirmedStatus {
                        status: WaitingApproval,
                        evidence_since,
                    },
                );
            }
            assert!(!wants_answer(&probe.gate), "confirmed: {is_confirmed}");
            tokio::time::advance(Duration::from_millis(1)).await;
            probe.publish(Running);
            probe.publish(WaitingApproval);
            assert!(wants_answer(&probe.gate), "confirmed: {is_confirmed}");
        }
    }

    /// The hooks of a tool and of a question asked for together run before either dialog.
    #[test]
    fn a_question_wants_no_answer_while_a_permission_shows() {
        use DetectedStatus::{Running, WaitingApproval};
        let shows = |probe: &Probe, permission| {
            let since = tokio::time::Instant::now();
            probe.gate.dialog_shows(Dialog { permission, since });
        };
        let permission_gone = |probe: &Probe| {
            let at = tokio::time::Instant::now();
            let permission = true;
            probe.gate.question_gone(Gone { at, permission });
        };
        let tell = |probe: &Probe, said: Said| {
            probe.gate.tell(WindowStatus::WaitingApproval, said);
        };
        let ahead: [(&str, Step); 3] = [
            ("told ahead", &|probe| {
                probe.gate.tell(WindowStatus::Running, question(None));
            }),
            ("told as its wait's", &|probe| tell(probe, question(None))),
            ("told after the permission", &|probe| {
                tell(probe, Some("rm x".to_string()).into());
                tell(probe, question(None));
            }),
        ];
        for (how, told) in ahead {
            for is_seen_gone in [true, false] {
                let mut probe = Probe::new(Running);
                told(&probe);
                shows(&probe, true);
                probe.publish(WaitingApproval);
                assert!(!wants_answer(&probe.gate), "{how}");
                while probe.fanned_out_status().is_some() {}
                let mut reports = probe.gate.subscribe_reports();
                let mut sent = || std::iter::from_fn(|| reports.try_recv().ok()).count();

                if is_seen_gone {
                    permission_gone(&probe);
                }
                assert!(!wants_answer(&probe.gate), "{how}: it still shows");
                assert_eq!(sent(), 0, "{how}");
                shows(&probe, false);
                shows(&probe, false);
                assert!(wants_answer(&probe.gate), "{how}: gone: {is_seen_gone}");
                assert_eq!(sent(), 1, "{how}: gone: {is_seen_gone}");
                shows(&probe, true);
                assert!(!wants_answer(&probe.gate), "{how}: another permission");
                assert_eq!(sent(), 1, "{how}");
                assert_eq!(probe.fanned_out_status(), None, "no status is published");
            }
        }

        // The words of a permission go with its dialog, and a question told of only
        // after that is not behind it.
        let probe = asked("rm x");
        shows(&probe, true);
        assert_eq!(detail(&probe.gate), asks("rm x"));
        shows(&probe, false);
        assert_eq!(detail(&probe.gate), NOTHING);
        assert!(!wants_answer(&probe.gate), "a dialog no hook told of");
        tell(&probe, question(None));
        assert!(wants_answer(&probe.gate));
    }

    #[test]
    fn what_a_cli_said_is_reported_only_under_the_status_it_was_said_with() {
        let probe = Probe::new(DetectedStatus::Running);
        let mut reports = probe.gate.subscribe_reports();
        let none = (StatusDetailKind::None, None);
        assert_eq!(detail(&probe.gate), none);

        probe.gate.tell(WindowStatus::Running, Some("make".into()));
        assert_eq!(
            detail(&probe.gate),
            (StatusDetailKind::Does, Some("make".into()))
        );
        let pushed = reports.try_recv().expect("a detail alone is reported");
        assert_eq!((pushed.at.generation, pushed.detail.seq), (0, 1));
        probe.gate.tell(WindowStatus::Running, Some("make".into()));
        assert!(reports.try_recv().is_err(), "nothing changed");

        // The question waits for its status to be confirmed.
        let ask = |text: &str| {
            probe
                .gate
                .tell(WindowStatus::WaitingApproval, Some(text.into()));
        };
        ask("rm x");
        assert_eq!(detail(&probe.gate), none);
        probe.publish(DetectedStatus::WaitingApproval);
        assert_eq!(
            detail(&probe.gate),
            (StatusDetailKind::Asks, Some("rm x".into()))
        );

        // Once left, a status seen again on the screen brings no old question back.
        probe.publish(DetectedStatus::WaitingInput);
        assert_eq!(detail(&probe.gate), none);
        probe.publish(DetectedStatus::WaitingApproval);
        assert_eq!(detail(&probe.gate), none);

        // A hook that says nothing withdraws what the one before it said.
        ask("rm y");
        probe.gate.tell(WindowStatus::WaitingApproval, None);
        assert_eq!(detail(&probe.gate), none);

        // Nor does it come back over a window that was unknown in between.
        ask("rm y");
        probe.publish(DetectedStatus::Unknown(UnknownReason::ScreenLost));
        probe.publish(DetectedStatus::WaitingApproval);
        assert_eq!(detail(&probe.gate), none);

        ask("rm z");
        probe.publish(DetectedStatus::Exited);
        assert_eq!(detail(&probe.gate), none);
    }

    #[test]
    fn a_status_confirmed_late_does_not_take_the_newer_question() {
        let probe = Probe::new(DetectedStatus::WaitingInput);
        let before = tokio::time::Instant::now();
        probe
            .gate
            .tell(WindowStatus::WaitingApproval, Some("rm x".into()));
        probe.gate.publish(
            "w-test",
            ConfirmedStatus {
                status: DetectedStatus::Running,
                evidence_since: before
                    .checked_sub(Duration::from_millis(1))
                    .expect("the test clock supports a 1ms offset"),
            },
        );
        assert_eq!(detail(&probe.gate), (StatusDetailKind::None, None));
        probe.publish(DetectedStatus::WaitingApproval);
        assert_eq!(
            detail(&probe.gate),
            (StatusDetailKind::Asks, Some("rm x".into()))
        );
    }

    #[test]
    fn exited_is_published_once_and_a_second_one_fans_out_nothing() {
        let mut probe = Probe::new(DetectedStatus::Running);

        assert_eq!(
            probe.publish(DetectedStatus::Exited),
            Publication::BecameExited
        );
        assert_eq!(probe.fanned_out_status(), Some(DetectedStatus::Exited));
        let generation = probe.gate.snapshot().generation;

        assert_eq!(probe.publish(DetectedStatus::Exited), Publication::Dropped);

        assert_eq!(
            probe.fanned_out_status(),
            None,
            "a second Exited must fan out nothing"
        );
        assert_eq!(probe.gate.snapshot().generation, generation);
    }
}
