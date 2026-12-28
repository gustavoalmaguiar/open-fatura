// SPDX-License-Identifier: AGPL-3.0-or-later
//! Reads whole documents, which can be very long, one at a time.

use futures_util::{Stream, TryStreamExt};
use std::time::{Duration, Instant};
use tokio::task::yield_now;

/// How long the others can wait for a turn, besides what one document takes. A turn costs much more than
/// reading a short document, so giving one before each would make them slower.
const TURN: Duration = Duration::from_millis(1);

/// The rows of a query, from its `fetch`. With `fetch_all`, every document of the query would be in memory at
/// the same time, and how much that is depends on how many lines each one has.
///
/// Postgres only makes the next ones while there is room for them on the way here. With an `order by`, that
/// takes a `limit all`: it leaves nothing out, but without it Postgres makes them all before it puts them in
/// order. Never a number there: with two documents in the same place, the last one would be missing.
pub(crate) struct Rows<S> {
    rows: S,
    /// When the others had their last turn.
    turn: Instant,
}

impl<T, S: Stream<Item = Result<T, sqlx::Error>> + Unpin> Rows<S> {
    pub fn new(rows: S) -> Self {
        Self {
            rows,
            turn: Instant::now(),
        }
    }

    pub async fn next(&mut self) -> Result<Option<T>, sqlx::Error> {
        // The next one may already be here, and then nobody else would get a turn until the last one.
        if self.turn.elapsed() >= TURN {
            yield_now().await;
            self.turn = Instant::now();
        }
        self.rows.try_next().await
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use futures_util::stream;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// Somebody else who always wants a turn, and how many they had.
    fn others() -> Arc<AtomicU32> {
        let turns = Arc::new(AtomicU32::new(0));
        let others = Arc::clone(&turns);
        tokio::spawn(async move {
            loop {
                others.fetch_add(1, Ordering::Relaxed);
                yield_now().await;
            }
        });
        turns
    }

    /// With everything already here, as when Postgres is faster, and documents that take a whole turn.
    #[tokio::test]
    async fn everybody_else_gets_a_turn_between_long_documents() {
        let turns = others();
        let mut rows = Rows::new(stream::iter((0..10).map(Ok)));
        while let Some(before) = rows.next().await.unwrap() {
            assert!(turns.load(Ordering::Relaxed) >= before, "{before}");
            std::thread::sleep(TURN);
        }
    }

    /// However slow the computer is, they don't get more turns than the time has.
    #[tokio::test]
    async fn short_documents_do_not_wait_for_the_others() {
        let turns = others();
        let start = Instant::now();
        let mut rows = Rows::new(stream::iter((0..10_000).map(Ok)));
        while rows.next().await.unwrap().is_some() {}
        let most = 2 * (start.elapsed().as_millis() / TURN.as_millis() + 1);
        assert!(u128::from(turns.load(Ordering::Relaxed)) <= most, "{most}");
    }
}
