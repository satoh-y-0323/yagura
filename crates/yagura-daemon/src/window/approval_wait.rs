//! How long a window has waited for its user's approval, as its confirmed
//! statuses tell it.

use std::time::Duration;

use tokio::time::Instant;
use yagura_protocol::WindowStatus;

use crate::waiter::StatusAt;

/// Where a window stands on waiting for approval, following every status it
/// confirms, so a reader that sees only the latest value still tells one wait
/// from the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ApprovalWait {
    /// It does not wait for approval.
    Not,
    /// It waits for approval, or its status became unknown while it did: a
    /// wait goes on through `Unknown`, which does not say that it ended.
    Waiting {
        /// The generation of the status the wait began with, which names it.
        wait: u64,
        /// How long it was seen to wait before `since`. The time its status
        /// was unknown is not counted.
        waited: Duration,
        /// Since when it is seen to wait; `None` while its status is unknown.
        since: Option<Instant>,
    },
    /// It has exited. Nothing follows.
    Exited,
}

impl ApprovalWait {
    /// Where the window stands once it confirms `at`.
    #[must_use]
    pub(crate) fn then(self, at: &StatusAt) -> Self {
        match (at.status.status(), self) {
            (WindowStatus::Exited, _) | (_, Self::Exited) => Self::Exited,
            (
                WindowStatus::WaitingApproval,
                Self::Waiting {
                    wait,
                    waited,
                    since,
                },
            ) => Self::Waiting {
                wait,
                waited,
                since: since.or(Some(at.changed_at)),
            },
            (WindowStatus::WaitingApproval, Self::Not) => Self::Waiting {
                wait: at.generation,
                waited: Duration::ZERO,
                since: Some(at.changed_at),
            },
            (
                WindowStatus::Unknown,
                Self::Waiting {
                    wait,
                    waited,
                    since,
                },
            ) => Self::Waiting {
                wait,
                waited: since.map_or(waited, |since| {
                    waited.saturating_add(at.changed_at.saturating_duration_since(since))
                }),
                since: None,
            },
            _ => Self::Not,
        }
    }

    /// The name of the wait that goes on, if any.
    #[must_use]
    pub(crate) fn wait(self) -> Option<u64> {
        match self {
            Self::Waiting { wait, .. } => Some(wait),
            Self::Not | Self::Exited => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use yagura_protocol::{DetectedStatus, UnknownReason};

    use super::*;

    const UNKNOWN: DetectedStatus = DetectedStatus::Unknown(UnknownReason::NoRuleMatched);

    /// Where a window stands after confirming each of `statuses`, given with
    /// the second it is confirmed at.
    fn after(start: Instant, statuses: &[(u64, DetectedStatus)]) -> ApprovalWait {
        statuses.iter().zip(1..).fold(
            ApprovalWait::Not,
            |stands, ((second, status), generation)| {
                let changed_at = start + Duration::from_secs(*second);
                stands.then(&StatusAt {
                    status: *status,
                    changed_at,
                    evidence_since: changed_at,
                    generation,
                })
            },
        )
    }

    #[test]
    fn a_wait_goes_on_through_unknown_without_counting_the_time_it_was_unknown() {
        let start = Instant::now();
        let waiting = |waited, since: Option<u64>| ApprovalWait::Waiting {
            wait: 2,
            waited: Duration::from_secs(waited),
            since: since.map(|second| start + Duration::from_secs(second)),
        };
        let mut statuses = vec![
            (0, DetectedStatus::Running),
            (10, DetectedStatus::WaitingApproval),
        ];
        assert_eq!(after(start, &statuses), waiting(0, Some(10)));
        statuses.push((25, UNKNOWN));
        assert_eq!(after(start, &statuses), waiting(15, None));
        // Unknown for another reason.
        statuses.push((40, DetectedStatus::Unknown(UnknownReason::DetectorStopped)));
        assert_eq!(after(start, &statuses), waiting(15, None));
        statuses.push((60, DetectedStatus::WaitingApproval));
        assert_eq!(after(start, &statuses), waiting(15, Some(60)));
    }

    #[test]
    fn any_other_status_ends_a_wait_and_the_next_one_has_a_name_of_its_own() {
        let start = Instant::now();
        for other in [
            DetectedStatus::Running,
            DetectedStatus::WaitingInput,
            DetectedStatus::Interrupted,
            DetectedStatus::Idle,
        ] {
            let mut statuses = vec![
                (0, DetectedStatus::WaitingApproval),
                (1, UNKNOWN),
                (2, other),
            ];
            assert_eq!(after(start, &statuses), ApprovalWait::Not, "{other:?}");
            statuses.push((3, UNKNOWN));
            assert_eq!(after(start, &statuses), ApprovalWait::Not, "{other:?}");
            statuses.push((4, DetectedStatus::WaitingApproval));
            assert_eq!(after(start, &statuses).wait(), Some(5), "{other:?}");
        }
        let exited = [
            (0, DetectedStatus::WaitingApproval),
            (1, DetectedStatus::Exited),
        ];
        assert_eq!(after(start, &exited), ApprovalWait::Exited);
    }
}
