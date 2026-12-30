//! Brings files that applications have stored on their own into the one list, and gives public pictures the address that new ones have.
//!
//! Nothing is deleted here. A picture is copied within object storage, so its former address stays open and nothing goes through this
//! server. Administrators start this, as often as they like, and each time it goes on where it ended.

use std::{collections::HashMap, sync::LazyLock, time::Duration};

use axum::extract::FromRef;
use futures_util::{StreamExt, TryStreamExt, stream};
use regex::Regex;
use serde::Serialize;
use sqlx::{MySqlPool, QueryBuilder};
use tokio::time::Instant;

use crate::{
    AppState,
    background::Background,
    drive::public_key_for,
    error::{AppError, Result},
    storage::Storage,
};

/// The proxy gives up on an answer after a minute.
const PATIENCE: Duration = Duration::from_secs(40);
const BATCH: u32 = 100;
const CONCURRENT_COPIES: usize = 4;
const KEYS_AT_ONCE: usize = 500;

/// Texts that may show files, in the order in which they are listed.
const TEXTS: [(Place, &str); 5] = [
    (
        Place::Post,
        "SELECT id, title, text FROM (SELECT CAST(postId AS CHAR) AS id, postId AS number, title, description AS text FROM posts) AS found",
    ),
    (
        Place::PostDraft,
        "SELECT id, title, text FROM (SELECT CAST(post_id AS CHAR) AS id, post_id AS number, title, description AS text FROM post_drafts) AS found",
    ),
    (
        Place::Message,
        "SELECT id, title, text FROM (SELECT id, 0 AS number, NULL AS title, body AS text FROM messages) AS found",
    ),
    (
        Place::Comment,
        "SELECT id, title, text FROM (SELECT CAST(comments.commentId AS CHAR) AS id, comments.commentId AS number, posts.title,
                                             comments.comment AS text
                                      FROM comments JOIN posts ON posts.postId = comments.postId) AS found",
    ),
    (
        Place::Profile,
        "SELECT id, title, text FROM (SELECT id, 0 AS number, NULL AS title, image AS text FROM user WHERE image IS NOT NULL) AS found",
    ),
];

/// Where a key is known, with the key that the file has now. Pictures that have moved come last, because they count.
const KNOWN_KEYS: [&str; 4] = [
    "SELECT s3_key, s3_key FROM cloud_assets WHERE is_public = TRUE AND s3_key IN (",
    "SELECT r2_key, r2_key FROM mail_uploads WHERE is_inline = TRUE AND r2_key IN (",
    "SELECT r2_key, r2_key FROM image_assets WHERE r2_key IN (",
    "SELECT former_key, r2_key FROM image_assets WHERE former_key IN (",
];

/// Lists what is in the tables of the applications, but not in the list. Pictures without a sender count as those of the first
/// administrator, because a file has to belong to somebody.
const LISTINGS: [&str; 3] = [
    "INSERT IGNORE INTO cloud_assets (user_id, s3_key, original_name, mime_type, size_bytes, file_hash, upload_status, storage_tiers,
                                      purpose, is_public, created_at, updated_at)
     SELECT COALESCE(image.uploaded_by, administrator.id), image.r2_key, SUBSTRING_INDEX(image.r2_key, '/', -1), image.mime_type,
            image.size_bytes, CONCAT('blog_', UUID()), 'ready', 'L1', 'blog', TRUE, image.created_at, image.updated_at
     FROM image_assets AS image
     LEFT JOIN (SELECT id FROM user WHERE FIND_IN_SET('admin', role) ORDER BY created_at, id LIMIT 1) AS administrator ON TRUE
     WHERE COALESCE(image.uploaded_by, administrator.id) IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM cloud_assets WHERE cloud_assets.s3_key = image.r2_key)",
    "INSERT IGNORE INTO cloud_assets (user_id, s3_key, original_name, mime_type, size_bytes, file_hash, upload_status, storage_tiers,
                                      purpose, is_public, created_at, updated_at)
     SELECT user_id, r2_key, filename, mime_type, size_bytes, CONCAT('mail_', UUID()), 'ready', 'L1', 'mail', is_inline, created_at, created_at
     FROM mail_uploads AS upload
     WHERE NOT EXISTS (SELECT 1 FROM cloud_assets WHERE cloud_assets.s3_key = upload.r2_key)",
    "INSERT IGNORE INTO cloud_assets (user_id, s3_key, original_name, mime_type, size_bytes, file_hash, upload_status, storage_tiers,
                                      purpose, is_public, created_at, updated_at)
     SELECT user_id, r2_key, filename, mime_type, size_bytes, CONCAT('ai_', UUID()), 'ready', 'L1', 'ai', FALSE, created_at, created_at
     FROM ai_attachments AS attachment
     WHERE NOT EXISTS (SELECT 1 FROM cloud_assets WHERE cloud_assets.s3_key = attachment.r2_key)",
];

#[derive(Clone)]
pub struct FileMove {
    database: MySqlPool,
    storage: Storage,
    background: Background,
}

/// How far this has come.
#[derive(Debug, Default, Serialize)]
pub struct Progress {
    /// How many files were added to the list.
    listed: u64,
    moved: usize,
    /// Pictures that object storage does not have although they are recorded.
    missing: Vec<String>,
    /// Pictures that still have only their former address. Those that are missing are among them.
    left: i64,
}

/// Where somebody has written an address.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
enum Place {
    Post,
    /// Changes of a post that nobody but its writers sees yet.
    PostDraft,
    /// What the log says.
    Message,
    Comment,
    /// The picture of a user.
    Profile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum State {
    /// The file is at a new address as well.
    Moved,
    /// The same file opens at the new domain, and nothing else is different.
    Renamed,
    /// Nothing is known about such a file, so there is no new address.
    Unknown,
}

/// An address in a text that has to be written anew.
#[derive(Debug, Serialize)]
pub struct WrittenAddress {
    place: Place,
    /// The number of the post for posts and drafts, and the id of the thing itself for others.
    id: String,
    /// The title of a post, or the post that a comment is about.
    title: Option<String>,
    table: &'static str,
    column: &'static str,
    old: String,
    new: Option<String>,
    state: State,
}

struct Written {
    place: Place,
    id: String,
    title: Option<String>,
    text: String,
}

struct Picture {
    id: String,
    r2_key: String,
    mime_type: String,
}

impl Place {
    const fn column(self) -> (&'static str, &'static str) {
        match self {
            Self::Post => ("posts", "description"),
            Self::PostDraft => ("post_drafts", "description"),
            Self::Message => ("messages", "body"),
            Self::Comment => ("comments", "comment"),
            Self::Profile => ("user", "image"),
        }
    }
}

/// Finds addresses in a text, whatever it is written in. Each is there once, however often the text has it.
fn addresses(text: &str) -> Vec<&str> {
    static ADDRESS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"https?://[^\s"'<>()\[\]\\`|]+"#).expect("the pattern is valid"));
    let mut found: Vec<_> = ADDRESS
        .find_iter(text)
        .map(|found| found.as_str().trim_end_matches(['.', ',', ';', ':', '!', '*', '_']))
        .collect();
    found.sort_unstable();
    found.dedup();
    found
}

impl FromRef<AppState> for FileMove {
    fn from_ref(state: &AppState) -> Self {
        Self {
            database: state.database.clone(),
            storage: state.storage.clone(),
            background: state.background.clone(),
        }
    }
}

impl FileMove {
    pub async fn run(&self) -> Result<Progress> {
        let deadline = Instant::now() + PATIENCE;
        let mut progress = Progress::default();
        for listing in LISTINGS {
            progress.listed += sqlx::query(listing).execute(&self.database).await?.rows_affected();
        }
        let mut after = String::new();
        while Instant::now() < deadline {
            let pictures = self.pictures_to_move(&after).await?;
            let Some(last) = pictures.last() else { break };
            after.clone_from(&last.id);
            let moves: Vec<_> = stream::iter(pictures)
                .map(async |picture| {
                    let (this, id) = (self.clone(), picture.id.clone());
                    let moving = async move { this.move_picture(&picture).await };
                    let is_moved = self.background.complete("moving a picture", moving).await?;
                    Ok::<_, AppError>((id, is_moved))
                })
                .buffer_unordered(CONCURRENT_COPIES)
                .try_collect()
                .await?;
            for (id, is_moved) in moves {
                if is_moved {
                    progress.moved += 1;
                } else {
                    progress.missing.push(id);
                }
            }
        }
        let left = "SELECT COUNT(*) FROM image_assets WHERE former_key IS NULL AND r2_key NOT LIKE 'files/%'";
        progress.left = sqlx::query_scalar(left).fetch_one(&self.database).await?;
        Ok(progress)
    }

    async fn pictures_to_move(&self, after: &str) -> sqlx::Result<Vec<Picture>> {
        sqlx::query_as!(
            Picture,
            "SELECT id, r2_key, mime_type FROM image_assets
             WHERE former_key IS NULL AND r2_key NOT LIKE 'files/%' AND id > ? ORDER BY id LIMIT ?",
            after,
            BATCH
        )
        .fetch_all(&self.database)
        .await
    }

    /// Copies a picture to where new ones go. Returns `false` when object storage does not have it.
    async fn move_picture(&self, picture: &Picture) -> Result<bool> {
        // The same picture gets the same key again when something fails halfway, so no copy is left behind.
        let key = public_key_for(&picture.id, &picture.r2_key);
        if !self.storage.copy(&picture.r2_key, &key, &picture.mime_type).await? {
            tracing::warn!(id = picture.id, "a picture was missing in object storage");
            return Ok(false);
        }
        let mut transaction = self.database.begin().await?;
        let moved = sqlx::query!(
            "UPDATE image_assets SET former_key = r2_key, r2_key = ? WHERE id = ? AND r2_key = ?",
            key,
            picture.id,
            picture.r2_key
        )
        .execute(&mut *transaction)
        .await?;
        if moved.rows_affected() == 0 {
            transaction.rollback().await?;
            // Somebody has deleted the picture meanwhile, or another request has moved it to the same key.
            let is_there = sqlx::query_scalar!(
                r#"SELECT EXISTS (SELECT 1 FROM image_assets WHERE id = ?) AS "is_there: bool""#,
                picture.id
            );
            if !is_there.fetch_one(&self.database).await? {
                self.storage.delete_quietly(&key).await;
            }
            return Ok(true);
        }
        sqlx::query!(
            "UPDATE cloud_assets SET s3_key = ? WHERE s3_key = ? AND purpose = 'blog'",
            key,
            picture.r2_key
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(true)
    }

    /// Finds the addresses of files in posts, drafts, messages, comments and profiles that are not what they would be today. Memos and
    /// mails are left out, because nobody but their owners may look into them.
    pub async fn written_addresses(&self) -> Result<Vec<WrittenAddress>> {
        let mut found = Vec::new();
        for written in self.texts().await? {
            for address in addresses(&written.text) {
                if let Some(key) = self.storage.key_of(address) {
                    found.push((written.place, written.id.clone(), written.title.clone(), address.to_owned(), key));
                }
            }
        }
        let mut keys: Vec<_> = found.iter().map(|(.., key)| key.clone()).collect();
        keys.sort_unstable();
        keys.dedup();
        let current = self.current_keys(&keys).await?;
        let addresses = found.into_iter().filter_map(|(place, id, title, old, key)| {
            let (new, state) = match current.get(&key) {
                Some(now) => (
                    Some(self.storage.public_url(now)),
                    if *now == key { State::Renamed } else { State::Moved },
                ),
                None => (None, State::Unknown),
            };
            // Nothing is to do about one that is as it should be.
            if new.as_ref() == Some(&old) {
                return None;
            }
            let (table, column) = place.column();
            Some(WrittenAddress {
                place,
                id,
                title,
                table,
                column,
                old,
                new,
                state,
            })
        });
        Ok(addresses.collect())
    }

    /// Loads only texts that have the address of a file.
    async fn texts(&self) -> sqlx::Result<Vec<Written>> {
        let mut texts = Vec::new();
        for (place, query) in TEXTS {
            let mut rows = QueryBuilder::new(query);
            for (index, host) in self.storage.public_hosts().enumerate() {
                rows.push(if index == 0 { " WHERE " } else { " OR " });
                rows.push("INSTR(text, ").push_bind(host).push(") > 0");
            }
            rows.push(" ORDER BY number, id");
            let rows: Vec<(String, Option<String>, String)> = rows.build_query_as().fetch_all(&self.database).await?;
            texts.extend(rows.into_iter().map(|(id, title, text)| Written { place, id, title, text }));
        }
        Ok(texts)
    }

    /// Finds under which key each file is now. Those that nobody knows are left out.
    async fn current_keys(&self, keys: &[String]) -> sqlx::Result<HashMap<String, String>> {
        let mut current = HashMap::new();
        for keys in keys.chunks(KEYS_AT_ONCE) {
            for query in KNOWN_KEYS {
                let mut query = QueryBuilder::new(query);
                let mut list = query.separated(", ");
                for key in keys {
                    list.push_bind(key);
                }
                query.push(")");
                let rows: Vec<(String, String)> = query.build_query_as().fetch_all(&self.database).await?;
                current.extend(rows);
            }
        }
        Ok(current)
    }
}

#[cfg(test)]
mod tests {
    use axum::{body::Bytes, http::Method};
    use serde_json::json;
    use sqlx::{query, query_as, raw_sql};

    use super::*;
    use crate::{
        iidx::testing::FakeStorage,
        testing::{Actor, TestServer},
    };

    #[test]
    fn finds_addresses_in_every_kind_of_text() {
        let text =
            "![a](https://a.test/1.webp) <img src=\"https://a.test/2.webp\"> https://a.test/3.webp. [b](https://a.test/1.webp \"b\")";
        assert_eq!(
            addresses(text),
            ["https://a.test/1.webp", "https://a.test/2.webp", "https://a.test/3.webp"]
        );
        assert_eq!(addresses(r"![](https://a.test/%EA%B0%80.webp)"), ["https://a.test/%EA%B0%80.webp"]);
        assert_eq!(addresses("a.test/1.webp"), [] as [&str; 0]);
    }

    const FORMER: &str = "https://blogimg.gumyo.net";
    const LISTED: &str = "/api/drive/admin/files";

    fn count(answer: &serde_json::Value) -> usize {
        answer["data"].as_array().map_or(0, Vec::len)
    }

    /// Makes files as they were before: two pictures under the keys of their time, one that is no longer stored, and those of the mail and the AI.
    async fn put_former_files(database: &MySqlPool, storage: &FakeStorage) -> [String; 3] {
        raw_sql(
            "DELETE FROM message_images; DELETE FROM image_assets; DELETE FROM mail_uploads; DELETE FROM ai_attachments;
             DELETE FROM cloud_assets; UPDATE posts SET description = ''; UPDATE post_drafts SET description = '';",
        )
        .execute(database)
        .await
        .unwrap();
        let [first, second, gone] = [1, 2, 3].map(|number| format!("1111111{number}-1111-4111-8111-111111111111"));
        for (id, key, owner) in [
            (&first, format!("{first}.webp"), Some("test-user-editor")),
            (&second, format!("blog/{second}.webp"), None),
            (&gone, "old/사라진 것.webp".to_owned(), None),
        ] {
            query(
                "INSERT INTO image_assets (id, r2_key, bucket, mime_type, size_bytes, width, height, uploaded_by, created_at, updated_at)
                 VALUES (?, ?, 'pictures', 'image/webp', 5, 40, 20, ?, NOW(), NOW())",
            )
            .bind(id)
            .bind(&key)
            .bind(owner)
            .execute(database)
            .await
            .unwrap();
            if id != &gone {
                storage.put(&key, "image/webp", id.clone());
            }
        }
        raw_sql(
            "INSERT INTO mail_uploads (user_id, filename, mime_type, size_bytes, r2_key, is_inline) VALUES
                 ('compare-user-normal', '도장.png', 'image/png', 3, 'mail/uploads/a/b/stamp.png', TRUE),
                 ('compare-user-normal', '계약.pdf', 'application/pdf', 3, 'mail/uploads/a/b/contract.pdf', FALSE);
             INSERT INTO ai_attachments (user_id, filename, mime_type, size_bytes, r2_key) VALUES
                 ('compare-user-normal', 'a.png', 'image/png', 3, 'ai/attachments/a/b/a.png')",
        )
        .execute(database)
        .await
        .unwrap();
        [first, second, gone]
    }

    #[tokio::test]
    async fn moves_pictures_and_tells_what_shows_them() {
        let storage = FakeStorage::default();
        let config = storage.start().await;
        let server = TestServer::start_configured("file_move", |hub| {
            hub.storage = Some(config);
            hub.storage_public_url = "https://files.example.test".to_owned();
        })
        .await;
        let database = &server.state.database;
        let [first, second, gone] = put_former_files(database, &storage).await;
        let text = format!(
            "![]({FORMER}/{first}.webp) <img src=\"{FORMER}/blog/{second}.webp\"> ![]({FORMER}/mail/uploads/a/b/stamp.png)
             ![]({FORMER}/nothing.webp) ![](https://files.example.test/{first}.webp) ![](https://elsewhere.example.test/{first}.webp)
             {FORMER}/mail/uploads/a/b/contract.pdf"
        );
        query("INSERT INTO posts (postId, title, description, created_at, updated_at) VALUES (900, '글', ?, NOW(), NOW())")
            .bind(&text)
            .execute(database)
            .await
            .unwrap();

        assert_eq!(
            server.request(Method::POST, Actor::Editor, &format!("{LISTED}/move")).await.status,
            403
        );
        let progress = async || server.request(Method::POST, Actor::Admin, &format!("{LISTED}/move")).await.body["data"].clone();
        assert_eq!(progress().await, json!({ "listed": 6, "moved": 2, "missing": [gone], "left": 1 }));
        assert_eq!(progress().await, json!({ "listed": 0, "moved": 0, "missing": [gone], "left": 1 }));

        // The former places stay as they were.
        let stored: Vec<_> = storage.stored().into_iter().map(|(key, _, content)| (key, content)).collect();
        let copy = |key: String, id: &str| (key, Bytes::from(id.to_owned()));
        let mut expected = vec![
            copy(format!("{first}.webp"), &first),
            copy(format!("blog/{second}.webp"), &second),
            copy(format!("files/{first}.webp"), &first),
            copy(format!("files/{second}.webp"), &second),
        ];
        expected.sort();
        assert_eq!(stored, expected);
        let listed: Vec<(String, String, bool)> = query_as("SELECT s3_key, purpose, is_public FROM cloud_assets ORDER BY s3_key")
            .fetch_all(database)
            .await
            .unwrap();
        let entry = |key: &str, purpose: &str, is_public| (key.to_owned(), purpose.to_owned(), is_public);
        assert_eq!(
            listed,
            [
                entry("ai/attachments/a/b/a.png", "ai", false),
                entry(&format!("files/{first}.webp"), "blog", true),
                entry(&format!("files/{second}.webp"), "blog", true),
                entry("mail/uploads/a/b/contract.pdf", "mail", false),
                entry("mail/uploads/a/b/stamp.png", "mail", true),
                entry("old/사라진 것.webp", "blog", true),
            ]
        );

        let answer = server.get(Actor::Admin, &format!("{LISTED}/addresses")).await;
        let found = answer.body["data"]["addresses"].as_array().unwrap();
        let address = |old: String, new: Option<String>, state: &str| {
            json!({ "place": "post", "id": "900", "title": "글", "table": "posts", "column": "description",
                    "old": old, "new": new, "state": state })
        };
        let new = |key: String| Some(format!("https://files.example.test/{key}"));
        let expected = [
            address(format!("{FORMER}/{first}.webp"), new(format!("files/{first}.webp")), "moved"),
            address(format!("{FORMER}/blog/{second}.webp"), new(format!("files/{second}.webp")), "moved"),
            address(format!("{FORMER}/mail/uploads/a/b/contract.pdf"), None, "unknown"),
            address(
                format!("{FORMER}/mail/uploads/a/b/stamp.png"),
                new("mail/uploads/a/b/stamp.png".to_owned()),
                "renamed",
            ),
            address(format!("{FORMER}/nothing.webp"), None, "unknown"),
            address(
                format!("https://files.example.test/{first}.webp"),
                new(format!("files/{first}.webp")),
                "moved",
            ),
        ];
        assert_eq!(found.len(), expected.len(), "{found:?}");
        for address in expected {
            assert!(found.contains(&address), "{address} is not in {found:?}");
        }

        // Posts that have the former address still reserve room for the picture, and still count as using it.
        let admin = server.get(Actor::Admin, "/api/blog/admin/images?usage=post").await;
        assert_eq!(count(&admin.body), 2, "{}", admin.body);
        // The console shows the files of the drive unless it asks for those of another application.
        for (query, listed) in [("", 0), ("?purpose=blog", 3)] {
            let files = server.get(Actor::Admin, &format!("/api/drive/admin/assets{query}")).await;
            assert_eq!(count(&files.body), listed, "{}", files.body);
        }
        let post = server.get(Actor::Admin, "/api/blog/admin/posts/900").await;
        let sized = post.body["data"]["post"]["images"].as_array().unwrap().len();
        assert_eq!(sized, 3, "{}", post.body);
        let removed = server
            .delete(Actor::Admin, &format!("/api/blog/admin/images/{first}?force=true"))
            .await;
        assert_eq!(removed.status, 200, "{}", removed.body);
        assert_eq!(storage.stored().len(), 2);
        server.stop().await;
    }
}
