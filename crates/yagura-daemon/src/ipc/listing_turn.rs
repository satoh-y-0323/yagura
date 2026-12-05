//! One connection's listings in flight: a newer listing of the same target
//! cancels the older one, and the connection's end cancels them all. A
//! cancelled listing starts no read it has not started yet and pushes
//! nothing, while a read already running is left to finish on its own.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;

use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};

/// What one listing of a connection covers: a newer listing cancels only an
/// older one of the same target.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum ListingTarget {
    /// The `list_mcp_registrations` listing, which covers every row.
    McpRegistrations,
    /// A `list_model_choices` listing of one profile.
    ModelChoices(String),
}

/// A connection's table of listings in flight, kept in its
/// `ConnectionState` so dropping it with the connection cancels every one.
pub(super) struct ListingTurns<K> {
    /// A turn stays live exactly as long as its sender here does; no value
    /// is ever sent.
    live: HashMap<K, watch::Sender<()>>,
}

impl<K: Eq + Hash> ListingTurns<K> {
    pub(super) fn new() -> Self {
        Self {
            live: HashMap::new(),
        }
    }

    /// Starts a listing of `key`, cancelling the one this connection had in
    /// flight for the same key, and forgets every listing that has finished
    /// (no turn of it is left). The returned turn is the only way a listing
    /// learns it was cancelled.
    pub(super) fn begin(&mut self, key: K) -> ListingTurn {
        self.live.retain(|_, sender| !sender.is_closed());
        let (sender, receiver) = watch::channel(());
        self.live.insert(key, sender);
        ListingTurn { receiver }
    }
}

/// One listing's view of whether it is still wanted. Cloned into each of
/// the listing's reads.
#[derive(Clone)]
pub(super) struct ListingTurn {
    receiver: watch::Receiver<()>,
}

impl ListingTurn {
    /// Whether this listing was replaced or its connection ended.
    pub(super) fn is_cancelled(&self) -> bool {
        self.receiver.is_closed()
    }

    /// Waits for one of `slots`, or for this listing to be cancelled, in
    /// which case it is `None`. A slot taken here still needs
    /// [`ListingTurn::confirm`] before the read starts.
    pub(super) async fn take_slot(&mut self, slots: &Arc<Semaphore>) -> Option<RowSlot> {
        let receiver = &mut self.receiver;
        tokio::select! {
            permit = Arc::clone(slots).acquire_owned() => permit.ok().map(|permit| RowSlot { _permit: permit }),
            () = async {
                // Only the sender's drop ends this: no value is ever sent.
                while receiver.changed().await.is_ok() {}
            } => None,
        }
    }

    /// Checks again right after the slot was taken, since the listing may
    /// have been cancelled while the slot was being handed over. A cancelled
    /// listing gives the slot back at once.
    pub(super) fn confirm(&self, slot: RowSlot) -> Option<RowSlot> {
        (!self.is_cancelled()).then_some(slot)
    }
}

/// A read's slot, held until the read is over and given back on drop.
pub(super) struct RowSlot {
    _permit: OwnedSemaphorePermit,
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tokio::sync::Semaphore;
    use yagura_test_support::HANG_GUARD;

    use super::*;

    /// Takes the slot on a task of its own and reports whether the turn was
    /// cancelled instead, so the caller can cancel it while it waits. With no
    /// slot free, only a cancellation lets the wait end.
    fn wait_for_slot(
        mut turn: ListingTurn,
        slots: &Arc<Semaphore>,
    ) -> tokio::task::JoinHandle<Option<bool>> {
        let slots = Arc::clone(slots);
        tokio::spawn(async move { turn.take_slot(&slots).await.map(|_slot| true) })
    }

    async fn settled(waiting: tokio::task::JoinHandle<Option<bool>>) -> Option<bool> {
        tokio::time::timeout(HANG_GUARD, waiting)
            .await
            .expect("a wait for a slot ends when its turn is cancelled")
            .expect("the waiting task ran to its end")
    }

    #[tokio::test]
    async fn a_new_turn_for_a_target_cancels_only_the_waiting_turn_it_replaces() {
        let slots = Arc::new(Semaphore::new(0));
        let mut turns = ListingTurns::new();
        let replaced = wait_for_slot(turns.begin("alpha"), &slots);
        let other_target = wait_for_slot(turns.begin("beta"), &slots);

        let newest = turns.begin("alpha");

        assert_eq!(
            settled(replaced).await,
            None,
            "the replaced turn is cancelled"
        );
        assert!(!newest.is_cancelled(), "the newest turn is live");
        slots.add_permits(1);
        assert_eq!(
            settled(other_target).await,
            Some(true),
            "a turn for another target keeps waiting for its slot and gets it"
        );
    }

    #[tokio::test]
    async fn dropping_the_table_cancels_every_waiting_turn() {
        let slots = Arc::new(Semaphore::new(0));
        let mut turns = ListingTurns::new();
        let first = wait_for_slot(turns.begin("alpha"), &slots);
        let second = wait_for_slot(turns.begin("beta"), &slots);

        drop(turns);

        assert_eq!(settled(first).await, None);
        assert_eq!(settled(second).await, None);
    }

    #[tokio::test]
    async fn a_turn_cancelled_after_its_slot_was_taken_gives_the_slot_back() {
        let slots = Arc::new(Semaphore::new(1));
        let mut turns = ListingTurns::new();
        let mut turn = turns.begin("alpha");
        let slot = turn
            .take_slot(&slots)
            .await
            .expect("a live turn takes a free slot");
        assert_eq!(slots.available_permits(), 0);

        let slot = turn
            .confirm(slot)
            .expect("a live turn keeps the slot it took");
        assert_eq!(slots.available_permits(), 0);

        drop(turns);
        assert!(
            turn.confirm(slot).is_none(),
            "a turn cancelled after taking its slot does not go on"
        );
        assert_eq!(
            slots.available_permits(),
            1,
            "the slot is free again once the turn is refused"
        );
    }

    #[test]
    fn a_turn_is_cancelled_only_by_its_sender_being_dropped_and_finished_turns_leave_the_table() {
        let mut turns = ListingTurns::new();
        let replaced = turns.begin("alpha");
        let other_target = turns.begin("beta");
        assert!(!replaced.is_cancelled() && !other_target.is_cancelled());

        let newest = turns.begin("alpha");
        assert!(replaced.is_cancelled(), "replacing drops the old sender");
        assert!(!newest.is_cancelled() && !other_target.is_cancelled());

        drop(turns.begin("gamma"));
        let _delta = turns.begin("delta");
        assert_eq!(
            turns.live.len(),
            3,
            "the finished gamma is forgotten; the live alpha, beta and delta are kept"
        );

        drop(turns);
        assert!(newest.is_cancelled() && other_target.is_cancelled());
    }
}
