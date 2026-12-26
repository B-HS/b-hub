//! How much of what is sent and fetched may lie in memory at once. The applications share a process, which ends when its memory runs out.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError, Weak},
    time::Duration,
};

use axum::{
    body::Bytes,
    extract::Request,
    http::{HeaderMap, header::CONTENT_LENGTH},
};
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore},
    time::timeout,
};

use super::{Rbms, error::Result, extract::read_body, limits::body};
use crate::error::AppError;

const KIB: usize = 1024;
const MIB: usize = 1024 * KIB;
/// The bodies of runs that may be on their way into the database. Reading one can take more than ten times its size.
const RUNS: usize = 4 * MIB;
const SETTINGS: usize = 4 * MIB;
const REPLAYS: usize = 32 * MIB;
/// What is read from a trace can take eight times its size, and its analysis even more.
const TRACES: usize = 8 * MIB;
const PATTERNS: usize = 8 * MIB;
/// Fewer than the application has connections, so that runs can still be stored.
const ANSWERS_AT_ONCE: usize = 4;
/// Lists of analyzed runs. Each can take tens of megabytes.
const LISTS_AT_ONCE: usize = 3;
/// How long somebody may wait for a place.
const PATIENCE: Duration = Duration::from_secs(3);
/// How long a body may take to arrive. The game gives up long before.
const ARRIVAL: Duration = Duration::from_secs(10);
/// The same for a trace, for which the game waits longer.
const TRACE_ARRIVAL: Duration = Duration::from_secs(30);
/// When whoever was sent away may ask again.
const RETRY_AFTER: Duration = Duration::from_secs(3);

/// What a body contains.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Run,
    Setting,
    Replay,
    Trace,
    Pattern,
}

pub struct Room {
    runs: Arc<Semaphore>,
    settings: Arc<Semaphore>,
    replays: Arc<Semaphore>,
    traces: Arc<Semaphore>,
    patterns: Arc<Semaphore>,
    answers: Arc<Semaphore>,
    lists: Arc<Semaphore>,
    /// Those whose trace is on its way. The game sends one after the other.
    senders: Mutex<HashMap<String, Weak<Semaphore>>>,
}

/// Room that is taken until this is dropped.
#[derive(Debug)]
pub struct Place(#[allow(dead_code, reason = "only dropping it matters")] OwnedSemaphorePermit);

/// An answer that keeps its place until it was sent.
struct Answer {
    content: Vec<u8>,
    _place: Place,
}

impl AsRef<[u8]> for Answer {
    fn as_ref(&self) -> &[u8] {
        &self.content
    }
}

impl Default for Room {
    fn default() -> Self {
        let room = |bytes: usize| Arc::new(Semaphore::new(bytes / KIB));
        Self {
            runs: room(RUNS),
            settings: room(SETTINGS),
            replays: room(REPLAYS),
            traces: room(TRACES),
            patterns: room(PATTERNS),
            answers: Arc::new(Semaphore::new(ANSWERS_AT_ONCE)),
            lists: Arc::new(Semaphore::new(LISTS_AT_ONCE)),
            senders: Mutex::default(),
        }
    }
}

/// How many KiB a body takes. One that does not tell may have any size.
fn size_of(headers: &HeaderMap, max: usize) -> u32 {
    let told = headers.get(CONTENT_LENGTH).and_then(|length| length.to_str().ok()?.parse().ok());
    let size = told.unwrap_or(max).min(max).div_ceil(KIB).max(1);
    u32::try_from(size).unwrap_or(u32::MAX)
}

async fn take(room: &Arc<Semaphore>, amount: u32) -> Result<Place> {
    let place = timeout(PATIENCE, room.clone().acquire_many_owned(amount)).await;
    let place = place.map_err(|_| {
        tracing::warn!("there was no room for a request");
        AppError::ServiceUnavailable(RETRY_AFTER)
    })?;
    Ok(Place(place.expect("nothing closes this")))
}

impl Room {
    /// Waits until there is room for a body, and only then reads it. The place has to be kept for as long as anything of the body is.
    pub async fn receive(&self, kind: Kind, request: Request) -> Result<(Bytes, Place)> {
        let (room, max) = match kind {
            Kind::Run => (&self.runs, body::SCORE),
            Kind::Setting => (&self.settings, body::SETTING),
            Kind::Replay => (&self.replays, body::REPLAY),
            Kind::Trace => (&self.traces, body::TRACE),
            Kind::Pattern => (&self.patterns, body::CHART_PATTERN),
        };
        let arrival = if matches!(kind, Kind::Trace) { TRACE_ARRIVAL } else { ARRIVAL };
        let place = take(room, size_of(request.headers(), max)).await?;
        let body = timeout(arrival, read_body(request)).await;
        let body = body.map_err(|_| AppError::ServiceUnavailable(RETRY_AFTER))??;
        Ok((body, place))
    }

    /// Receives a trace like [`Room::receive`], but only one at a time from each account, so that a slow connection takes a single place.
    pub async fn receive_trace(&self, account_id: &str, request: Request) -> Result<(Bytes, Place)> {
        let turns = self.turns_of(account_id);
        let _turn = take(&turns, 1).await?;
        self.receive(Kind::Trace, request).await
    }

    fn turns_of(&self, account_id: &str) -> Arc<Semaphore> {
        let mut senders = self.senders.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(turns) = senders.get(account_id).and_then(Weak::upgrade) {
            return turns;
        }
        senders.retain(|_, turns| turns.strong_count() > 0);
        let turns = Arc::new(Semaphore::new(1));
        senders.insert(account_id.to_owned(), Arc::downgrade(&turns));
        turns
    }

    /// Waits until a large answer may be read from the database.
    pub async fn answer(&self) -> Result<Place> {
        take(&self.answers, 1).await
    }

    /// Waits until a list of analyzed runs may be read from the database.
    #[allow(dead_code, reason = "bundles S11 and S12 use this")]
    pub async fn plays(&self) -> Result<Place> {
        take(&self.lists, 1).await
    }
}

impl Place {
    /// Keeps the place until the content was sent, or whoever wanted it is gone.
    pub fn hold(self, content: Vec<u8>) -> Bytes {
        Bytes::from_owner(Answer { content, _place: self })
    }
}

impl Rbms {
    /// Stores something to its end, even when the game stops waiting. Otherwise a run could be stored without counting, or a replay
    /// without its run knowing.
    pub async fn finish<T, F>(&self, name: &'static str, place: Place, work: impl FnOnce(Self) -> F) -> T
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
    {
        let work = work(self.clone());
        let work = async move {
            let _place = place;
            work.await
        };
        self.services.background.complete(name, work).await
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;

    use super::*;
    use crate::rbms::error::Code;

    fn request(length: Option<usize>) -> Request {
        let mut request = Request::new(Body::from("{}"));
        if let Some(length) = length {
            request.headers_mut().insert(CONTENT_LENGTH, length.into());
        }
        request
    }

    #[tokio::test(start_paused = true)]
    async fn sends_away_what_has_no_room() {
        let room = Room::default();
        for (kind, max, bytes) in [
            (Kind::Run, body::SCORE, RUNS),
            (Kind::Setting, body::SETTING, SETTINGS),
            (Kind::Replay, body::REPLAY, REPLAYS),
            (Kind::Trace, body::TRACE, TRACES),
            (Kind::Pattern, body::CHART_PATTERN, PATTERNS),
        ] {
            let mut places = Vec::new();
            // Some of these do not tell their size, and some claim more than they may send.
            for number in 0..bytes / max {
                let length = [None, Some(max), Some(usize::MAX)][number % 3];
                places.push(room.receive(kind, request(length)).await.unwrap().1);
            }
            let error = room.receive(kind, request(Some(2))).await.unwrap_err();
            assert_eq!(error.code(), Code::ServiceUnavailable, "{kind:?}");
            places.pop();
            room.receive(kind, request(Some(2))).await.unwrap();
        }
    }

    #[tokio::test(start_paused = true)]
    async fn does_not_wait_forever_for_a_body() {
        let room = Room::default();
        let never = Body::from_stream(futures_util::stream::pending::<std::io::Result<Bytes>>());
        let error = room.receive(Kind::Run, Request::new(never)).await.unwrap_err();
        assert_eq!(error.code(), Code::ServiceUnavailable);
        assert_eq!(room.runs.available_permits(), RUNS / KIB);
    }

    #[tokio::test(start_paused = true)]
    async fn gives_an_account_one_place_for_the_traces_on_their_way() {
        let room = Arc::new(Room::default());
        let never = || Request::new(Body::from_stream(futures_util::stream::pending::<std::io::Result<Bytes>>()));
        let slow: Vec<_> = (0..TRACES / body::TRACE)
            .map(|_| {
                let (room, request) = (room.clone(), never());
                tokio::spawn(async move { room.receive_trace("slow", request).await.map(drop) })
            })
            .collect();
        tokio::task::yield_now().await;
        assert_eq!(room.traces.available_permits(), (TRACES - body::TRACE) / KIB);

        let mut places = Vec::new();
        for _ in 1..TRACES / body::TRACE {
            places.push(room.receive_trace("other", request(None)).await.unwrap().1);
        }
        drop(places);
        for request in slow {
            assert_eq!(request.await.unwrap().unwrap_err().code(), Code::ServiceUnavailable);
        }
        // Whoever was sent away can come back, and nobody is remembered for longer than that.
        room.receive_trace("slow", request(None)).await.unwrap();
        assert_eq!(room.senders.lock().unwrap().len(), 1);
        assert_eq!(room.traces.available_permits(), TRACES / KIB);
    }

    #[tokio::test(start_paused = true)]
    async fn keeps_the_place_of_an_answer_until_it_was_sent() {
        let room = Room::default();
        let mut answers = Vec::new();
        for _ in 0..ANSWERS_AT_ONCE {
            answers.push(room.answer().await.unwrap().hold(vec![b'a'; 3]));
        }
        assert_eq!(room.answer().await.unwrap_err().code(), Code::ServiceUnavailable);
        assert_eq!(answers.pop().unwrap(), "aaa");
        room.answer().await.unwrap();
    }
}
