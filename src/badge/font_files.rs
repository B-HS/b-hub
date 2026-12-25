use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

use axum::body::Bytes;
use sha2::{Digest, Sha256};
use tokio::task::spawn_blocking;
use uuid::Uuid;

const MAX_BYTES: u64 = 256 * 1024 * 1024;
/// Files with other extensions do not belong to this server and are left alone.
const FONT: &str = "font";
const UNFINISHED: &str = "part";

/// Keeps downloaded fonts in a directory, so that they are still there after a restart.
/// When they take too much space, those that were not used for the longest time are deleted.
#[derive(Clone)]
pub struct FontFiles {
    /// Nothing is kept without one.
    directory: Option<Arc<Path>>,
    max_bytes: u64,
}

/// Names come from requests, so they never become part of a path.
fn file_name(name: &str, weight: u16) -> String {
    let digest = Sha256::digest(format!("{name}:{weight}"));
    format!("{}.{FONT}", hex::encode(digest))
}

impl FontFiles {
    pub fn new(directory: Option<PathBuf>) -> Self {
        Self {
            directory: directory.map(Arc::from),
            max_bytes: MAX_BYTES,
        }
    }

    pub async fn read(&self, name: &str, weight: u16) -> Option<Bytes> {
        let path = self.directory.as_ref()?.join(file_name(name, weight));
        let read = move || {
            let content = fs::read(&path)?;
            // Only the order in which files are deleted depends on this.
            File::open(path).and_then(|file| file.set_modified(SystemTime::now())).ok();
            Ok::<_, io::Error>(content)
        };
        match spawn_blocking(read).await.ok()? {
            Ok(content) => Some(content.into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => {
                tracing::warn!(%error, "a stored font could not be read");
                None
            }
        }
    }

    /// Stores a font. Badges can be drawn without this, so failures are only logged.
    pub async fn write(&self, name: &str, weight: u16, content: Bytes) {
        let Some(directory) = self.directory.clone() else {
            return;
        };
        let (name, max_bytes) = (file_name(name, weight), self.max_bytes);
        let write = move || {
            fs::create_dir_all(&directory)?;
            let unfinished = directory.join(format!("{}.{UNFINISHED}", Uuid::new_v4()));
            fs::write(&unfinished, content)?;
            fs::rename(unfinished, directory.join(name))?;
            make_room(&directory, max_bytes)
        };
        if let Ok(Err(error)) = spawn_blocking(write).await {
            tracing::warn!(%error, "a font could not be stored");
        }
    }
}

/// Deletes the files that were used the longest time ago until the others fit.
fn make_room(directory: &Path, max_bytes: u64) -> io::Result<()> {
    let mut files = Vec::new();
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path
            .extension()
            .is_some_and(|extension| extension == FONT || extension == UNFINISHED)
        {
            let metadata = path.metadata()?;
            files.push((metadata.modified()?, metadata.len(), path));
        }
    }
    files.sort_unstable_by(|(a, ..), (b, ..)| b.cmp(a));
    let mut total = 0;
    for (_, size, path) in files {
        total += size;
        if total > max_bytes {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use std::{env, time::Duration};

    use super::*;

    /// A directory of its own for a test, deleted at the end.
    pub struct TestDirectory(pub PathBuf);

    impl TestDirectory {
        pub fn new() -> Self {
            let directory = env::temp_dir().join(format!("hub-{}", Uuid::new_v4()));
            fs::create_dir(&directory).unwrap();
            Self(directory)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn content(size: usize) -> Bytes {
        vec![1; size].into()
    }

    #[tokio::test]
    async fn finds_what_was_stored() {
        let directory = TestDirectory::new();
        let files = FontFiles::new(Some(directory.0.join("new")));
        assert!(files.read("Lobster", 400).await.is_none());
        files.write("Lobster", 400, content(9)).await;
        assert_eq!(files.read("Lobster", 400).await, Some(content(9)));
        assert!(files.read("Lobster", 700).await.is_none());
    }

    #[test]
    fn keeps_names_out_of_paths() {
        assert!(!file_name("../../etc/passwd", 400).contains(['/', '\\']));
    }

    #[tokio::test]
    async fn deletes_what_was_not_used_for_the_longest_time() {
        let directory = TestDirectory::new();
        let foreign = directory.0.join("notes.txt");
        fs::write(&foreign, [1; 100]).unwrap();
        let files = FontFiles {
            directory: Some(directory.0.as_path().into()),
            max_bytes: 25,
        };
        for (hours, name) in [(3, "a"), (2, "b")] {
            files.write(name, 400, content(10)).await;
            let file = File::open(directory.0.join(file_name(name, 400))).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_hours(hours)).unwrap();
        }
        assert!(files.read("a", 400).await.is_some());
        files.write("c", 400, content(10)).await;
        assert!(files.read("b", 400).await.is_none());
        assert!(files.read("a", 400).await.is_some() && files.read("c", 400).await.is_some());
        assert!(foreign.exists());
    }
}
