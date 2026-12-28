// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::log;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;
use tokio::time::timeout;

/// What is being done. It never stops halfway: not when whoever asked goes away, or gives up waiting,
/// and not when the program is asked to stop. Only something that will never end is given up, such as a
/// query to a machine that is gone. That is the same as losing the connection: nobody knows if it was done.
#[derive(Debug)]
pub(crate) struct Work {
    places: Arc<Semaphore>,
    most: u32,
    longest: Duration,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NoResult {
    /// There is no place, or the program is stopping. Nothing was done.
    Busy,
    /// Nobody waits any longer, but it goes on.
    TooLong,
    Panicked,
}

impl Work {
    pub fn new(most: u32, longest: Duration) -> Self {
        Self {
            places: Arc::new(Semaphore::new(most as usize)),
            most,
            longest,
        }
    }

    /// `patience` is how long whoever asked waits. If it goes on after that and then has no result, `late` hears why:
    /// nobody else is there to say it.
    pub async fn run<T: Send + 'static>(
        &self,
        task: impl Future<Output = T> + Send + 'static,
        patience: Duration,
        late: impl FnOnce(NoResult) + Send + 'static,
    ) -> Result<T, NoResult> {
        let Ok(place) = Arc::clone(&self.places).try_acquire_owned() else {
            return Err(NoResult::Busy);
        };
        // The connection can end at any time, and takes with it whatever isn't in a task of its own.
        let longest = self.longest;
        let mut task = tokio::spawn(async move {
            let _place = place;
            let result = timeout(longest, task).await;
            if result.is_err() {
                log::note("something never ended, and was given up");
            }
            result
        });
        let result = |ended| match ended {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(_)) => Err(NoResult::TooLong),
            Err(_) => Err(NoResult::Panicked),
        };
        if let Ok(ended) = timeout(patience, &mut task).await {
            return result(ended);
        }
        tokio::spawn(async move {
            if let Err(why) = result(task.await) {
                late(why);
            }
        });
        Err(NoResult::TooLong)
    }

    /// Waits for everything that already started, and lets nothing else start.
    pub async fn finish(&self) {
        // From here on, the places that get free are for this.
        let _all = self.places.acquire_many(self.most).await;
        self.places.close();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use tokio::sync::oneshot;
    use tokio::time::sleep;

    const LONG: Duration = Duration::from_secs(20);
    const SHORT: Duration = Duration::from_millis(50);

    /// Something that only ends when the test says so, and then says that it did.
    fn slow() -> (
        impl Future<Output = u8> + Send + 'static,
        oneshot::Sender<()>,
        oneshot::Receiver<()>,
    ) {
        let (end, ended) = oneshot::channel();
        let (say, done) = oneshot::channel();
        let task = async move {
            ended.await.unwrap();
            let _ = say.send(());
            7
        };
        (task, end, done)
    }

    #[tokio::test]
    async fn what_started_ends_even_if_nobody_waits() {
        // Whoever asked goes away.
        let work = Work::new(1, LONG);
        let (task, end, done) = slow();
        assert!(timeout(SHORT, work.run(task, LONG, |_| {})).await.is_err());
        end.send(()).unwrap();
        timeout(LONG, done).await.unwrap().unwrap();
        // It takes too long.
        let work = Work::new(1, LONG);
        let (task, end, done) = slow();
        assert_eq!(work.run(task, SHORT, |_| {}).await, Err(NoResult::TooLong));
        end.send(()).unwrap();
        timeout(LONG, done).await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn only_some_at_a_time() {
        let work = Arc::new(Work::new(1, LONG));
        let (task, end, _done) = slow();
        let (start, started) = oneshot::channel();
        let first = tokio::spawn({
            let work = Arc::clone(&work);
            let task = async move {
                start.send(()).unwrap();
                task.await
            };
            async move { work.run(task, LONG, |_| {}).await }
        });
        started.await.unwrap();
        assert_eq!(
            work.run(async { 1 }, LONG, |_| {}).await,
            Err(NoResult::Busy)
        );
        end.send(()).unwrap();
        assert_eq!(first.await.unwrap(), Ok(7));
        assert_eq!(work.run(async { 1 }, LONG, |_| {}).await, Ok(1));
    }

    #[tokio::test]
    async fn stopping_waits_for_what_started_and_takes_nothing_else() {
        let work = Arc::new(Work::new(2, LONG));
        let (task, end, mut done) = slow();
        // Nobody is waiting for it any more.
        assert_eq!(work.run(task, SHORT, |_| {}).await, Err(NoResult::TooLong));
        let finish = tokio::spawn({
            let work = Arc::clone(&work);
            async move { work.finish().await }
        });
        sleep(SHORT).await;
        assert!(!finish.is_finished());
        assert_eq!(
            work.run(async { 1 }, LONG, |_| {}).await,
            Err(NoResult::Busy)
        );
        assert!(done.try_recv().is_err());
        end.send(()).unwrap();
        timeout(LONG, finish).await.unwrap().unwrap();
        assert!(done.try_recv().is_ok());
        assert_eq!(
            work.run(async { 1 }, LONG, |_| {}).await,
            Err(NoResult::Busy)
        );
    }

    /// Such as a query to a machine that is gone. Its place comes back, and the program can stop.
    #[tokio::test]
    async fn what_never_ends_is_given_up() {
        let work = Work::new(1, SHORT);
        let (task, _end, mut done) = slow();
        assert_eq!(work.run(task, LONG, |_| {}).await, Err(NoResult::TooLong));
        assert_eq!(done.try_recv(), Err(oneshot::error::TryRecvError::Closed));
        assert_eq!(work.run(async { 1 }, LONG, |_| {}).await, Ok(1));
        timeout(LONG, work.finish()).await.unwrap();
    }

    /// The first line of the log promises that another one says how it ends.
    #[tokio::test]
    async fn whoever_gave_up_hears_why_there_is_no_result() {
        for (longest, panics, expected) in [
            (4 * SHORT, false, Some(NoResult::TooLong)),
            (LONG, true, Some(NoResult::Panicked)),
            // With a result, it's the task that says it.
            (LONG, false, None),
        ] {
            let work = Work::new(1, longest);
            let (say, heard) = oneshot::channel();
            let (end, ended) = oneshot::channel::<()>();
            let task = async move {
                ended.await.unwrap();
                assert!(!panics, "on purpose");
            };
            let late = move |why| say.send(why).unwrap();
            assert_eq!(work.run(task, SHORT, late).await, Err(NoResult::TooLong));
            // Otherwise it never ends, and `end` has to stay.
            let _end = if expected == Some(NoResult::TooLong) {
                Some(end)
            } else {
                end.send(()).unwrap();
                None
            };
            let heard = timeout(LONG, heard).await.unwrap();
            assert_eq!(heard.ok(), expected);
        }
    }

    #[tokio::test]
    async fn a_panic_gives_its_place_back() {
        let work = Work::new(1, LONG);
        let task = async { panic!("on purpose") };
        assert_eq!(
            work.run::<()>(task, LONG, |_| {}).await,
            Err(NoResult::Panicked)
        );
        assert_eq!(work.run(async { 1 }, LONG, |_| {}).await, Ok(1));
    }
}
