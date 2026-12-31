//! Puts the files that come with new mails into the drive of whoever got them, one after the other and without anybody waiting for it.

use super::{
    Mail,
    attachment::{FALLBACK_MIME_TYPE, FALLBACK_NAME, fetch, largest_size},
    folder::Folder,
    mailbox::{Mailbox, MailboxError},
    message::Attachment,
    remote::{RemoteAttachment, RemoteFile, RemoteMessage},
};
use crate::{
    drive,
    error::{AppError, Result},
    time::Timestamp,
};

/// The folder of the drive in which the files are, until its owner renames it.
const FOLDER_NAME: &str = "메일 첨부";
/// How many synchronizations try to save a file before it is left to the mail server.
const TRIES: u8 = 5;
const INBOX: &str = "inbox";

/// Which new messages of an account bring files to be saved.
pub(super) struct SavingRule {
    /// Earlier messages were there before somebody asked for this.
    since: Timestamp,
    /// What the owner has sent is no news, unless it was sent to the inbox.
    address: String,
}

impl SavingRule {
    pub fn applies_to(&self, folder: &Folder, message: &RemoteMessage) -> bool {
        let sender = message.envelope.from.as_ref();
        let is_own = sender.is_some_and(|sender| sender.address.eq_ignore_ascii_case(&self.address));
        !message.is_draft && message.received_at.is_some_and(|at| at >= self.since) && (!is_own || folder.kind == INBOX)
    }
}

/// How often it is worth trying to save a file. What the text shows is part of the message, and the drive does not take every file.
pub(super) fn tries_for(file: &RemoteAttachment) -> u8 {
    let name = file.filename.as_deref().unwrap_or(FALLBACK_NAME);
    let mime_type = file.mime_type.as_deref().unwrap_or(FALLBACK_MIME_TYPE);
    if file.is_inline || file.is_shown || !drive::is_accepted(name, mime_type) {
        0
    } else {
        TRIES
    }
}

/// A file that is still to be saved, with where it is now.
struct Waiting {
    file: Attachment,
    remote_message_id: String,
    remote_folder_id: String,
}

#[derive(Debug, thiserror::Error)]
enum SavingError {
    #[error(transparent)]
    Mailbox(#[from] MailboxError),
    #[error(transparent)]
    Hub(#[from] AppError),
}

impl From<sqlx::Error> for SavingError {
    fn from(error: sqlx::Error) -> Self {
        Self::Hub(error.into())
    }
}

impl SavingError {
    /// Whether it would be the same next time.
    fn is_final(&self) -> bool {
        matches!(
            self,
            Self::Mailbox(MailboxError::NoAttachment | MailboxError::TooLarge)
                | Self::Hub(AppError::DriveQuotaExceeded | AppError::DriveInvalidMimeType | AppError::DriveFileTooLarge)
        )
    }
}

impl Mail {
    pub(super) async fn saving_rule(&self, account_id: i32) -> sqlx::Result<Option<SavingRule>> {
        let account = sqlx::query!("SELECT email, attachments_saved_since FROM mail_accounts WHERE id = ?", account_id)
            .fetch_one(&self.database)
            .await?;
        Ok(account.attachments_saved_since.map(|since| SavingRule {
            since,
            address: account.email,
        }))
    }

    /// Saves what the latest synchronization has brought, and what earlier ones have left.
    pub(super) fn save_attachments_later(&self, account_id: i32, user_id: String) {
        let mail = self.clone();
        self.background.spawn("saving of attachments", async move {
            if let Err(error) = mail.save_attachments(account_id, &user_id).await {
                tracing::warn!(%error, account_id, "the attachments of a mailbox could not be saved");
            }
        });
    }

    async fn save_attachments(&self, account_id: i32, user_id: &str) -> Result<(), SavingError> {
        if self.next_waiting(account_id, 0).await?.is_none() {
            return Ok(());
        }
        // Each file is in memory for a while, so only one is on its way at any time, whoever it is for.
        let _turn = self.saving.acquire().await.expect("nothing closes this");
        let Some(first) = self.next_waiting(account_id, 0).await? else {
            return Ok(());
        };
        let access = self.active_access(account_id, user_id).await?;
        let mut mailbox = access.open().await?;
        let outcome = self.save_from(&mut mailbox, account_id, user_id, first).await;
        mailbox.close().await;
        Ok(outcome?)
    }

    /// Saves one file after the other. Whatever a failure is due to, the next file would probably meet it as well, so the rest waits
    /// for another synchronization then.
    async fn save_from(&self, mailbox: &mut Mailbox<'_>, account_id: i32, user_id: &str, mut waiting: Waiting) -> sqlx::Result<()> {
        while !self.background.is_closing() && self.save(mailbox, account_id, user_id, &waiting).await? {
            match self.next_waiting(account_id, waiting.file.id).await? {
                Some(next) => waiting = next,
                None => break,
            }
        }
        Ok(())
    }

    /// Finds the first file of an account after another one that is still to be saved. Those of messages that turned out to be junk
    /// wait until somebody moves them.
    async fn next_waiting(&self, account_id: i32, after: i32) -> sqlx::Result<Option<Waiting>> {
        let row = sqlx::query!(
            r#"
            SELECT attachment.id, attachment.message_id, attachment.remote_attachment_id, attachment.filename, attachment.mime_type,
                   attachment.size_bytes, attachment.content_id, attachment.is_inline AS "is_inline: bool", attachment.r2_key,
                   attachment.created_at, message.remote_message_id, folder.remote_folder_id
            FROM mail_attachments attachment
            JOIN mail_messages message ON message.id = attachment.message_id
            JOIN mail_folders folder ON folder.id = message.folder_id
            JOIN mail_accounts account ON account.id = message.account_id
            WHERE attachment.save_tries_left > 0 AND attachment.id > ? AND account.id = ?
              AND message.received_at >= account.attachments_saved_since AND folder.type NOT IN ('sent', 'drafts', 'spam', 'trash')
            ORDER BY attachment.id
            LIMIT 1
            "#,
            after,
            account_id
        )
        .fetch_optional(&self.database)
        .await?;
        Ok(row.map(|row| Waiting {
            file: Attachment {
                id: row.id,
                message_id: row.message_id,
                remote_attachment_id: row.remote_attachment_id,
                filename: row.filename,
                mime_type: row.mime_type,
                size_bytes: row.size_bytes,
                content_id: row.content_id,
                is_inline: row.is_inline,
                r2_key: row.r2_key,
                asset_id: None,
                asset_folder_id: None,
                created_at: row.created_at,
            },
            remote_message_id: row.remote_message_id,
            remote_folder_id: row.remote_folder_id,
        }))
    }

    /// Saves one file. Returns whether the next one can follow.
    async fn save(&self, mailbox: &mut Mailbox<'_>, account_id: i32, user_id: &str, waiting: &Waiting) -> sqlx::Result<bool> {
        let id = waiting.file.id;
        // This counts before it begins, so that a file with which the server ends is not tried for ever.
        sqlx::query!(
            "UPDATE mail_attachments SET save_tries_left = save_tries_left - 1 WHERE id = ? AND save_tries_left > 0",
            id
        )
        .execute(&self.database)
        .await?;
        match self.store_in_drive(mailbox, account_id, user_id, waiting).await {
            Ok(asset_id) => {
                self.record_saved(id, asset_id).await?;
                Ok(true)
            }
            Err(error) if error.is_final() => {
                tracing::info!(%error, id, "an attachment stays with the mail server");
                sqlx::query!("UPDATE mail_attachments SET save_tries_left = 0 WHERE id = ?", id)
                    .execute(&self.database)
                    .await?;
                Ok(true)
            }
            Err(error) => {
                tracing::warn!(%error, id, "an attachment could not be saved yet");
                Ok(false)
            }
        }
    }

    async fn store_in_drive(
        &self,
        mailbox: &mut Mailbox<'_>,
        account_id: i32,
        user_id: &str,
        Waiting {
            file,
            remote_message_id,
            remote_folder_id,
        }: &Waiting,
    ) -> Result<i32, SavingError> {
        // Mail servers tell how long a file is while it is encoded, which takes a third more.
        let least_bytes = i64::from(file.size_bytes.unwrap_or_default()) * 7 / 10;
        if !drive::space(&self.database, user_id, None).await?.has_room_for(least_bytes) {
            return Err(AppError::DriveQuotaExceeded.into());
        }
        let copy = match &file.r2_key {
            Some(key) => self.storage.read(key).await.map_err(AppError::from)?,
            None => None,
        };
        let (content, name, mime_type) = if let Some(content) = copy {
            (content, None, None)
        } else {
            let place = self.storage.room_for(largest_size(file)).await.map_err(AppError::from)?;
            let RemoteFile {
                content,
                filename,
                mime_type,
            } = fetch(mailbox, remote_folder_id, remote_message_id, file).await?;
            (place.hold(content), filename, mime_type)
        };
        let name = file.filename.as_deref().or(name.as_deref()).unwrap_or(FALLBACK_NAME);
        let mime_type = file.mime_type.as_deref().or(mime_type.as_deref()).unwrap_or(FALLBACK_MIME_TYPE);
        let folder_id = self.saving_folder(account_id, user_id).await?;
        Ok(self.drive.keep(user_id, folder_id, name, mime_type, content).await?)
    }

    /// Finds the folder for the files. All accounts of a user share it.
    async fn saving_folder(&self, account_id: i32, user_id: &str) -> Result<String> {
        let known = sqlx::query_scalar!(
            r#"
            SELECT attachments_folder_id AS "id!"
            FROM mail_accounts
            WHERE user_id = ? AND attachments_folder_id IS NOT NULL
            ORDER BY id = ? DESC
            LIMIT 1
            "#,
            user_id,
            account_id
        )
        .fetch_optional(&self.database)
        .await?;
        let id = self.drive.own_folder(user_id, known.as_deref(), FOLDER_NAME).await?;
        if known.as_ref() != Some(&id) {
            sqlx::query!("UPDATE mail_accounts SET attachments_folder_id = ? WHERE user_id = ?", id, user_id)
                .execute(&self.database)
                .await?;
        }
        Ok(id)
    }

    /// Writes down where a file is now. The copy that was made when somebody opened it is not needed anymore.
    async fn record_saved(&self, id: i32, asset_id: i32) -> sqlx::Result<()> {
        sqlx::query!(
            "UPDATE mail_attachments SET asset_id = ?, save_tries_left = 0 WHERE id = ?",
            asset_id,
            id
        )
        .execute(&self.database)
        .await?;
        // From here on, nobody records another copy.
        let copy = sqlx::query_scalar!(
            r#"SELECT r2_key AS "key!" FROM mail_attachments WHERE id = ? AND r2_key IS NOT NULL"#,
            id
        )
        .fetch_optional(&self.database)
        .await?;
        let Some(key) = copy else { return Ok(()) };
        sqlx::query!("UPDATE mail_attachments SET r2_key = NULL WHERE id = ?", id)
            .execute(&self.database)
            .await?;
        self.discard_copies(vec![key]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering},
        },
    };

    use axum::{
        Json, Router,
        body::{Bytes, to_bytes},
        extract::{Request, State},
        http::{
            HeaderMap, HeaderValue, Method, StatusCode,
            header::{CONTENT_TYPE, ORIGIN},
        },
        response::{IntoResponse, Response},
    };
    use base64::{Engine, prelude::BASE64_URL_SAFE};
    use serde_json::json;
    use tokio::net::TcpListener;

    use super::*;
    use crate::{
        background::lock,
        mail::remote::{Changes, MessageState},
        storage::StorageConfig,
        testing::{Actor, Answer, TestServer},
    };

    const USER: &str = "compare-user-normal";
    const ACCOUNT: i32 = 1;
    const ORIGIN_OF_SITE: &str = "https://site.example.test";
    const REPORT: &str = "report";

    /// Stands for Gmail, where every file says what it is called there, and for the storage.
    #[derive(Clone, Default)]
    struct Services {
        objects: Arc<Mutex<HashMap<String, Bytes>>>,
        asked: Arc<AtomicUsize>,
    }

    impl Services {
        fn asked(&self) -> usize {
            self.asked.load(Ordering::Relaxed)
        }

        fn count(&self) -> usize {
            lock(&self.objects).len()
        }
    }

    async fn serve(State(services): State<Services>, request: Request) -> Response {
        let (parts, body) = request.into_parts();
        let path = parts.uri.path().to_owned();
        if let Some((_, id)) = path.split_once("/attachments/")
            && path.starts_with("/gmail")
        {
            services.asked.fetch_add(1, Ordering::Relaxed);
            return if id == "broken" {
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            } else {
                Json(json!({ "data": BASE64_URL_SAFE.encode(id) })).into_response()
            };
        }
        let mut objects = lock(&services.objects);
        match parts.method {
            Method::PUT => {
                drop(objects);
                let content = to_bytes(body, usize::MAX).await.unwrap();
                lock(&services.objects).insert(path, content);
                StatusCode::OK.into_response()
            }
            Method::DELETE => {
                objects.remove(&path);
                StatusCode::NO_CONTENT.into_response()
            }
            _ => objects
                .get(&path)
                .cloned()
                .map_or_else(|| StatusCode::NOT_FOUND.into_response(), IntoResponse::into_response),
        }
    }

    async fn start(name: &str) -> (TestServer, Services) {
        let services = Services::default();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let router = Router::new().fallback(serve).with_state(services.clone());
        tokio::spawn(axum::serve(listener, router).into_future());
        let server = TestServer::start_configured(name, |config| {
            config.trusted_origins = vec![ORIGIN_OF_SITE.parse().unwrap()];
            config.storage = Some(StorageConfig {
                endpoint: address.parse().unwrap(),
                access_key_id: "id".to_owned(),
                secret_access_key: "secret".to_owned(),
                bucket: "files".to_owned(),
            });
            config.stand_in = Some(address.parse().unwrap());
        })
        .await;
        sqlx::query("UPDATE user SET storage_quota_bytes = 1000000 WHERE id = ?")
            .bind(USER)
            .execute(&server.database)
            .await
            .unwrap();
        (server, services)
    }

    async fn change_account(server: &TestServer, changes: serde_json::Value) -> Answer {
        let headers = HeaderMap::from_iter([
            (CONTENT_TYPE, HeaderValue::from_static("application/json")),
            (ORIGIN, HeaderValue::from_static(ORIGIN_OF_SITE)),
        ]);
        let path = format!("/api/mail/accounts/{ACCOUNT}");
        server
            .request_with(Method::PATCH, Actor::User, &path, headers, changes.to_string().into_bytes())
            .await
    }

    fn file(id: &str, name: &str) -> RemoteAttachment {
        RemoteAttachment {
            id: id.to_owned(),
            filename: Some(name.to_owned()),
            mime_type: Some(FALLBACK_MIME_TYPE.to_owned()),
            size_bytes: Some(6),
            content_id: None,
            is_inline: false,
            is_shown: false,
        }
    }

    fn message(id: &str, sender: &str, attachments: Vec<RemoteAttachment>) -> RemoteMessage {
        let state = MessageState {
            uid: 1,
            is_read: false,
            is_starred: false,
            is_draft: false,
            received_at: Some(Timestamp::now()),
        };
        RemoteMessage {
            id: id.to_owned(),
            attachments,
            ..RemoteMessage::parse(format!("From: {sender}\r\n\r\n").as_bytes(), state)
        }
    }

    /// Stores messages as a synchronization does, and then their files.
    async fn receive(server: &TestServer, folder: &str, messages: Vec<RemoteMessage>) {
        let mail = &server.state.mail;
        let access = mail.active_access(ACCOUNT, USER).await.unwrap();
        let folders = mail.folders_of(ACCOUNT, None).await.unwrap();
        let folder = folders.iter().find(|known| known.remote_folder_id == folder).unwrap();
        let changes = Changes {
            messages,
            ..Changes::default()
        };
        mail.store_changes(&access, folder, &folders, changes).await.unwrap();
        mail.save_attachments(ACCOUNT, USER).await.unwrap();
    }

    /// Where the files with names like this are, how often they are still tried, and under which name and type the drive has them.
    async fn saved(server: &TestServer, name: &str) -> Vec<(Option<i32>, u8, Option<String>, Option<String>)> {
        sqlx::query_as(
            "SELECT attachment.asset_id, attachment.save_tries_left, file.original_name, file.mime_type
             FROM mail_attachments attachment LEFT JOIN cloud_assets file ON file.id = attachment.asset_id
             WHERE attachment.filename LIKE ? ORDER BY attachment.id",
        )
        .bind(name)
        .fetch_all(&server.database)
        .await
        .unwrap()
    }

    async fn show(server: &TestServer, name: &str) -> (Answer, serde_json::Value) {
        let (id, message_id): (i32, i32) =
            sqlx::query_as("SELECT id, message_id FROM mail_attachments WHERE filename = ? ORDER BY id LIMIT 1")
                .bind(name)
                .fetch_one(&server.database)
                .await
                .unwrap();
        let message = server.get(Actor::User, &format!("/api/mail/messages/{message_id}")).await.body;
        let files = message["data"]["attachments"].as_array().unwrap().clone();
        let shown = files.into_iter().find(|file| file["id"] == id).unwrap();
        let download = server
            .get(Actor::User, &format!("/api/mail/messages/{message_id}/attachments/{id}"))
            .await;
        (download, shown)
    }

    #[tokio::test]
    async fn puts_the_files_of_new_messages_into_the_drive() {
        let (server, services) = start("mail_saving").await;
        let kim = "kim@example.test";
        receive(&server, "INBOX", vec![message("before", kim, vec![file("early", "early.pdf")])]).await;
        assert_eq!(
            saved(&server, "early.pdf").await,
            [(None, 0, None, None)],
            "nobody has asked for it yet"
        );

        assert_eq!(change_account(&server, json!({ "savesAttachments": true })).await.status, 200);
        let old = RemoteMessage {
            received_at: Some("2026-08-01T00:00:00Z".parse().unwrap()),
            ..message("old", kim, vec![file("old", "old.pdf")])
        };
        let shown = RemoteAttachment {
            is_shown: true,
            ..file("shown", "shown.png")
        };
        let files = vec![
            file(REPORT, "보고서.pdf"),
            file("tool", "tool.exe"),
            file("page", "page.html"),
            shown,
        ];
        let own = message("own", "Me@Gmail.test", vec![file("own", "own.pdf")]);
        receive(
            &server,
            "INBOX",
            vec![
                old,
                message("new", kim, files),
                message("again", kim, vec![file(REPORT, "사본.pdf")]),
            ],
        )
        .await;
        receive(&server, "Label_1", vec![own]).await;
        receive(&server, "TRASH", vec![message("junk", kim, vec![file("junk", "junk.pdf")])]).await;

        let report = saved(&server, "보고서.pdf").await;
        let id = report[0].0.unwrap();
        let entry = (Some(id), 0, Some("보고서.pdf".to_owned()), Some("application/pdf".to_owned()));
        assert_eq!(report, std::slice::from_ref(&entry));
        assert_eq!(saved(&server, "사본.pdf").await, [entry], "the same file is there once");
        for name in ["old.pdf", "tool.exe", "page.html", "shown.png", "own.pdf"] {
            assert_eq!(saved(&server, name).await, [(None, 0, None, None)], "{name}");
        }
        assert_eq!(
            saved(&server, "junk.pdf").await,
            [(None, TRIES, None, None)],
            "it may turn out to be no junk"
        );
        assert_eq!(services.asked(), 2);

        let (download, shown) = show(&server, "보고서.pdf").await;
        assert_eq!(download.bytes, REPORT.as_bytes());
        assert_eq!(services.asked(), 2, "the file comes from the drive");
        let folder = server
            .get(
                Actor::User,
                &format!("/api/drive/folders/{}", shown["assetFolderId"].as_str().unwrap()),
            )
            .await;
        assert_eq!((&shown["assetId"], &folder.body["data"]["name"]), (&json!(id), &json!(FOLDER_NAME)));

        // Without the file in the drive, the mail server is asked as before.
        server.state.drive.delete_asset(id, USER).await.unwrap();
        let (download, shown) = show(&server, "보고서.pdf").await;
        assert_eq!((download.bytes.as_slice(), &shown["assetId"]), (REPORT.as_bytes(), &json!(null)));
        assert_eq!(services.asked(), 3);
        server.state.mail.save_attachments(ACCOUNT, USER).await.unwrap();
        assert_eq!(saved(&server, "보고서.pdf").await[0].0, None, "it was deleted on purpose");
        server.stop().await;
    }

    #[tokio::test]
    async fn keeps_files_and_their_folder_as_their_owner_wants_them() {
        let (server, services) = start("mail_saving_folder").await;
        change_account(&server, json!({ "savesAttachments": true })).await;
        receive(
            &server,
            "INBOX",
            vec![message("a", "kim@example.test", vec![file("first", "a.pdf")])],
        )
        .await;
        sqlx::query("UPDATE drive_folders SET name = '받은 것' WHERE name = ?")
            .bind(FOLDER_NAME)
            .execute(&server.database)
            .await
            .unwrap();
        receive(
            &server,
            "INBOX",
            vec![message("b", "kim@example.test", vec![file("second", "b.pdf")])],
        )
        .await;
        let folders: Vec<(String, i64)> = sqlx::query_as(
            "SELECT folder.name, COUNT(*) FROM cloud_assets file JOIN drive_folders folder ON folder.id = file.folder_id
             WHERE file.original_name IN ('a.pdf', 'b.pdf') GROUP BY folder.name",
        )
        .fetch_all(&server.database)
        .await
        .unwrap();
        assert_eq!(folders, [("받은 것".to_owned(), 2)]);

        // A copy that was made when somebody opened the file gives way to the one in the drive.
        change_account(&server, json!({ "savesAttachments": false })).await;
        receive(
            &server,
            "INBOX",
            vec![message("c", "kim@example.test", vec![file("third", "c.pdf")])],
        )
        .await;
        assert_eq!(show(&server, "c.pdf").await.0.bytes, b"third");
        let mut copied = false;
        for _ in 0..200 {
            copied = sqlx::query_scalar("SELECT COUNT(*) > 0 FROM mail_attachments WHERE filename = 'c.pdf' AND r2_key IS NOT NULL")
                .fetch_one(&server.database)
                .await
                .unwrap();
            if copied {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(copied);
        let asked = services.asked();
        sqlx::raw_sql(
            "UPDATE mail_accounts SET attachments_saved_since = '2026-01-01' WHERE id = 1;
             UPDATE mail_attachments SET save_tries_left = 1 WHERE filename = 'c.pdf'",
        )
        .execute(&server.database)
        .await
        .unwrap();
        server.state.mail.save_attachments(ACCOUNT, USER).await.unwrap();
        assert!(saved(&server, "c.pdf").await[0].0.is_some());
        assert_eq!(services.asked(), asked, "the copy is read instead of asking again");

        // What was saved belongs to the user, also without the mail.
        sqlx::query("DELETE FROM mail_messages WHERE remote_message_id IN ('a', 'b', 'c')")
            .execute(&server.database)
            .await
            .unwrap();
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM cloud_assets WHERE original_name IN ('a.pdf', 'b.pdf', 'c.pdf')")
            .fetch_one(&server.database)
            .await
            .unwrap();
        assert_eq!(left, 3);
        server.settle().await;
        assert_eq!(services.count(), 3, "there is no second copy of anything");
        server.stop().await;
    }

    #[tokio::test]
    async fn leaves_files_to_the_mail_server_that_cannot_be_saved() {
        let (server, services) = start("mail_saving_failures").await;
        change_account(&server, json!({ "savesAttachments": true })).await;
        let files = vec![file("broken", "broken.pdf"), file("next", "next.pdf")];
        receive(&server, "INBOX", vec![message("a", "kim@example.test", files)]).await;
        assert_eq!(saved(&server, "broken.pdf").await, [(None, TRIES - 1, None, None)]);
        assert_eq!(
            saved(&server, "next.pdf").await,
            [(None, TRIES, None, None)],
            "it waits for the next time"
        );
        for _ in 1..TRIES {
            server.state.mail.save_attachments(ACCOUNT, USER).await.unwrap();
        }
        assert_eq!(services.asked(), usize::from(TRIES));
        server.state.mail.save_attachments(ACCOUNT, USER).await.unwrap();
        assert_eq!(
            saved(&server, "broken.pdf").await,
            [(None, 0, None, None)],
            "it is not tried for ever"
        );
        assert!(saved(&server, "next.pdf").await[0].0.is_some());

        sqlx::query("UPDATE user SET storage_quota_bytes = 1 WHERE id = ?")
            .bind(USER)
            .execute(&server.database)
            .await
            .unwrap();
        let asked = services.asked();
        receive(
            &server,
            "INBOX",
            vec![message("b", "kim@example.test", vec![file("large", "large.pdf")])],
        )
        .await;
        assert_eq!(saved(&server, "large.pdf").await, [(None, 0, None, None)]);
        assert_eq!(services.asked(), asked, "nobody is asked for what has no room");
        assert_eq!(show(&server, "large.pdf").await.0.bytes, b"large");
        server.stop().await;
    }
}
