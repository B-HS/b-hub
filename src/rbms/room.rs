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
const FOLDERS: usize = 4 * MIB;
/// The charts of folders that may be on their way to somebody, four times as many as the largest folder has.
const FOLDER_ITEMS: usize = 8000;
/// What is read from a trace can take eight times its size, and its analysis even more.
const TRACES: usize = 8 * MIB;
const PATTERNS: usize = 8 * MIB;
/// Fewer than the application has connections, so that runs can still be stored.
const ANSWERS_AT_ONCE: usize = 4;
/// Changes of folders keep a connection while they wait for each other. This leaves the others to everybody else.
const FOLDER_CHANGES_AT_ONCE: usize = 2;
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
    Folder,
    Trace,
    Pattern,
}

pub struct Room {
    runs: Arc<Semaphore>,
    settings: Arc<Semaphore>,
    replays: Arc<Semaphore>,
    folders: Arc<Semaphore>,
    folder_items: Arc<Semaphore>,
    folder_changes: Arc<Semaphore>,
    traces: Arc<Semaphore>,
    patterns: Arc<Semaphore>,
    answers: Arc<Semaphore>,
    lists: Arc<Semaphore>,
    /// Those whose trace is on its way. The game sends one after the other.
    senders: Turns,
    /// Those who have a list of analyzed runs or wait for one.
    readers: Turns,
}

/// Lets each account do something once at a time.
#[derive(Default)]
struct Turns(Mutex<HashMap<String, Weak<Semaphore>>>);

/// Room that is taken until this is dropped.
#[derive(Debug)]
pub struct Place(#[allow(dead_code, reason = "only dropping it matters")] OwnedSemaphorePermit);

/// The place of a list of analyzed runs, together with the turn of the account that reads it.
#[derive(Debug)]
pub struct ListPlace {
    _place: Place,
    _turn: Place,
}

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
            folders: room(FOLDERS),
            folder_items: Arc::new(Semaphore::new(FOLDER_ITEMS)),
            folder_changes: Arc::new(Semaphore::new(FOLDER_CHANGES_AT_ONCE)),
            traces: room(TRACES),
            patterns: room(PATTERNS),
            answers: Arc::new(Semaphore::new(ANSWERS_AT_ONCE)),
            lists: Arc::new(Semaphore::new(LISTS_AT_ONCE)),
            senders: Turns::default(),
            readers: Turns::default(),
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

impl Turns {
    async fn take(&self, account_id: &str) -> Result<Place> {
        take(&self.of(account_id), 1).await
    }

    fn of(&self, account_id: &str) -> Arc<Semaphore> {
        let mut accounts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(turns) = accounts.get(account_id).and_then(Weak::upgrade) {
            return turns;
        }
        accounts.retain(|_, turns| turns.strong_count() > 0);
        let turns = Arc::new(Semaphore::new(1));
        accounts.insert(account_id.to_owned(), Arc::downgrade(&turns));
        turns
    }
}

impl Room {
    /// Waits until there is room for a body, and only then reads it. The place has to be kept for as long as anything of the body is.
    pub async fn receive(&self, kind: Kind, request: Request) -> Result<(Bytes, Place)> {
        let (room, max) = match kind {
            Kind::Run => (&self.runs, body::SCORE),
            Kind::Setting => (&self.settings, body::SETTING),
            Kind::Replay => (&self.replays, body::REPLAY),
            Kind::Folder => (&self.folders, body::FOLDER),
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
        let _turn = self.senders.take(account_id).await?;
        self.receive(Kind::Trace, request).await
    }

    /// Waits until a large answer may be read from the database.
    pub async fn answer(&self) -> Result<Place> {
        take(&self.answers, 1).await
    }

    /// Waits until a folder with so many charts may be read from the database.
    pub async fn folder(&self, items: i32) -> Result<Place> {
        let items = usize::try_from(items).unwrap_or_default().clamp(1, FOLDER_ITEMS);
        take(&self.folder_items, u32::try_from(items).unwrap_or(u32::MAX)).await
    }

    /// Waits until a folder may be changed. The place comes before the connection to the database.
    pub async fn folder_change(&self) -> Result<Place> {
        take(&self.folder_changes, 1).await
    }

    /// Waits until a list of analyzed runs may be read from the database. An account has one at a time, so that it leaves the other places
    /// to everybody else.
    #[allow(dead_code, reason = "bundles S11 and S12 use this")]
    pub async fn plays(&self, account_id: &str) -> Result<ListPlace> {
        let turn = self.readers.take(account_id).await?;
        Ok(ListPlace {
            _place: take(&self.lists, 1).await?,
            _turn: turn,
        })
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
            (Kind::Folder, body::FOLDER, FOLDERS),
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
        assert_eq!(room.senders.0.lock().unwrap().len(), 1);
        assert_eq!(room.traces.available_permits(), TRACES / KIB);
    }

    #[tokio::test(start_paused = true)]
    async fn gives_an_account_one_list_of_runs_at_a_time() {
        let room = Room::default();
        let first = room.plays("reader").await.unwrap();
        assert_eq!(room.plays("reader").await.unwrap_err().code(), Code::ServiceUnavailable);
        let mut others = Vec::new();
        for number in 1..LISTS_AT_ONCE {
            others.push(room.plays(&format!("other-{number}")).await.unwrap());
        }
        assert_eq!(room.plays("late").await.unwrap_err().code(), Code::ServiceUnavailable);
        drop(first);
        room.plays("reader").await.unwrap();
        drop(others);
        assert_eq!(room.lists.available_permits(), LISTS_AT_ONCE);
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

    #[tokio::test(start_paused = true)]
    async fn takes_as_much_room_as_a_folder_has_charts() {
        let room = Room::default();
        let mut large = Vec::new();
        for _ in 0..FOLDER_ITEMS / 2000 {
            large.push(room.folder(2000).await.unwrap());
        }
        assert_eq!(room.folder(0).await.unwrap_err().code(), Code::ServiceUnavailable);
        large.pop();
        room.folder(-1).await.unwrap();
        room.folder(2000).await.unwrap();
        large.clear();
        // One that is larger than all of the room still gets it.
        room.folder(i32::MAX).await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn changes_few_folders_at_once() {
        let room = Room::default();
        let mut places = Vec::new();
        for _ in 0..FOLDER_CHANGES_AT_ONCE {
            places.push(room.folder_change().await.unwrap());
        }
        assert_eq!(room.folder_change().await.unwrap_err().code(), Code::ServiceUnavailable);
        places.pop();
        room.folder_change().await.unwrap();
    }
}
