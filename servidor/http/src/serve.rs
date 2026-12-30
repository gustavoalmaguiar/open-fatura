// SPDX-License-Identifier: AGPL-3.0-or-later
//! Takes the connections, and lets go of them. `axum::serve` has no limit of time for the headers, and
//! no limit of connections, so this uses hyper, which axum already brings.

use crate::log;
use crate::stream::Stream;
use crate::work::Work;
use axum::Router;
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::server::graceful::GracefulShutdown;
use hyper_util::service::TowerToHyperService;
use std::io;
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::select;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::{sleep, timeout};

/// What keeps one request, or many, from using up the program.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The next ones wait for one to end.
    pub connections: usize,
    /// How long a connection can go without the headers of a request. It's longer than what a proxy
    /// keeps one without use: 60 seconds in nginx and 2 minutes in Caddy. If this was shorter, it could
    /// close it just when the proxy sends a request.
    pub idle: Duration,
    /// For the headers of a request, in bytes.
    pub headers: usize,
    /// How long a body can take to get here.
    pub body: Duration,
    /// The same for a draft, which can be much longer.
    pub draft: Duration,
    /// How long a draft can go without any part of it getting here.
    pub pause: Duration,
    /// Drafts getting here at the same time. The next ones are refused, so that there are always
    /// connections for everything else.
    pub arriving: usize,
    /// The memory that all the drafts share for what is over 64 KB in each one, in bytes. Every
    /// connection has memory for the rest.
    pub bodies: usize,
    /// How long a draft waits for others to leave that memory.
    pub room: Duration,
    /// How long an answer can wait for the other side to have room for more. Its system can only say so
    /// after 256 KB or more were read, so whoever reads less than about 3 KB per second can be cut.
    pub unread: Duration,
    /// Requests of one person at the same time, from when they start to arrive until the answer. The next
    /// ones wait as long as `room`. Together they never take more than this many drafts of memory.
    pub person: usize,
    /// The same for a whole company, from when the answer starts. A slow one would leave the others without places.
    pub company: usize,
    /// Requests of one company whose session is being looked at, at the same time. As many can be signing in, or
    /// wrong passwords would keep waiting whoever is already there.
    pub arriving_here: usize,
    /// Requests about every company of a browser at the same time.
    pub lists: usize,
    /// Requests being answered at the same time. The next ones are refused.
    pub requests: u32,
    /// How many of those can be without a session. Together with `checks`, much less than all of them.
    pub strangers: usize,
    /// Sessions being looked at, or ending, at the same time. The next ones wait as long as `room`. Together
    /// with `strangers`, it's below what `requests` allows.
    pub checks: usize,
    /// How long someone waits for an answer, without the time of the body. It's shorter than the 60 seconds
    /// that nginx waits, so that people get the `support_id`. A draft can also wait as long as `room`.
    pub answer: Duration,
    /// Emails on their way at the same time, in all the companies together. The next ones are refused at once. The mail
    /// server is someone else's, and when it's stuck each one waits 40 seconds. Meanwhile it keeps its company open, and only
    /// `companies::MOST_OPEN` can be, so these are less than half of them.
    pub mailing: usize,
    /// How many of those can be of one company. Even if they are all of one person, most of the places of that person, and of
    /// the company, are still for everything else.
    pub mailing_of_company: usize,
    /// SAF-T files being made at the same time, and never two of a company. The next ones wait as long as `room`.
    /// Each one reads every document of a company, which takes Postgres more than anything else here.
    pub making: usize,
    /// SAF-T files that take room on the disk, from when they start being made until the last byte left. The next
    /// ones wait as long as `room`.
    pub leaving: usize,
    /// How many of those can be of one company. It's less than all of them, or its slow connections would leave
    /// the others without any.
    pub leaving_of_company: usize,
    /// How long a file can take to leave, plus the time that its length takes at the `slowest` speed, in bytes per
    /// second. That's what ends the wait of whoever comes behind slow connections.
    pub download: Duration,
    pub slowest: u64,
    /// After this, something that didn't end never will. Nothing here takes a minute.
    pub longest: Duration,
    /// How long the last answers can take to leave when the program stops. Then, how long the check and the
    /// connections to Postgres can take to end.
    pub goodbye: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            connections: 512,
            idle: Duration::from_secs(125),
            headers: 64 * 1024,
            body: Duration::from_secs(30),
            draft: Duration::from_secs(120),
            pause: Duration::from_secs(15),
            arriving: 128,
            bodies: 64 * 1024 * 1024,
            room: Duration::from_secs(2),
            unread: Duration::from_secs(180),
            person: 8,
            company: 16,
            arriving_here: 4,
            lists: 8,
            requests: 64,
            strangers: 16,
            checks: 16,
            answer: Duration::from_secs(55),
            mailing: 4,
            mailing_of_company: 2,
            making: 2,
            leaving: 8,
            leaving_of_company: 2,
            download: Duration::from_secs(60),
            slowest: 50 * 1000,
            longest: Duration::from_secs(5 * 60),
            goodbye: Duration::from_secs(5),
        }
    }
}

/// Answers until `stop` ends. Then it takes no more connections, waits for everything that already
/// started, and only then returns.
pub(crate) async fn serve(
    listener: TcpListener,
    router: Router,
    work: Arc<Work>,
    limits: Limits,
    stop: impl Future<Output = ()>,
) {
    let connections = GracefulShutdown::new();
    let places = Arc::new(Semaphore::new(limits.connections));
    let mut stop = pin!(stop);
    loop {
        let accepted = select! {
            biased;
            () = &mut stop => break,
            it = accept(&listener, &places) => it,
        };
        let Some((stream, place)) = accepted else {
            continue;
        };
        let connection = http1::Builder::new()
            .timer(TokioTimer::new())
            .header_read_timeout(limits.idle)
            .max_buf_size(limits.headers)
            .serve_connection(
                TokioIo::new(Stream::new(stream, limits.unread)),
                TowerToHyperService::new(router.clone()),
            );
        let connection = connections.watch(connection);
        tokio::spawn(async move {
            let _place = place;
            // It fails if the other side is gone, idle or not following the protocol.
            let _ = connection.await;
        });
    }
    drop(listener);
    log::note("stopping, after what already started");
    let connections = tokio::spawn(connections.shutdown());
    work.finish().await;
    // Only answers are missing now, and a body that never got here in full.
    let _ = timeout(limits.goodbye, connections).await;
}

async fn accept(
    listener: &TcpListener,
    places: &Arc<Semaphore>,
) -> Option<(TcpStream, OwnedSemaphorePermit)> {
    let place = Arc::clone(places).acquire_owned().await.ok()?;
    match listener.accept().await {
        Ok((stream, _)) => {
            // Answers are small, and shouldn't wait for more.
            let _ = stream.set_nodelay(true);
            Some((stream, place))
        }
        Err(error) => {
            // Whoever connected can be gone already.
            if error.kind() != io::ErrorKind::ConnectionAborted {
                log::failure("can't take a connection", &error);
                // It's usually a lack of files or memory. Don't make it worse by trying at once.
                sleep(Duration::from_millis(100)).await;
            }
            None
        }
    }
}
