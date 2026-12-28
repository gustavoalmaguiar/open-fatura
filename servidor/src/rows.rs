// SPDX-License-Identifier: AGPL-3.0-or-later
//! Reads whole documents, which can be very long, one at a time.

use futures_util::{Stream, TryStreamExt};
use tokio::task::yield_now;

/// The next row of a query, from its `fetch`. With `fetch_all`, every document of the query would be in memory
/// at the same time, and how much that is depends on how many lines each one has.
///
/// Postgres only makes the next ones while there is room for them on the way here. With an `order by`, that
/// takes a `limit`: without one, it makes them all before it puts them in order.
pub(crate) async fn next_row<T>(
    rows: &mut (impl Stream<Item = Result<T, sqlx::Error>> + Unpin),
) -> Result<Option<T>, sqlx::Error> {
    // The next one may already be here, and then nobody else would get a turn until the last one.
    yield_now().await;
    rows.try_next().await
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use futures_util::stream;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// With everything already here, as when Postgres is faster.
    #[tokio::test]
    async fn everybody_else_gets_a_turn_before_each_row() {
        let turns = Arc::new(AtomicU32::new(0));
        let others = Arc::clone(&turns);
        tokio::spawn(async move {
            loop {
                others.fetch_add(1, Ordering::Relaxed);
                yield_now().await;
            }
        });
        let mut rows = stream::iter((1..=100).map(Ok));
        while let Some(row) = next_row(&mut rows).await.unwrap() {
            assert!(turns.load(Ordering::Relaxed) >= row, "{row}");
        }
    }
}
