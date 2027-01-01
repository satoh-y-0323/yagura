//! One connection's checks of where a transcript is: one runs at a time, apart
//! from the connection's own loop, and each ends with a reason when it is no
//! longer wanted or takes too long. Ending one drops its future, which ends
//! the tool it waits for ([`crate::guest_tool::run`]).

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{Mutex, watch};

/// Why a check has no result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unfinished {
    /// A newer one took its place, or its connection ended.
    Dropped,
    /// It took longer than it may.
    TimedOut,
}

/// A connection's checks, kept in its `ConnectionState` so dropping it with
/// the connection ends every one.
pub(super) struct PlaceChecks {
    /// A check stays wanted exactly as long as its sender here does; no value
    /// is ever sent.
    opens: watch::Sender<()>,
    lookup: Option<watch::Sender<()>>,
    turn: Arc<Mutex<()>>,
}

impl PlaceChecks {
    pub(super) fn new() -> Self {
        Self {
            opens: watch::channel(()).0,
            lookup: None,
            turn: Arc::default(),
        }
    }

    /// A check that only tells the user. It takes the place of an earlier one
    /// of its kind.
    pub(super) fn for_telling(&mut self) -> PlaceCheck {
        let (sender, wanted) = watch::channel(());
        self.lookup = Some(sender);
        self.check(wanted)
    }

    /// A check before a window the user asked for opens. It takes the place of
    /// one that only tells; nothing but the connection's end takes its own, so
    /// that looking at another window never undoes what the user asked for.
    pub(super) fn for_opening(&mut self) -> PlaceCheck {
        self.lookup = None;
        self.check(self.opens.subscribe())
    }

    fn check(&self, wanted: watch::Receiver<()>) -> PlaceCheck {
        PlaceCheck {
            wanted,
            turn: Arc::clone(&self.turn),
        }
    }
}

/// One check that was asked for.
pub(super) struct PlaceCheck {
    wanted: watch::Receiver<()>,
    turn: Arc<Mutex<()>>,
}

impl PlaceCheck {
    /// The result of `check`, run once no other of the connection runs, when
    /// it is there within `limit`, the wait for its turn included.
    pub(super) async fn run<T>(
        self,
        limit: Duration,
        check: impl Future<Output = T>,
    ) -> Result<T, Unfinished> {
        let Self { mut wanted, turn } = self;
        let in_turn = async {
            let _turn = turn.lock().await;
            check.await
        };
        tokio::select! {
            biased;
            // Only the sender's drop ends this: no value is ever sent.
            _ = wanted.changed() => Err(Unfinished::Dropped),
            checked = tokio::time::timeout(limit, in_turn) => {
                checked.map_err(|_| Unfinished::TimedOut)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::{pending, ready};

    use super::*;

    const LONG: Duration = Duration::from_secs(3_600);

    #[tokio::test(start_paused = true)]
    async fn a_lookup_ends_for_a_newer_check_and_an_open_only_with_its_connection() {
        let mut checks = PlaceChecks::new();
        let first = checks.for_telling();
        let second = checks.for_telling();
        assert_eq!(
            first.run(LONG, pending::<()>()).await,
            Err(Unfinished::Dropped)
        );
        let open = checks.for_opening();
        assert_eq!(
            second.run(LONG, pending::<()>()).await,
            Err(Unfinished::Dropped)
        );
        let later = checks.for_telling();
        assert_eq!(open.run(LONG, ready(1)).await, Ok(1));
        assert_eq!(later.run(LONG, ready(2)).await, Ok(2));

        let open = checks.for_opening();
        drop(checks);
        assert_eq!(
            open.run(LONG, pending::<()>()).await,
            Err(Unfinished::Dropped)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_check_waits_for_the_one_before_it_and_no_longer_than_it_may() {
        let mut checks = PlaceChecks::new();
        let (first, second) = (checks.for_opening(), checks.for_opening());
        let short = Duration::from_secs(1);
        let ran = std::cell::Cell::new(false);
        tokio::select! {
            biased;
            end = first.run(LONG, pending::<()>()) => panic!("it is not over: {end:?}"),
            end = second.run(short, async { ran.set(true) }) => {
                assert_eq!(end, Err(Unfinished::TimedOut));
            }
        }
        assert!(!ran.get(), "it ran beside another");
    }
}
