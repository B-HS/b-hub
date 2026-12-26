//! Files that are on their way through this server. They wait on the disk, because they can be larger than its memory.

use std::{
    fs::{DirBuilder, File, OpenOptions},
    io::{self, Write as _},
    mem,
    os::unix::fs::{DirBuilderExt, FileExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use axum::body::Bytes;
use futures_util::{Stream, stream};
use moka::sync::Cache;
use nix::sys::statvfs::statvfs;
use sha2::{Digest, Sha256};
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore},
    task::spawn_blocking,
    time::{Instant, sleep, sleep_until, timeout},
};
use uuid::Uuid;

use crate::error::{AppError, Result};

const KIB: usize = 1024;
const MIB: u64 = 1024 * 1024;
/// How much of a file is written at once. Every file that arrives keeps so much in memory.
const WRITTEN_AT_ONCE: usize = 512 * KIB;
/// How much of a file is read at once.
const READ_AT_ONCE: usize = 256 * KIB;
/// After so much, what was written has to be on the disk. The system would keep all of it in the memory of the container otherwise.
const UNSYNCED_BYTES: u64 = 32 * MIB;
/// How much of the disk stays free for everything else.
const SPARE_BYTES: u64 = 1024 * MIB;
/// How often a file that waits for the disk looks whether there is room.
const ROOM_CHECK: Duration = Duration::from_millis(500);
/// When whoever was sent away may ask again.
const RETRY_AFTER: Duration = Duration::from_secs(30);
/// How long somebody who takes a file may take nothing of it.
const SILENCE: Duration = Duration::from_mins(5);
const MAX_TRACKED_CLIENTS: u64 = 10_000;
const FOLDER_MODE: u32 = 0o700;
const FILE_MODE: u32 = 0o600;

/// Which files wait for each other. Only `Files` count against the size of the spool. The others are few and small, and do not wait for
/// files that take hours.
#[derive(Clone, Copy, Debug)]
pub enum Queue {
    Files,
    Pictures,
    /// Whatever is so small that anybody may send it.
    Small,
}

impl Queue {
    /// How long a file waits for its turn. Nothing of it is read meanwhile.
    const fn patience(self) -> Duration {
        Duration::from_secs(match self {
            _ if cfg!(test) => 2,
            // An editor sends all pictures of a post at once, so the last ones wait until the others have come over the same line.
            // The proxy has to wait longer than this.
            Self::Pictures => 240,
            Self::Files | Self::Small => 60,
        })
    }
}

/// Room on the disk for files that arrive or are passed on.
#[derive(Clone)]
pub struct Spool {
    folder: Arc<Path>,
    size: u64,
    disk: Arc<Semaphore>,
    files: Turns,
    pictures: Turns,
    small: Turns,
    /// What was promised to files that have not arrived yet.
    expected: Arc<AtomicU64>,
}

/// How many files may be here at once, all together and of one client.
#[derive(Clone)]
struct Turns {
    all: Arc<Semaphore>,
    clients: Cache<String, Arc<Semaphore>>,
    of_client: usize,
}

/// Room for one file, until it is dropped.
pub struct Place {
    spool: Spool,
    size: u64,
    unwritten: u64,
    _turn: [OwnedSemaphorePermit; 2],
    _room: Option<OwnedSemaphorePermit>,
}

/// A file that is arriving.
pub struct Incoming {
    writer: Option<Writer>,
    buffer: Vec<u8>,
    size: u64,
    place: Place,
}

struct Writer {
    file: File,
    hash: Sha256,
    unsynced: u64,
}

/// A file that has arrived. It has no name in its folder, so the system deletes it as soon as nobody has it open, whatever becomes of
/// this server.
#[derive(Clone)]
pub struct SpooledFile(Arc<Stored>);

struct Stored {
    file: File,
    size: u64,
    hash: String,
    _place: Place,
}

/// When something of a file was taken last.
#[derive(Clone)]
pub struct Progress(Arc<Mutex<Instant>>);

impl Turns {
    fn new(all: usize, of_client: usize) -> Self {
        Self {
            all: Arc::new(Semaphore::new(all)),
            clients: Cache::builder()
                .max_capacity(MAX_TRACKED_CLIENTS)
                .time_to_idle(Duration::from_hours(1))
                .build(),
            of_client,
        }
    }

    /// Waits for the client first, so that a file that waits for it does not hold what others need.
    async fn take(&self, client: &str) -> [OwnedSemaphorePermit; 2] {
        let own = self.clients.get_with_by_ref(client, || Arc::new(Semaphore::new(self.of_client)));
        [acquire(own).await, acquire(self.all.clone()).await]
    }
}

async fn acquire(turns: Arc<Semaphore>) -> OwnedSemaphorePermit {
    turns.acquire_owned().await.expect("nothing closes this")
}

impl Spool {
    /// Uses up to so many bytes in a folder, which is made when it is needed.
    pub fn new(folder: PathBuf, size: u64) -> Self {
        let blocks = usize::try_from(size / MIB).unwrap_or(usize::MAX).min(Semaphore::MAX_PERMITS);
        Self {
            folder: folder.into(),
            size: blocks as u64 * MIB,
            disk: Arc::new(Semaphore::new(blocks)),
            files: Turns::new(8, 6),
            pictures: Turns::new(6, 4),
            small: Turns::new(64, 16),
            expected: Arc::default(),
        }
    }

    /// Waits for room for a file of up to this size. There is none while the disk is full or too many others are here.
    pub async fn take(&self, queue: Queue, client: &str, size: u64) -> Result<Place> {
        let turns = match queue {
            Queue::Files => &self.files,
            Queue::Pictures => &self.pictures,
            Queue::Small => &self.small,
        };
        let blocks = u32::try_from(size.div_ceil(MIB)).map_err(|_| AppError::PayloadTooLarge)?;
        if size > self.size {
            return Err(AppError::PayloadTooLarge);
        }
        let turn = async {
            let turn = turns.take(client).await;
            let room = match queue {
                Queue::Files => Some(self.room(blocks).await),
                Queue::Pictures | Queue::Small => None,
            };
            (turn, room)
        };
        let Ok((turn, room)) = timeout(queue.patience(), turn).await else {
            tracing::warn!(?queue, size, "there was no room for a file");
            return Err(AppError::ServiceUnavailable(RETRY_AFTER));
        };
        self.expected.fetch_add(size, Ordering::Relaxed);
        let place = Place {
            spool: self.clone(),
            size,
            unwritten: size,
            _turn: turn,
            _room: room,
        };
        let folder = self.folder.clone();
        let free = blocking(move || free_bytes(&folder)).await?;
        let needed = self.expected.load(Ordering::Relaxed).saturating_add(SPARE_BYTES);
        if free < needed {
            tracing::error!(free, needed, "the disk is too full for a file");
            return Err(AppError::ServiceUnavailable(RETRY_AFTER));
        }
        Ok(place)
    }

    /// Waits for room on the disk, but not in a queue. Whoever needs much would keep everybody waiting there who needs little.
    async fn room(&self, blocks: u32) -> OwnedSemaphorePermit {
        loop {
            if let Ok(room) = self.disk.clone().try_acquire_many_owned(blocks) {
                return room;
            }
            sleep(ROOM_CHECK).await;
        }
    }
}

/// Makes the folder if there is none, and tells how much may be written there.
fn free_bytes(folder: &Path) -> io::Result<u64> {
    DirBuilder::new().recursive(true).mode(FOLDER_MODE).create(folder)?;
    let status = statvfs(folder)?;
    // Their types depend on the system.
    #[allow(clippy::useless_conversion, reason = "they are smaller on some systems")]
    let (blocks, size) = (u64::from(status.blocks_available()), u64::from(status.fragment_size()));
    Ok(blocks.saturating_mul(size))
}

/// Creates a file that only this server can open, and takes its name away at once.
fn create(folder: &Path) -> io::Result<File> {
    let path = folder.join(Uuid::new_v4().to_string());
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(FILE_MODE)
        .open(&path)?;
    std::fs::remove_file(&path)?;
    Ok(file)
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> io::Result<T> + Send + 'static) -> io::Result<T> {
    spawn_blocking(work).await.map_err(io::Error::other)?
}

impl Drop for Place {
    fn drop(&mut self) {
        self.spool.expected.fetch_sub(self.unwritten, Ordering::Relaxed);
    }
}

impl Place {
    /// Begins to store a file here.
    pub async fn receive(self) -> Result<Incoming> {
        let folder = self.spool.folder.clone();
        let file = blocking(move || create(&folder)).await?;
        Ok(Incoming {
            writer: Some(Writer {
                file,
                hash: Sha256::new(),
                unsynced: 0,
            }),
            buffer: Vec::with_capacity(WRITTEN_AT_ONCE),
            size: 0,
            place: self,
        })
    }

    fn note_written(&mut self, bytes: u64) {
        let written = bytes.min(self.unwritten);
        self.unwritten -= written;
        self.spool.expected.fetch_sub(written, Ordering::Relaxed);
    }
}

impl Writer {
    fn write(&mut self, content: &[u8]) -> io::Result<()> {
        self.hash.update(content);
        self.file.write_all(content)?;
        self.unsynced += content.len() as u64;
        if self.unsynced >= UNSYNCED_BYTES {
            self.file.sync_data()?;
            self.unsynced = 0;
        }
        Ok(())
    }
}

impl Incoming {
    /// How much has arrived.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Adds the next part of the file, which must not become larger than its place.
    pub async fn write(&mut self, content: &[u8]) -> Result<()> {
        self.size += content.len() as u64;
        if self.size > self.place.size {
            return Err(AppError::PayloadTooLarge);
        }
        self.buffer.extend_from_slice(content);
        if self.buffer.len() >= WRITTEN_AT_ONCE {
            self.flush().await?;
        }
        Ok(())
    }

    async fn flush(&mut self) -> io::Result<()> {
        let broken = || io::Error::other("an earlier part of the file could not be written");
        let mut writer = self.writer.take().ok_or_else(broken)?;
        let mut buffer = mem::take(&mut self.buffer);
        let written = buffer.len() as u64;
        let write = move || {
            writer.write(&buffer)?;
            buffer.clear();
            Ok((writer, buffer))
        };
        let (writer, buffer) = blocking(write).await?;
        self.writer = Some(writer);
        self.buffer = buffer;
        self.place.note_written(written);
        Ok(())
    }

    /// Writes what is left, once the whole file has arrived.
    pub async fn finish(mut self) -> Result<SpooledFile> {
        self.flush().await?;
        let writer = self.writer.take().expect("everything was written");
        let mut place = self.place;
        let rest = place.unwritten;
        place.note_written(rest);
        Ok(SpooledFile(Arc::new(Stored {
            file: writer.file,
            size: self.size,
            hash: hex::encode(writer.hash.finalize()),
            _place: place,
        })))
    }
}

impl SpooledFile {
    pub fn size(&self) -> u64 {
        self.0.size
    }

    /// The SHA-256 of the content.
    pub fn hash(&self) -> &str {
        &self.0.hash
    }

    /// Reads the whole file. Only for small ones, and not on the threads that answer requests.
    pub fn read(&self) -> io::Result<Vec<u8>> {
        let mut content = vec![0; usize::try_from(self.0.size).map_err(io::Error::other)?];
        self.0.file.read_exact_at(&mut content, 0)?;
        Ok(content)
    }

    /// Hands out the content part by part, and tells how that goes. Every caller begins at the first byte.
    pub fn stream(&self) -> (impl Stream<Item = io::Result<Bytes>> + Send + 'static, Progress) {
        let progress = Progress(Arc::new(Mutex::new(Instant::now())));
        let (file, taken) = (self.clone(), progress.clone());
        let parts = stream::try_unfold(0, move |start| {
            let (file, taken) = (file.clone(), taken.clone());
            async move {
                taken.note();
                let left = usize::try_from(file.size() - start).unwrap_or(usize::MAX);
                if left == 0 {
                    return Ok(None);
                }
                let read = move || {
                    let mut content = vec![0; left.min(READ_AT_ONCE)];
                    file.0.file.read_exact_at(&mut content, start)?;
                    Ok(content)
                };
                let content = blocking(read).await?;
                let end = start + content.len() as u64;
                Ok(Some((Bytes::from(content), end)))
            }
        });
        (parts, progress)
    }
}

impl Progress {
    fn note(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
    }

    /// Ends when nothing was taken for too long. The answer to the last part has as much time.
    pub async fn stalled(&self) {
        loop {
            let deadline = *self.0.lock().unwrap_or_else(PoisonError::into_inner) + SILENCE;
            if deadline <= Instant::now() {
                return;
            }
            sleep_until(deadline).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use futures_util::{FutureExt, TryStreamExt};

    use super::*;

    const LARGEST: u64 = 4 * MIB;

    fn spool(name: &str) -> Spool {
        Spool::new(std::env::temp_dir().join(format!("hub-spool-{name}-{}", Uuid::new_v4())), LARGEST)
    }

    fn remove(spool: &Spool) {
        fs::remove_dir(&spool.folder).expect("nothing is left in the folder");
    }

    #[tokio::test]
    async fn keeps_a_file_that_has_no_name() {
        let spool = spool("content");
        let mut incoming = spool.take(Queue::Files, "a", LARGEST).await.unwrap().receive().await.unwrap();
        let content: Vec<u8> = (0..3_000_000_u32).map(|number| number.to_le_bytes()[0]).collect();
        for part in content.chunks(70_000) {
            incoming.write(part).await.unwrap();
        }
        assert_eq!(fs::read_dir(&spool.folder).unwrap().count(), 0);
        let file = incoming.finish().await.unwrap();
        assert_eq!((file.size(), spool.expected.load(Ordering::Relaxed)), (3_000_000, 0));
        assert_eq!(file.hash(), hex::encode(Sha256::digest(&content)));
        assert_eq!(file.read().unwrap(), content);
        for _ in 0..2 {
            let (parts, progress) = file.stream();
            let parts: Vec<_> = parts.try_collect().await.unwrap();
            assert_eq!(parts.concat(), content);
            assert!(progress.stalled().now_or_never().is_none());
        }
        remove(&spool);
    }

    #[tokio::test]
    async fn gives_the_room_back() {
        let spool = spool("room");
        assert!(matches!(
            spool.take(Queue::Files, "a", LARGEST + 1).await,
            Err(AppError::PayloadTooLarge)
        ));
        let place = spool.take(Queue::Files, "a", LARGEST).await.unwrap();
        assert_eq!(spool.expected.load(Ordering::Relaxed), LARGEST);
        assert!(matches!(
            spool.take(Queue::Files, "b", 1).await,
            Err(AppError::ServiceUnavailable(_))
        ));
        let mut incoming = place.receive().await.unwrap();
        incoming.write(&[0; 10]).await.unwrap();
        // As when the client goes away.
        drop(incoming);
        assert_eq!(spool.expected.load(Ordering::Relaxed), 0);
        spool.take(Queue::Files, "b", LARGEST).await.unwrap();
        remove(&spool);
    }

    #[tokio::test]
    async fn small_files_do_not_wait_for_large_ones() {
        let spool = spool("order");
        let most = spool.take(Queue::Files, "a", LARGEST - MIB).await.unwrap();
        let large = tokio::spawn({
            let spool = spool.clone();
            async move { spool.take(Queue::Files, "b", 2 * MIB).await }
        });
        while spool.files.all.available_permits() > 6 {
            tokio::task::yield_now().await;
        }
        let last = spool.take(Queue::Files, "c", MIB).await.unwrap();
        // There is no room left, which only concerns files.
        for queue in [Queue::Pictures, Queue::Small] {
            spool.take(queue, "c", MIB).await.unwrap();
        }
        drop((most, last));
        large.await.unwrap().unwrap();
        remove(&spool);
    }

    #[tokio::test]
    async fn refuses_more_than_was_announced() {
        let spool = spool("announced");
        let mut incoming = spool.take(Queue::Files, "a", 10).await.unwrap().receive().await.unwrap();
        incoming.write(&[0; 10]).await.unwrap();
        assert!(matches!(incoming.write(&[0]).await, Err(AppError::PayloadTooLarge)));
        remove(&spool);
    }

    #[tokio::test]
    async fn leaves_turns_to_other_clients() {
        let spool = spool("turns");
        let mut places = Vec::new();
        for _ in 0..spool.pictures.of_client {
            places.push(spool.take(Queue::Pictures, "a", 1).await.unwrap());
        }
        assert!(spool.pictures.take("a").now_or_never().is_none());
        assert!(spool.pictures.take("b").now_or_never().is_some());
        assert!(spool.files.take("a").now_or_never().is_some());
        drop(places);
        assert!(spool.pictures.take("a").now_or_never().is_some());
        remove(&spool);
    }

    #[tokio::test]
    async fn refuses_files_without_a_folder() {
        let spool = Spool::new("/dev/null/uploads".into(), LARGEST);
        assert!(matches!(spool.take(Queue::Files, "a", 1).await, Err(AppError::InternalError(_))));
    }

    #[tokio::test(start_paused = true)]
    async fn notices_that_nobody_takes_anything() {
        let progress = Progress(Arc::new(Mutex::new(Instant::now())));
        let begun = Instant::now();
        let noting = async {
            tokio::time::sleep(SILENCE / 2).await;
            progress.note();
        };
        tokio::join!(progress.stalled(), noting);
        assert_eq!(begun.elapsed(), SILENCE + SILENCE / 2);
    }
}
