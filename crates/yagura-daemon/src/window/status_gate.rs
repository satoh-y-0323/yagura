//! The one place a window's confirmed status is written.

use std::sync::{Arc, Mutex};

use tokio::sync::{broadcast, watch};
use yagura_protocol::{
    DetectedStatus, StatusDetail, StatusDetailKind, UnknownReason, WindowStatus,
};

use super::task_report::TaskReport;
use super::{STATUS_BROADCAST_CAPACITY, window_status_wire};
use crate::detector::engine::ConfirmedStatus;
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

/// One line a CLI's hook said with the status it reported.
#[derive(Debug)]
struct Told {
    status: WindowStatus,
    line: String,
    at: tokio::time::Instant,
}

/// What the critical section guards besides the order of the writes.
struct Section {
    /// The last thing the CLI said, until its status is left.
    told: Option<Told>,
    report: StatusReport,
}

impl Section {
    /// Brings the report's detail in line with what was told and the current
    /// status; returns whether it changed.
    ///
    /// Only words the CLI said with this very status are shown: under any
    /// other they would be a guess.
    fn refresh_detail(&mut self) -> bool {
        let status = self.report.at.status.status();
        let shown = self
            .told
            .as_ref()
            .filter(|told| told.status == status)
            .and_then(|told| Some((detail_kind(told.status)?, told.line.as_str())));
        let kind = shown.map_or(StatusDetailKind::None, |(kind, _)| kind);
        let text = shown.map(|(_, line)| line);
        let detail = &mut self.report.detail;
        if detail.kind == kind && detail.text.as_deref() == text {
            return false;
        }
        detail.kind = kind;
        detail.text = text.map(str::to_string);
        detail.seq = detail.seq.saturating_add(1);
        true
    }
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
    /// Told of every confirmed rest, which ends an instruction typed ahead.
    task_report: Arc<TaskReport>,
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
        Self {
            current,
            changes,
            reports,
            task_report,
            section: Mutex::new(Section {
                told: None,
                report: StatusReport {
                    at: initial,
                    at_ms: unix_now_ms(),
                    detail: StatusDetail {
                        seq: 0,
                        kind: StatusDetailKind::None,
                        text: None,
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

    /// Keeps `line`, what the CLI said with the `status` its hook reported, in
    /// place of what it said before; `None` when it said nothing. The report
    /// goes out when what it shows changed.
    ///
    /// Called before the detector is given the same report, so the words are
    /// never newer than the evidence of the status they came with.
    pub(crate) fn tell(&self, status: WindowStatus, line: Option<String>) {
        let mut section = lock_recover(&self.section);
        section.told = line.map(|line| Told {
            status,
            line,
            at: tokio::time::Instant::now(),
        });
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
        if matches!(status, DetectedStatus::WaitingInput | DetectedStatus::Idle) {
            self.task_report.rested(generation);
        }
        let at = StatusAt {
            status,
            changed_at: now,
            evidence_since,
            generation,
        };
        let _ = self.changes.send(at);
        // Unknown for another reason is still the same status.
        if section.report.at.status.status() != status.status() {
            section.report.at_ms = unix_now_ms();
        }
        section.report.at = at;
        // Leaving a status ends what was said with it. A status whose evidence
        // is older than the words was only confirmed late, so they stay.
        section
            .told
            .take_if(|told| told.status != status.status() && evidence_since >= told.at);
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

    #[test]
    fn a_status_keeps_the_time_it_began_until_the_window_leaves_it() {
        let reason = DetectedStatus::Unknown;
        let probe = Probe::new(reason(UnknownReason::NotYetJudged));
        // A time no clock gives, so that a renewed one is told apart at once.
        lock_recover(&probe.gate.section).report.at_ms = Some(1);

        probe.publish(reason(UnknownReason::ScreenLost));
        probe.gate.tell(WindowStatus::Running, Some("x".into()));
        assert_eq!(probe.gate.report().at_ms, Some(1), "still unknown");

        probe.publish(DetectedStatus::Running);
        let began = probe.gate.report().at_ms;
        assert!(began > Some(1));
        assert_eq!(probe.gate.report().at_ms, began);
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
