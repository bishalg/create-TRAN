//! Bounded, first-come-first-served turns on the one connection (REQ-DB-008).
//!
//! Every store call waits for its turn here before it touches the connection, and gives up with
//! [`StoreError::Busy`] when its budget is spent, before any of its work starts. The budget counts
//! from when the work was asked for: [`off_runtime`](super::off_runtime) records that instant
//! ([`AskedAt`]), so a call that sat in tokio's blocking pool has less left, and one that starts
//! after its budget is gone does nothing at all. A request that has given up therefore never has
//! store work running behind it.
//!
//! Turns go in the order they were asked for (a ticket queue), so a series of short calls, such as
//! the batches of a prune, lets every caller that queued meanwhile go between two of them.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use super::StoreError;

thread_local! {
    static ASKED: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// While it lives, store calls on this thread count their budget from `at`, not from when they
/// start.
pub(crate) struct AskedAt(Option<Instant>);

impl AskedAt {
    pub(crate) fn set(at: Instant) -> Self {
        Self(ASKED.replace(Some(at)))
    }
}

impl Drop for AskedAt {
    fn drop(&mut self) {
        ASKED.set(self.0);
    }
}

/// When the work on this thread was asked for: what [`AskedAt`] set, else now.
pub(crate) fn asked() -> Instant {
    ASKED.get().unwrap_or_else(Instant::now)
}

#[derive(Debug, Default)]
struct Queue {
    /// The ticket the next caller takes.
    next: u64,
    /// The ticket whose turn it is.
    serving: u64,
    /// Tickets whose callers gave up before their turn: skipped when it comes.
    gave_up: BTreeSet<u64>,
}

impl Queue {
    fn advance(&mut self) {
        self.serving += 1;
        while self.gave_up.remove(&self.serving) {
            self.serving += 1;
        }
    }
}

/// The queue for one connection.
#[derive(Debug, Default)]
pub(crate) struct Gate {
    queue: Mutex<Queue>,
    turn: Condvar,
}

/// A caller's turn; the next one's starts when it is dropped, even by a panic.
pub(crate) struct Turn<'a>(&'a Gate);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.queue().advance();
        self.0.turn.notify_all();
    }
}

impl Gate {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for this caller's turn until `deadline`. [`StoreError::Busy`] when it does not come
    /// in time, or when the deadline had already passed.
    pub(crate) fn enter(&self, deadline: Instant) -> Result<Turn<'_>, StoreError> {
        let mut queue = self.queue();
        let ticket = queue.next;
        queue.next += 1;
        let wait = deadline.saturating_duration_since(Instant::now());
        let (mut queue, _) = self
            .turn
            .wait_timeout_while(queue, wait, |queue| queue.serving != ticket)
            .unwrap_or_else(PoisonError::into_inner);
        if queue.serving != ticket {
            queue.gave_up.insert(ticket);
            return Err(StoreError::Busy);
        }
        if wait.is_zero() {
            queue.advance();
            self.turn.notify_all();
            return Err(StoreError::Busy);
        }
        Ok(Turn(self))
    }

    /// Callers holding or waiting for a turn.
    #[cfg(test)]
    pub(crate) fn queued(&self) -> usize {
        let queue = self.queue();
        (queue.serving..queue.next)
            .filter(|ticket| !queue.gave_up.contains(ticket))
            .count()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(5)
    }

    /// Waits until `gate` has `n` callers holding or waiting.
    pub(crate) fn until_queued(gate: &Gate, n: usize) {
        while gate.queued() != n {
            std::thread::yield_now();
        }
    }

    // Verifies: REQ-DB-008
    #[test]
    fn turns_go_in_order_and_a_late_caller_gives_up_without_its_turn() {
        let gate = Arc::new(Gate::default());
        let first = gate.enter(soon()).unwrap();
        let started = Instant::now();
        assert_eq!(
            gate.enter(Instant::now() + Duration::from_millis(30)).err(),
            Some(StoreError::Busy)
        );
        assert!(started.elapsed() >= Duration::from_millis(30));

        let order = Arc::new(Mutex::new(Vec::new()));
        let waiters: Vec<_> = (0..3)
            .map(|n| {
                until_queued(&gate, n + 1);
                let (gate, order) = (gate.clone(), order.clone());
                std::thread::spawn(move || {
                    let _turn = gate.enter(soon()).unwrap();
                    order.lock().unwrap().push(n);
                })
            })
            .collect();
        until_queued(&gate, 4);
        drop(first);
        for waiter in waiters {
            waiter.join().unwrap();
        }
        assert_eq!(
            *order.lock().unwrap(),
            [0, 1, 2],
            "first come, first served"
        );
        assert_eq!(gate.queued(), 0, "the caller that gave up was skipped");
    }

    // Verifies: REQ-DB-008
    #[test]
    fn work_asked_for_longer_ago_than_its_budget_never_starts() {
        let gate = Gate::default();
        let past = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
        assert_eq!(gate.enter(past).err(), Some(StoreError::Busy));
        assert_eq!(gate.queued(), 0);
        assert!(gate.enter(soon()).is_ok(), "the queue moved on");
    }

    // Verifies: REQ-DB-008
    #[test]
    fn the_asked_instant_lasts_while_it_is_set() {
        let before = Instant::now();
        let long_ago = before.checked_sub(Duration::from_secs(60)).unwrap();
        {
            let _asked = AskedAt::set(long_ago);
            assert_eq!(asked(), long_ago);
        }
        assert!(asked() >= before, "unset again");
    }
}
