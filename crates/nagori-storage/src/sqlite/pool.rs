use std::{
    ops::{Deref, DerefMut},
    sync::{Condvar, Mutex, PoisonError},
    time::{Duration, Instant},
};

use nagori_core::{AppError, Result};
use rusqlite::Connection;

use super::convert::lock_err;

/// Number of physical `SQLite` connections we keep around for file-backed
/// stores.
///
/// The previous design held a single `Mutex<Connection>` and serialised every
/// read against every write. With WAL mode, `SQLite` already supports many
/// concurrent readers plus one writer on separate connections — so a small
/// pool lets the search fan-out (substring/FTS/ngram), preview hydration,
/// and capture writes proceed in parallel instead of queueing on one
/// process-wide mutex. Four is enough to soak up the hybrid search fan-out
/// (3 reads) plus an in-flight write without blocking, while keeping the
/// per-process file-descriptor cost bounded.
pub(crate) const POOL_CAPACITY: usize = 4;

/// How long one storage call may wait for its turn before it fails with a
/// [`WaitTimeout`].
///
/// Longer than `busy_timeout` (5 s, see `configure_connection`): a connection
/// stuck behind the writer lock gives up and comes back within that time, so a
/// shorter limit would fail calls that were about to be served. Short enough
/// that two calls in a row waiting it out (14 s) still end before the IPC
/// client's 15 s request deadline, so the caller sees this error rather than a
/// silent timeout. It bounds the wait only, never the query that follows.
pub(crate) const WAIT_LIMIT: Duration = Duration::from_secs(7);

/// A wait worth a warning even though it was served in the end.
const SLOW_WAIT: Duration = Duration::from_secs(1);

/// What a storage call was waiting for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WaitReason {
    /// Every pooled connection was in use.
    Connections,
    /// Searches already held every slot reserved for them.
    SearchSlots,
}

impl WaitReason {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Connections => "connections_in_use",
            Self::SearchSlots => "search_slots_in_use",
        }
    }
}

/// A storage call gave up waiting for its turn; nothing was read or written.
///
/// Kept in the error's source chain, apart from `SQLite`'s own busy error: that
/// one means another connection held the database lock, this one that no
/// connection was free to even ask.
#[derive(Debug)]
struct WaitTimeout {
    reason: WaitReason,
    waited: Duration,
}

impl std::fmt::Display for WaitTimeout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "timed out after {:.1}s waiting for a database connection ({})",
            self.waited.as_secs_f64(),
            self.reason.as_str(),
        )
    }
}

impl std::error::Error for WaitTimeout {}

/// Log a wait that hit the limit and build its error.
pub(crate) fn wait_timed_out(reason: WaitReason, waited: Duration) -> AppError {
    tracing::warn!(
        reason = reason.as_str(),
        waited_ms = waited.as_millis(),
        "db_wait_timed_out"
    );
    let timeout = WaitTimeout { reason, waited };
    AppError::storage_with(timeout.to_string(), timeout)
}

/// Log a wait that was served late.
pub(crate) fn note_wait(reason: WaitReason, waited: Duration) {
    if waited >= SLOW_WAIT {
        tracing::warn!(
            reason = reason.as_str(),
            waited_ms = waited.as_millis(),
            "db_wait_slow"
        );
    }
}

/// Whether `err` is a storage call that gave up waiting for a database
/// connection.
///
/// Like [`is_busy`](super::is_busy) it is transient and left nothing half
/// done, so a background pass may try the same work again.
#[must_use]
pub fn is_wait_timeout(err: &AppError) -> bool {
    let AppError::Storage {
        source: Some(source),
        ..
    } = err
    else {
        return false;
    };
    source.is::<WaitTimeout>()
}

/// Bounded pool of `SQLite` connections.
///
/// `slots` holds whichever connections are currently idle. Acquirers pop the
/// front of the vector and return the connection on guard drop, notifying
/// any thread waiting in `available`. A pool with `capacity == 1` collapses
/// to today's single-`Mutex<Connection>` semantics — used for in-memory test
/// stores where each `Connection::open_in_memory` would create an entirely
/// separate database.
pub(crate) struct ConnPool {
    pub(crate) slots: Mutex<Vec<Connection>>,
    available: Condvar,
    /// [`WAIT_LIMIT`], except in tests that wait it out.
    pub(crate) wait_limit: Duration,
}

impl ConnPool {
    pub(crate) const fn new(connections: Vec<Connection>) -> Self {
        Self {
            slots: Mutex::new(connections),
            available: Condvar::new(),
            wait_limit: WAIT_LIMIT,
        }
    }

    pub(crate) fn acquire(&self) -> Result<PooledConn<'_>> {
        self.acquire_within(self.wait_limit)
    }

    /// Check a connection out, waiting at most `limit` for one.
    pub(crate) fn acquire_within(&self, limit: Duration) -> Result<PooledConn<'_>> {
        let started = Instant::now();
        let slots = self.slots.lock().map_err(|err| lock_err(&err))?;
        let (mut slots, _) = self
            .available
            .wait_timeout_while(slots, limit, |slots| slots.is_empty())
            .map_err(|err| lock_err(&err))?;
        // Decided by the slot, not by the clock: a connection that came back
        // right at the limit is used.
        let conn = slots.pop();
        drop(slots);
        let waited = started.elapsed();
        let Some(conn) = conn else {
            return Err(wait_timed_out(WaitReason::Connections, waited));
        };
        note_wait(WaitReason::Connections, waited);
        Ok(PooledConn {
            conn: Some(conn),
            pool: self,
        })
    }

    fn release(&self, conn: Connection) {
        // The slots mutex only ever guards push/pop of idle connection handles
        // — no fallible work runs under it — so a poisoned lock can only mean an
        // unrelated thread panicked while holding the guard, not that the pool
        // invariant is broken. Recover the guard with `into_inner` rather than
        // dropping the connection on the floor: silently discarding it would
        // shrink the pool by one for the rest of the process, and skipping
        // `notify_one` would leave an `acquire` waiter parked forever (the bug a
        // bare `if let Ok(..)` introduced).
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        slots.push(conn);
        self.available.notify_one();
    }
}

/// RAII guard for a connection borrowed from a [`ConnPool`].
///
/// Drop returns the connection so callers don't need to release manually,
/// even on panic. The `Deref`/`DerefMut` impls make `PooledConn` a drop-in
/// replacement for the previous `MutexGuard<Connection>` callsites.
pub(crate) struct PooledConn<'a> {
    conn: Option<Connection>,
    pool: &'a ConnPool,
}

impl Deref for PooledConn<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.conn.as_ref().expect("connection live")
    }
}

impl DerefMut for PooledConn<'_> {
    fn deref_mut(&mut self) -> &mut Connection {
        self.conn.as_mut().expect("connection live")
    }
}

impl Drop for PooledConn<'_> {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            self.pool.release(conn);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool_of(capacity: usize) -> ConnPool {
        let slots = (0..capacity)
            .map(|_| Connection::open_in_memory().expect("open in-memory conn"))
            .collect();
        ConnPool::new(slots)
    }

    #[test]
    fn release_returns_connections_so_repeated_acquire_never_deadlocks() {
        let pool = pool_of(2);
        // Acquire to capacity, then drop, more times than the pool is deep.
        // Each guard drop must return its connection so the next round finds
        // a free slot — a leak here would deadlock the second iteration.
        for _ in 0..10 {
            let a = pool.acquire().unwrap();
            let b = pool.acquire().unwrap();
            assert!(
                pool.slots.lock().unwrap().is_empty(),
                "both connections are checked out"
            );
            drop(a);
            drop(b);
            assert_eq!(
                pool.slots.lock().unwrap().len(),
                2,
                "every connection must return to the pool on drop"
            );
        }
    }

    #[test]
    fn acquire_parks_until_a_connection_is_released_then_wakes_the_waiter() {
        use std::sync::mpsc;
        use std::time::Duration;

        // Leak the pool to `'static` and run the waiter on a *detached* thread
        // (not `thread::scope`): if `release`/`notify_one` regresses, the
        // waiter parks forever, and a scoped join would then hang the whole
        // suite. Detached + `recv_timeout` turns that regression into a clean
        // test *failure* instead — the abandoned thread is never joined.
        let pool: &'static ConnPool = Box::leak(Box::new(pool_of(1)));

        // Hold the sole connection: a second acquirer has no slot and must
        // park on the condvar rather than spin or fail.
        let held = pool.acquire().unwrap();

        let (acquired_tx, acquired_rx) = mpsc::channel();
        std::thread::spawn(move || {
            // Blocks inside `acquire` until the held connection is released.
            let _conn = pool.acquire().unwrap();
            let _ = acquired_tx.send(());
        });

        // Give the waiter ample time to reach `Condvar::wait` and park. The
        // duration is not asserted on — it only ensures the waiter is parked
        // *before* the release, so the wakeup genuinely depends on
        // `notify_one` rather than the waiter arriving late to a free slot.
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            acquired_rx.try_recv().is_err(),
            "waiter must park while the only connection is held"
        );

        // Releasing notifies the condvar and hands the connection over. A
        // broken `release`/`notify_one` leaves the waiter parked, so the
        // `recv_timeout` fails the test rather than blocking forever.
        drop(held);
        acquired_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("releasing a connection must wake the parked waiter");
    }

    #[test]
    fn acquire_gives_up_at_the_limit_and_serves_again_after_a_release() {
        let pool = pool_of(1);
        let limit = Duration::from_millis(50);
        let held = pool.acquire().unwrap();

        let started = Instant::now();
        let Err(err) = pool.acquire_within(limit) else {
            panic!("no connection was free");
        };
        assert!(started.elapsed() >= limit, "it must wait before failing");
        assert!(is_wait_timeout(&err));
        assert!(
            !super::super::is_busy(&err),
            "not to be mistaken for a held database lock",
        );

        drop(held);
        pool.acquire_within(limit)
            .expect("a released connection serves the next caller");
    }

    #[test]
    fn a_busy_database_is_not_a_wait_timeout() {
        let busy = rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY),
            None,
        );
        let err = super::super::convert::storage_err(busy);
        assert!(super::super::is_busy(&err));
        assert!(!is_wait_timeout(&err));
    }

    #[test]
    fn release_recovers_a_poisoned_mutex_instead_of_dropping_the_connection() {
        use std::panic::{AssertUnwindSafe, catch_unwind};

        let pool = pool_of(1);
        // Check the sole connection out, then poison the slots mutex by
        // panicking while a separate guard is held. The guard is dropped
        // mid-unwind, so the mutex is now poisoned but the held `PooledConn`
        // still owns the connection.
        let held = pool.acquire().unwrap();
        let _ = catch_unwind(AssertUnwindSafe(|| {
            let _guard = pool.slots.lock().unwrap();
            panic!("poison the slots mutex");
        }));

        // Returning the connection must still push it back even though the
        // mutex is poisoned — a bare `if let Ok(..)` would have dropped it on
        // the floor and never notified, permanently shrinking the pool.
        drop(held);
        let recovered = pool.slots.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(
            recovered.len(),
            1,
            "release must recover the poisoned guard and return the connection",
        );
    }
}
