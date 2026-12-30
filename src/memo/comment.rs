//! What people say about a page or a place on it, and what they would change there. It stands beside the text, so that nobody needs to be
//! allowed to write there.

use std::collections::{BTreeSet, HashMap, HashSet};

use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use super::{
    Memo,
    access::{Opened, Person, Role},
    document::{FILE_ADDRESS, Proposal, Suggestion, USER_ADDRESS},
    mutation::split,
    notification::{Kind, NewNotification, Notify},
    page::PageKind,
    sharing::members_of,
    webhook,
};
use crate::{
    auth::User,
    error::{AppError, Result, retry_locked},
    extract::Reason,
    text::truncated,
    time::Timestamp,
};

const MAX_TEXT_CHARS: usize = 10_000;
/// How many letters of a comment a notification shows.
const SHOWN_CHARS: usize = 200;
const MAX_QUOTE_CHARS: usize = 1000;
/// What a place in a text takes, as Yjs writes it.
const MAX_PLACE_BYTES: usize = 1024;
const MAX_THREADS: i64 = 2000;
const MAX_COMMENTS: i64 = 1000;
const MAX_REACTIONS: i64 = 200;
/// Families and flags are made of many characters that show as one.
const MAX_EMOJI_BYTES: usize = 64;
const MAX_LIMIT: u32 = 100;
/// Calls everybody who may see the page.
const EVERYBODY: &str = "all";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum ThreadKind {
    Comment,
    Suggestion,
}

/// What became of a suggestion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Outcome {
    Accepted,
    Rejected,
}

/// Some letters of a block. The places are those of the editor, in base64, so they move with the letters.
#[derive(Clone, Debug, Serialize, Deserialize, Validate)]
pub struct Anchor {
    /// The letters as they were, for those that find no such place anymore.
    #[garde(length(chars, min = 1, max = MAX_QUOTE_CHARS))]
    quote: String,
    #[garde(inner(length(bytes, max = MAX_PLACE_BYTES)))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start: Option<String>,
    #[garde(inner(length(bytes, max = MAX_PLACE_BYTES)))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    end: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    id: String,
    page_id: String,
    kind: ThreadKind,
    block_id: Option<String>,
    property_id: Option<String>,
    anchor: Option<Json<Anchor>>,
    suggestion: Option<Json<Proposal>>,
    outcome: Option<Outcome>,
    resolved_at: Option<Timestamp>,
    resolved_by: Option<Json<Person>>,
    author: Option<Json<Person>>,
    created_at: Timestamp,
    comments: Vec<Comment>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    id: String,
    /// Missing when the account is gone.
    author: Option<Json<Person>>,
    text: String,
    reactions: Vec<Reaction>,
    edited_at: Option<Timestamp>,
    created_at: Timestamp,
}

#[derive(Clone, Debug, Serialize)]
struct Reaction {
    emoji: String,
    people: Vec<Person>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadList {
    items: Vec<Thread>,
    next_cursor: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ThreadState {
    #[default]
    Open,
    Resolved,
    All,
}

#[derive(Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct ThreadQuery {
    #[serde(default)]
    state: ThreadState,
    /// The last one that the client has.
    cursor: Option<Uuid>,
    #[garde(inner(range(min = 1, max = MAX_LIMIT)))]
    limit: Option<u32>,
}

/// Begins to speak about a page, or about a block or a property of it.
#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewThread {
    #[serde(default = "Uuid::new_v4")]
    id: Uuid,
    #[garde(inner(length(bytes, min = 1, max = 36)))]
    block_id: Option<String>,
    property_id: Option<Uuid>,
    #[garde(dive)]
    anchor: Option<Anchor>,
    /// The first comment. Suggestions can do without one.
    #[garde(dive)]
    comment: Option<NewComment>,
    #[garde(dive)]
    suggestion: Option<Suggestion>,
}

#[derive(Clone, Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct NewComment {
    #[serde(default = "Uuid::new_v4")]
    id: Uuid,
    #[garde(custom(is_text))]
    text: String,
}

#[derive(Clone, Debug, Deserialize, Validate)]
pub struct CommentText {
    #[garde(custom(is_text))]
    text: String,
}

/// Ends a thread, or begins it again.
#[derive(Clone, Copy, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[garde(allow_unvalidated)]
pub struct ThreadChange {
    is_resolved: Option<bool>,
    /// Only for suggestions.
    outcome: Option<Outcome>,
}

/// What is known of a thread before anything is done with it.
struct Known {
    id: String,
    page_id: String,
    kind: ThreadKind,
    block_id: Option<String>,
    created_by: Option<String>,
    outcome: Option<Outcome>,
    is_resolved: bool,
}

struct KnownComment {
    thread_id: String,
    author_id: Option<String>,
    text: String,
}

/// Says something about a page, for one user.
struct Speaker<'a> {
    connection: &'a mut MySqlConnection,
    page_id: &'a str,
    owner_id: &'a str,
    user_id: &'a str,
}

type Notifications = Vec<(String, u64)>;

fn is_text(text: &str, (): &()) -> garde::Result {
    if text.trim().is_empty() {
        Err(Reason::Required.into())
    } else if text.chars().count() > MAX_TEXT_CHARS {
        Err(Reason::TooLong.with_limit(MAX_TEXT_CHARS))
    } else {
        Ok(())
    }
}

/// What stands behind an address in Markdown, wherever it is there.
fn targets<'a>(text: &'a str, address: &'a str) -> impl Iterator<Item = &'a str> {
    let ends = |letter: char| letter.is_whitespace() || matches!(letter, ')' | '>' | '#' | '?' | '/');
    let targets = text.split(address).skip(1);
    targets
        .map(move |rest| rest.split(ends).next().unwrap_or_default())
        .filter(|target| !target.is_empty())
}

/// The files that a comment shows.
fn files_in(text: &str) -> HashSet<String> {
    let ids = targets(text, FILE_ADDRESS).filter_map(|id| Uuid::parse_str(id).ok());
    ids.map(|id| id.to_string()).collect()
}

/// How somebody hears of a comment, if they do.
fn kind_for(notify: Notify, is_called: bool, takes_part: bool, kind: Kind) -> Option<Kind> {
    if is_called && notify >= Notify::Mentions {
        Some(Kind::Mention)
    } else if takes_part && notify >= Notify::Replies {
        Some(Kind::Reply)
    } else {
        (notify == Notify::All).then_some(kind)
    }
}

macro_rules! select_threads {
    ($condition:literal, $($argument:expr),* $(,)?) => {
        sqlx::query!(
            r#"SELECT thread.id, thread.page_id, thread.kind AS "kind: ThreadKind", thread.block_id, thread.property_id,
                      thread.anchor AS "anchor: Json<Anchor>", thread.suggestion AS "suggestion: Json<Proposal>",
                      thread.outcome AS "outcome: Outcome", thread.resolved_at AS "resolved_at: Timestamp",
                      IF(resolver.id IS NULL, NULL, JSON_OBJECT('id', resolver.id, 'name', resolver.name, 'image', resolver.image))
                          AS "resolved_by?: Json<Person>",
                      IF(author.id IS NULL, NULL, JSON_OBJECT('id', author.id, 'name', author.name, 'image', author.image))
                          AS "author?: Json<Person>",
                      thread.created_at AS "created_at: Timestamp"
               FROM memo_thread AS thread LEFT JOIN user AS resolver ON resolver.id = thread.resolved_by
                    LEFT JOIN user AS author ON author.id = thread.created_by "# + $condition,
            $($argument),*
        )
        .map(|row| Thread {
            id: row.id,
            page_id: row.page_id,
            kind: row.kind,
            block_id: row.block_id,
            property_id: row.property_id,
            anchor: row.anchor,
            suggestion: row.suggestion,
            outcome: row.outcome,
            resolved_at: row.resolved_at,
            resolved_by: row.resolved_by,
            author: row.author,
            created_at: row.created_at,
            comments: Vec::new(),
        })
    };
}

/// Reads what was said in some threads.
async fn read_comments(connection: &mut MySqlConnection, threads: &mut [Thread]) -> sqlx::Result<()> {
    if threads.is_empty() {
        return Ok(());
    }
    let ids = Json(threads.iter().map(|thread| &*thread.id).collect::<Vec<_>>());
    let reactions = sqlx::query!(
        "SELECT reaction.comment_id, reaction.emoji, user.id, user.name, user.image
         FROM memo_reaction AS reaction JOIN memo_comment AS comment ON comment.id = reaction.comment_id JOIN user ON user.id = reaction.user_id
         JOIN JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted ON wanted.id = comment.thread_id
         ORDER BY reaction.created_at, reaction.user_id",
        ids
    );
    let mut by_comment: HashMap<String, Vec<Reaction>> = HashMap::new();
    for row in reactions.fetch_all(&mut *connection).await? {
        let person = Person {
            id: row.id,
            name: row.name,
            image: row.image,
        };
        let reactions = by_comment.entry(row.comment_id).or_default();
        match reactions.iter_mut().find(|reaction| reaction.emoji == row.emoji) {
            Some(reaction) => reaction.people.push(person),
            None => reactions.push(Reaction {
                emoji: row.emoji,
                people: vec![person],
            }),
        }
    }
    let comments = sqlx::query!(
        r#"SELECT comment.id, comment.thread_id, comment.text, comment.edited_at AS "edited_at: Timestamp", comment.created_at AS "created_at: Timestamp",
                  IF(author.id IS NULL, NULL, JSON_OBJECT('id', author.id, 'name', author.name, 'image', author.image)) AS "author?: Json<Person>"
           FROM memo_comment AS comment LEFT JOIN user AS author ON author.id = comment.author_id
           JOIN JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted ON wanted.id = comment.thread_id
           ORDER BY comment.created_at, comment.id"#,
        ids
    );
    let mut by_thread: HashMap<String, Vec<Comment>> = HashMap::new();
    for row in comments.fetch_all(connection).await? {
        by_thread.entry(row.thread_id).or_default().push(Comment {
            reactions: by_comment.remove(&row.id).unwrap_or_default(),
            id: row.id,
            author: row.author,
            text: row.text,
            edited_at: row.edited_at,
            created_at: row.created_at,
        });
    }
    for thread in threads {
        thread.comments = by_thread.remove(&thread.id).unwrap_or_default();
    }
    Ok(())
}

/// The files in the comments of a page. They belong to it as much as those in its text.
pub(super) async fn commented_files(connection: &mut MySqlConnection, page_id: &str) -> sqlx::Result<HashSet<Uuid>> {
    let texts = sqlx::query_scalar!(
        "SELECT comment.text FROM memo_comment AS comment JOIN memo_thread AS thread ON thread.id = comment.thread_id
         WHERE thread.page_id = ? AND comment.text LIKE CONCAT('%', ?, '%')",
        page_id,
        FILE_ADDRESS
    );
    let texts = texts.fetch_all(&mut *connection).await?;
    let named: HashSet<_> = texts.iter().flat_map(|text| files_in(text)).collect();
    if named.is_empty() {
        return Ok(HashSet::new());
    }
    // A comment can name any file, and only those that it was allowed to show are here.
    let known = sqlx::query_scalar!("SELECT file_id FROM memo_file_page WHERE page_id = ?", page_id);
    let known = known.fetch_all(connection).await?;
    let ids = known.iter().filter(|id| named.contains(*id));
    Ok(ids.filter_map(|id| Uuid::parse_str(id).ok()).collect())
}

impl Memo {
    /// Lists what is said about a page, the oldest first.
    pub async fn threads(&self, user_id: &str, page_id: Uuid, query: &ThreadQuery) -> Result<ThreadList> {
        let page_id = page_id.to_string();
        self.open(user_id, &page_id, Role::Viewer).await?;
        let limit = query.limit.unwrap_or(MAX_LIMIT);
        let last = query.cursor.map(|id| id.to_string());
        let threads = select_threads!(
            "WHERE thread.page_id = ? AND (? OR (thread.resolved_at IS NOT NULL) = ?)
               AND (? IS NULL OR (thread.created_at, thread.id) > (SELECT last.created_at, last.id FROM memo_thread AS last WHERE last.id = ?))
             ORDER BY thread.created_at, thread.id LIMIT ?",
            page_id,
            query.state == ThreadState::All,
            query.state == ThreadState::Resolved,
            last,
            last,
            limit + 1
        );
        let mut connection = self.database.acquire().await?;
        let mut items = threads.fetch_all(&mut *connection).await?;
        let has_more = items.len() > limit as usize;
        items.truncate(limit as usize);
        read_comments(&mut connection, &mut items).await?;
        Ok(ThreadList {
            next_cursor: items.last().filter(|_| has_more).map(|last| last.id.clone()),
            items,
        })
    }

    pub async fn thread(&self, user_id: &str, id: Uuid) -> Result<Thread> {
        let id = id.to_string();
        self.known_thread(user_id, &id, Role::Viewer).await?;
        self.read_thread(&id).await
    }

    async fn read_thread(&self, id: &str) -> Result<Thread> {
        let mut connection = self.database.acquire().await?;
        let thread = select_threads!("WHERE thread.id = ?", id).fetch_optional(&mut *connection).await?;
        let mut thread = [thread.ok_or(AppError::MemoCommentNotFound)?];
        read_comments(&mut connection, &mut thread).await?;
        let [thread] = thread;
        Ok(thread)
    }

    /// Finds a thread on a page that a user may do something with.
    async fn known_thread(&self, user_id: &str, id: &str, needed: Role) -> Result<(Known, Opened)> {
        let known = sqlx::query_as!(
            Known,
            r#"SELECT id, page_id, kind AS "kind: ThreadKind", block_id, created_by, outcome AS "outcome: Outcome",
                      resolved_at IS NOT NULL AS "is_resolved!: bool" FROM memo_thread WHERE id = ?"#,
            id
        );
        let known = known.fetch_optional(&self.database).await?.ok_or(AppError::MemoCommentNotFound)?;
        match self.open(user_id, &known.page_id, needed).await {
            Ok(opened) => Ok((known, opened)),
            Err(AppError::MemoPageNotFound) => Err(AppError::MemoCommentNotFound),
            Err(error) => Err(error),
        }
    }

    async fn known_comment(&self, user_id: &str, id: &str) -> Result<(KnownComment, Known, Opened)> {
        let comment = sqlx::query_as!(KnownComment, "SELECT thread_id, author_id, text FROM memo_comment WHERE id = ?", id);
        let comment = comment.fetch_optional(&self.database).await?.ok_or(AppError::MemoCommentNotFound)?;
        let (thread, opened) = self.known_thread(user_id, &comment.thread_id, Role::Commenter).await?;
        Ok((comment, thread, opened))
    }

    /// Begins to speak about a page. Doing it again with the same name gives what is there.
    pub async fn start_thread(&self, user: &User, page_id: Uuid, new: NewThread) -> Result<Thread> {
        let (page, opened) = self.open_page(&user.id, &page_id.to_string(), Role::Commenter).await?;
        if !matches!(page.kind, PageKind::Page | PageKind::Database) {
            return Err(AppError::MemoPageHasNoText);
        } else if page.is_in_trash() {
            return Err(AppError::MemoPageInTrash);
        }
        // The hub could read what is said about something that it must not read.
        page.refuse_if_locked()?;
        if new.comment.is_none() && new.suggestion.is_none() {
            return Err(AppError::invalid_field("comment", Reason::Required));
        }
        if let Some(property_id) = new.property_id {
            let is_known = sqlx::query_scalar!(
                "SELECT 1 FROM memo_property WHERE id = ? AND source_id = ?",
                property_id.to_string(),
                page.source_id
            );
            if is_known.fetch_optional(&self.database).await?.is_none() {
                return Err(AppError::MemoPropertyNotFound);
            }
        }
        let proposal = match new.suggestion.clone() {
            Some(suggestion) => Some(
                self.prepare_suggestion(&user.id, page_id, new.block_id.as_deref(), suggestion)
                    .await?,
            ),
            None => None,
        };
        let owner_id = &opened.space.user_id;
        let notifications = retry_locked(|| self.try_start_thread(user, (&page.id, owner_id), &new, proposal.as_ref())).await??;
        let id = new.id.to_string();
        self.live.talked(page_id, &id);
        self.tell_of(&notifications);
        self.read_thread(&id).await
    }

    async fn try_start_thread(
        &self,
        user: &User,
        (page_id, owner_id): (&str, &str),
        new: &NewThread,
        proposal: Option<&Proposal>,
    ) -> sqlx::Result<Result<Notifications>> {
        let mut transaction = self.database.begin().await?;
        let speaker = Speaker {
            connection: &mut transaction,
            page_id,
            owner_id,
            user_id: &user.id,
        };
        let notifications = match split(speaker.start(new, proposal).await)? {
            Ok(notifications) => notifications,
            Err(refusal) => return Ok(Err(refusal)),
        };
        transaction.commit().await?;
        self.courier.call(owner_id);
        Ok(Ok(notifications))
    }

    /// Says something in a thread.
    pub async fn reply(&self, user: &User, thread_id: Uuid, new: NewComment) -> Result<Thread> {
        let id = thread_id.to_string();
        let (thread, opened) = self.known_thread(&user.id, &id, Role::Commenter).await?;
        if opened.is_in_trash {
            return Err(AppError::MemoPageInTrash);
        }
        let notifications = retry_locked(|| self.try_reply(user, &opened.space.user_id, &thread, &new)).await??;
        self.live.talked(page_of(&thread), &id);
        self.tell_of(&notifications);
        self.read_thread(&id).await
    }

    async fn try_reply(&self, user: &User, owner_id: &str, thread: &Known, new: &NewComment) -> sqlx::Result<Result<Notifications>> {
        let mut transaction = self.database.begin().await?;
        let mut speaker = Speaker {
            connection: &mut transaction,
            page_id: &thread.page_id,
            owner_id,
            user_id: &user.id,
        };
        let place = (&*thread.id, thread.block_id.as_deref());
        let notifications = match split(speaker.say(place, new, Kind::Comment).await)? {
            Ok(notifications) => notifications,
            Err(refusal) => return Ok(Err(refusal)),
        };
        transaction.commit().await?;
        self.courier.call(owner_id);
        Ok(Ok(notifications))
    }

    /// Writes one's own comment again. Only those whom it calls now and has not called before hear of it.
    pub async fn change_comment(&self, user: &User, id: Uuid, new: CommentText) -> Result<Thread> {
        let id = id.to_string();
        let (comment, thread, opened) = self.known_comment(&user.id, &id).await?;
        if comment.author_id.as_deref() != Some(&user.id) {
            return Err(AppError::MemoNotAllowed);
        }
        if comment.text != new.text {
            let mut transaction = self.database.begin().await?;
            let now = Timestamp::now();
            sqlx::query!("UPDATE memo_comment SET text = ?, edited_at = ? WHERE id = ?", new.text, now, id)
                .execute(&mut *transaction)
                .await?;
            let mut speaker = Speaker {
                connection: &mut transaction,
                page_id: &thread.page_id,
                owner_id: &opened.space.user_id,
                user_id: &user.id,
            };
            speaker.keep_files(&new.text).await?;
            let place = (&*thread.id, thread.block_id.as_deref());
            let audience = speaker.called_anew(&comment.text, &new.text).await?;
            let notifications = speaker.notify(place, (&id, &new.text), audience).await?;
            transaction.commit().await?;
            self.live.talked(page_of(&thread), &thread.id);
            self.tell_of(&notifications);
        }
        self.read_thread(&thread.id).await
    }

    /// Takes back a comment. Whoever decides about the page may do that with those of others. A thread without comments is gone as well.
    pub async fn delete_comment(&self, user_id: &str, id: Uuid) -> Result<()> {
        let id = id.to_string();
        let (comment, thread, opened) = self.known_comment(user_id, &id).await?;
        if comment.author_id.as_deref() != Some(user_id) && opened.role < Role::Manager {
            return Err(AppError::MemoNotAllowed);
        }
        let mut transaction = self.database.begin().await?;
        forget(&mut transaction, &thread.page_id, "commentId", &id).await?;
        sqlx::query!("DELETE FROM memo_comment WHERE id = ?", id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query!(
            "DELETE FROM memo_thread WHERE id = ? AND kind = 'comment' AND NOT EXISTS (SELECT 1 FROM memo_comment WHERE thread_id = memo_thread.id)",
            thread.id
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        self.live.talked(page_of(&thread), &thread.id);
        Ok(())
    }

    pub async fn delete_thread(&self, user_id: &str, id: Uuid) -> Result<()> {
        let (thread, opened) = self.known_thread(user_id, &id.to_string(), Role::Commenter).await?;
        if thread.created_by.as_deref() != Some(user_id) && opened.role < Role::Manager {
            return Err(AppError::MemoNotAllowed);
        }
        let mut transaction = self.database.begin().await?;
        forget(&mut transaction, &thread.page_id, "threadId", &thread.id).await?;
        sqlx::query!("DELETE FROM memo_thread WHERE id = ?", thread.id)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        self.live.talked(page_of(&thread), &thread.id);
        Ok(())
    }

    /// Ends a thread or begins it again. A suggestion that is accepted goes into the text.
    pub async fn settle_thread(&self, user: &User, id: Uuid, change: ThreadChange) -> Result<Thread> {
        let (thread, opened) = self.known_thread(&user.id, &id.to_string(), Role::Commenter).await?;
        let is_suggestion = thread.kind == ThreadKind::Suggestion;
        let (is_resolved, outcome) = match (change.is_resolved, change.outcome) {
            (Some(is_resolved), None) if !is_suggestion => (is_resolved, None),
            // What is in the text already does not go away with this.
            (Some(false), None) if thread.outcome != Some(Outcome::Accepted) => (false, None),
            (None, Some(outcome)) if is_suggestion => (true, Some(outcome)),
            (None, None) => return Err(AppError::invalid_field("isResolved", Reason::Required)),
            _ => return Err(AppError::invalid_field("outcome", Reason::InvalidValue)),
        };
        if is_suggestion {
            let is_own = thread.created_by.as_deref() == Some(&user.id) && outcome != Some(Outcome::Accepted);
            if !is_own && opened.role < Role::Editor {
                return Err(AppError::MemoNotAllowed);
            }
            if thread.is_resolved && outcome.is_some() && thread.outcome != outcome {
                return Err(AppError::MemoConflict);
            }
        }
        if thread.is_resolved == is_resolved {
            return self.read_thread(&thread.id).await;
        }
        if outcome == Some(Outcome::Accepted) {
            let proposal = self.read_thread(&thread.id).await?.suggestion;
            let Json(proposal) = proposal.ok_or(AppError::MemoCommentNotFound)?;
            let place = (id, thread.block_id.clone());
            self.carry_out_suggestion(&user.id, page_of(&thread), place, proposal).await?;
        }
        let mut transaction = self.database.begin().await?;
        sqlx::query!(
            "UPDATE memo_thread SET resolved_at = ?, resolved_by = ?, outcome = ? WHERE id = ?",
            is_resolved.then(Timestamp::now),
            is_resolved.then_some(&user.id),
            outcome,
            thread.id
        )
        .execute(&mut *transaction)
        .await?;
        let mut speaker = Speaker {
            connection: &mut transaction,
            page_id: &thread.page_id,
            owner_id: &opened.space.user_id,
            user_id: &user.id,
        };
        let author = thread
            .created_by
            .as_deref()
            .filter(|author| outcome.is_some() && *author != user.id);
        let notification = match author {
            Some(author) => {
                let data = json!({ "threadId": thread.id, "blockId": thread.block_id, "outcome": outcome });
                speaker.tell(author, Kind::Suggestion, data).await?
            }
            None => None,
        };
        transaction.commit().await?;
        self.live.talked(page_of(&thread), &thread.id);
        self.tell_of(notification.as_slice());
        self.read_thread(&thread.id).await
    }

    /// Answers a comment with a sign, or takes it back.
    pub async fn react(&self, user: &User, id: Uuid, emoji: &str, is_there: bool) -> Result<Thread> {
        if emoji.is_empty() || emoji.len() > MAX_EMOJI_BYTES || emoji.chars().any(|letter| letter.is_control() || letter.is_whitespace()) {
            return Err(AppError::invalid_field("emoji", Reason::InvalidValue));
        }
        let id = id.to_string();
        let (comment, thread, opened) = self.known_comment(&user.id, &id).await?;
        let mut transaction = self.database.begin().await?;
        let changed = if is_there {
            let count = sqlx::query_scalar!("SELECT COUNT(*) FROM memo_reaction WHERE comment_id = ?", id);
            if count.fetch_one(&mut *transaction).await? >= MAX_REACTIONS {
                return Err(AppError::MemoLimitReached);
            }
            let added = sqlx::query!(
                "INSERT INTO memo_reaction (comment_id, user_id, emoji, created_at) VALUES (?, ?, ?, ?) ON DUPLICATE KEY UPDATE emoji = memo_reaction.emoji",
                id,
                user.id,
                emoji,
                Timestamp::now()
            );
            added.execute(&mut *transaction).await?.rows_affected()
        } else {
            let taken = sqlx::query!(
                "DELETE FROM memo_reaction WHERE comment_id = ? AND user_id = ? AND emoji = ?",
                id,
                user.id,
                emoji
            );
            taken.execute(&mut *transaction).await?.rows_affected()
        };
        let mut notification = None;
        let author = comment
            .author_id
            .as_deref()
            .filter(|author| is_there && changed == 1 && *author != user.id);
        if let Some(author) = author {
            let mut speaker = Speaker {
                connection: &mut transaction,
                page_id: &thread.page_id,
                owner_id: &opened.space.user_id,
                user_id: &user.id,
            };
            if !speaker.has_reacted(author, &id).await? {
                let text = shown(&comment.text);
                let data = json!({ "threadId": thread.id, "commentId": id, "blockId": thread.block_id, "emoji": emoji, "text": text });
                notification = speaker.tell(author, Kind::Reaction, data).await?;
            }
        }
        transaction.commit().await?;
        if changed > 0 {
            self.live.talked(page_of(&thread), &thread.id);
        }
        self.tell_of(notification.as_slice());
        self.read_thread(&thread.id).await
    }
}

fn page_of(thread: &Known) -> Uuid {
    Uuid::parse_str(&thread.page_id).unwrap_or_default()
}

/// The beginning of a comment, for whoever hears of it.
fn shown(text: &str) -> String {
    truncated(text, SHOWN_CHARS)
}

/// Those among some users whom nobody can call.
async fn muted(connection: &mut MySqlConnection, ids: &HashSet<String>) -> sqlx::Result<HashSet<String>> {
    let muted = sqlx::query_scalar!(
        "SELECT user_id FROM memo_space WHERE JSON_EXTRACT(settings, '$.mutesMentions') = TRUE
           AND user_id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS called)",
        Json(ids)
    );
    Ok(muted.fetch_all(connection).await?.into_iter().collect())
}

/// Takes away the notifications about something that is not there anymore, because they show what it said.
async fn forget(connection: &mut MySqlConnection, page_id: &str, name: &str, id: &str) -> sqlx::Result<()> {
    sqlx::query!(
        "DELETE FROM memo_notification WHERE page_id = ? AND JSON_UNQUOTE(JSON_EXTRACT(data, CONCAT('$.', ?))) = ?",
        page_id,
        name,
        id
    )
    .execute(connection)
    .await?;
    Ok(())
}

impl Speaker<'_> {
    async fn start(mut self, new: &NewThread, proposal: Option<&Proposal>) -> Result<Notifications> {
        let id = new.id.to_string();
        let known = sqlx::query!("SELECT page_id, created_by FROM memo_thread WHERE id = ? FOR UPDATE", id);
        if let Some(known) = known.fetch_optional(&mut *self.connection).await? {
            let is_same = known.page_id == self.page_id && known.created_by.as_deref() == Some(self.user_id);
            return if is_same { Ok(Vec::new()) } else { Err(AppError::MemoIdTaken) };
        }
        let count = sqlx::query_scalar!("SELECT COUNT(*) FROM memo_thread WHERE page_id = ?", self.page_id);
        if count.fetch_one(&mut *self.connection).await? >= MAX_THREADS {
            return Err(AppError::MemoLimitReached);
        }
        let kind = if proposal.is_some() {
            ThreadKind::Suggestion
        } else {
            ThreadKind::Comment
        };
        sqlx::query!(
            "INSERT INTO memo_thread (id, page_id, kind, block_id, property_id, anchor, suggestion, created_by, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            id,
            self.page_id,
            kind,
            new.block_id,
            new.property_id.map(|id| id.to_string()),
            new.anchor.as_ref().map(Json),
            proposal.map(Json),
            self.user_id,
            Timestamp::now()
        )
        .execute(&mut *self.connection)
        .await?;
        let place = (&*id, new.block_id.as_deref());
        let kind = if proposal.is_some() { Kind::Suggestion } else { Kind::Comment };
        if let Some(comment) = &new.comment {
            return self.say(place, comment, kind).await;
        }
        let audience = self.audience(&id, "", kind).await?;
        Ok(self.notify(place, ("", ""), audience).await?)
    }

    /// Adds a comment to a thread. Doing it again with the same name changes nothing.
    async fn say(&mut self, place: (&str, Option<&str>), new: &NewComment, kind: Kind) -> Result<Notifications> {
        let id = new.id.to_string();
        let known = sqlx::query!("SELECT thread_id, author_id FROM memo_comment WHERE id = ? FOR UPDATE", id);
        if let Some(known) = known.fetch_optional(&mut *self.connection).await? {
            let is_same = known.thread_id == place.0 && known.author_id.as_deref() == Some(self.user_id);
            return if is_same { Ok(Vec::new()) } else { Err(AppError::MemoIdTaken) };
        }
        let count = sqlx::query_scalar!("SELECT COUNT(*) FROM memo_comment WHERE thread_id = ?", place.0);
        if count.fetch_one(&mut *self.connection).await? >= MAX_COMMENTS {
            return Err(AppError::MemoLimitReached);
        }
        // Those who are here already have to be known before the new one counts.
        let audience = self.audience(place.0, &new.text, kind).await?;
        sqlx::query!(
            "INSERT INTO memo_comment (id, thread_id, author_id, text, created_at) VALUES (?, ?, ?, ?, ?)",
            id,
            place.0,
            self.user_id,
            new.text,
            Timestamp::now()
        )
        .execute(&mut *self.connection)
        .await?;
        self.keep_files(&new.text).await?;
        let author = sqlx::query_scalar!("SELECT name FROM user WHERE id = ?", self.user_id);
        let author = json!({ "id": self.user_id, "name": author.fetch_one(&mut *self.connection).await? });
        let details = json!({ "comment": { "id": id, "threadId": place.0, "blockId": place.1, "text": new.text, "author": author } });
        webhook::announce(self.connection, self.page_id, webhook::Event::Commented, details).await?;
        Ok(self.notify(place, (&id, &new.text), audience).await?)
    }

    /// Lets files stay that a comment shows. Only those of the same space can be shown.
    async fn keep_files(&mut self, text: &str) -> sqlx::Result<()> {
        let files = files_in(text);
        if files.is_empty() {
            return Ok(());
        }
        let files = Json(files);
        sqlx::query!(
            "INSERT IGNORE INTO memo_file_page (file_id, page_id)
             SELECT file.id, page.id FROM memo_page AS page JOIN memo_file AS file ON file.space_id = page.space_id
             JOIN JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS named ON named.id = file.id
             WHERE page.id = ? AND (file.detached_at IS NOT NULL OR page.space_id = (SELECT id FROM memo_space WHERE user_id = ?))",
            files,
            self.page_id,
            self.user_id
        )
        .execute(&mut *self.connection)
        .await?;
        sqlx::query!(
            "UPDATE memo_file SET detached_at = NULL WHERE id IN (SELECT file_id FROM memo_file_page WHERE page_id = ?)
               AND id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS named)",
            self.page_id,
            files
        )
        .execute(&mut *self.connection)
        .await?;
        Ok(())
    }

    /// Everybody who may see the page, except for the one who speaks.
    async fn others(&mut self) -> sqlx::Result<HashSet<String>> {
        let mut others: HashSet<_> = members_of(self.connection, self.page_id).await?.into_iter().collect();
        others.insert(self.owner_id.to_owned());
        others.remove(self.user_id);
        Ok(others)
    }

    /// Those among some users whom a text calls, and who let themselves be called.
    async fn called(&mut self, text: &str, others: &HashSet<String>) -> sqlx::Result<HashSet<String>> {
        let names: HashSet<_> = targets(text, USER_ADDRESS).collect();
        if names.is_empty() {
            return Ok(HashSet::new());
        }
        let mut called = others.clone();
        if !names.contains(EVERYBODY) {
            called.retain(|id| names.contains(&**id));
        }
        let muted = muted(self.connection, &called).await?;
        called.retain(|id| !muted.contains(id));
        Ok(called)
    }

    /// What the users have chosen for this page.
    async fn choices(&mut self) -> sqlx::Result<HashMap<String, Notify>> {
        let chosen = sqlx::query!(
            r#"SELECT user_id, notify AS "notify!: Notify" FROM memo_page_state WHERE page_id = ? AND notify IS NOT NULL"#,
            self.page_id
        );
        let chosen = chosen.fetch_all(&mut *self.connection).await?;
        let mut chosen: HashMap<_, _> = chosen.into_iter().map(|row| (row.user_id, row.notify)).collect();
        chosen.entry(self.owner_id.to_owned()).or_insert(Notify::All);
        Ok(chosen)
    }

    /// Decides who hears of a new comment, and as what.
    async fn audience(&mut self, thread_id: &str, text: &str, kind: Kind) -> sqlx::Result<Vec<(String, Kind)>> {
        let others = self.others().await?;
        if others.is_empty() {
            return Ok(Vec::new());
        }
        let called = self.called(text, &others).await?;
        let choices = self.choices().await?;
        let present = sqlx::query_scalar!(
            r#"SELECT created_by AS "id!" FROM memo_thread WHERE id = ? AND created_by IS NOT NULL
               UNION SELECT author_id FROM memo_comment WHERE thread_id = ? AND author_id IS NOT NULL"#,
            thread_id,
            thread_id
        );
        let present: HashSet<_> = present.fetch_all(&mut *self.connection).await?.into_iter().collect();
        let audience = others.into_iter().filter_map(|id| {
            let notify = choices.get(&id).copied().unwrap_or(Notify::Replies);
            let kind = kind_for(notify, called.contains(&id), present.contains(&id), kind)?;
            Some((id, kind))
        });
        Ok(audience.collect())
    }

    /// Those whom a comment calls now, and has not called before.
    async fn called_anew(&mut self, before: &str, after: &str) -> sqlx::Result<Vec<(String, Kind)>> {
        let others = self.others().await?;
        let known = self.called(before, &others).await?;
        let called = self.called(after, &others).await?;
        let choices = self.choices().await?;
        let new = called
            .into_iter()
            .filter(|id| !known.contains(id) && choices.get(id) != Some(&Notify::None));
        Ok(new.map(|id| (id, Kind::Mention)).collect())
    }

    async fn notify(
        &mut self,
        (thread_id, block_id): (&str, Option<&str>),
        (comment_id, text): (&str, &str),
        audience: Vec<(String, Kind)>,
    ) -> sqlx::Result<Notifications> {
        let comment_id = (!comment_id.is_empty()).then_some(comment_id);
        let data = json!({ "threadId": thread_id, "commentId": comment_id, "blockId": block_id, "text": shown(text) });
        let mut notifications = Vec::new();
        for (user_id, kind) in audience {
            let id = self.insert(&user_id, kind, data.clone()).await?;
            notifications.push((user_id, id));
        }
        Ok(notifications)
    }

    /// Tells one user of something that concerns what they have said, if they still see the page and want to know.
    async fn tell(&mut self, user_id: &str, kind: Kind, data: Value) -> sqlx::Result<Option<(String, u64)>> {
        let wants = self.choices().await?.get(user_id).is_none_or(|notify| *notify >= Notify::Replies);
        if !wants || !self.others().await?.contains(user_id) {
            return Ok(None);
        }
        Ok(Some((user_id.to_owned(), self.insert(user_id, kind, data).await?)))
    }

    async fn insert(&mut self, user_id: &str, kind: Kind, data: Value) -> sqlx::Result<u64> {
        let new = NewNotification {
            user_id,
            kind,
            actor_id: Some(self.user_id),
            page_id: Some(self.page_id),
            schedule_id: None,
            data,
        };
        new.insert(self.connection).await
    }

    /// Whether somebody has not read yet that the user has reacted to their comment. Another sign is nothing new then.
    async fn has_reacted(&mut self, author_id: &str, comment_id: &str) -> sqlx::Result<bool> {
        let known = sqlx::query_scalar!(
            "SELECT 1 FROM memo_notification WHERE user_id = ? AND archived_at IS NULL AND read_at IS NULL AND kind = 'reaction' AND actor_id = ?
               AND JSON_UNQUOTE(JSON_EXTRACT(data, '$.commentId')) = ? LIMIT 1",
            author_id,
            self.user_id,
            comment_id
        );
        Ok(known.fetch_optional(&mut *self.connection).await?.is_some())
    }
}

/// A place where some users were named, and by whom.
pub(super) struct Naming<'a> {
    pub page_id: &'a str,
    pub owner_id: &'a str,
    pub user_id: &'a str,
}

impl Naming<'_> {
    /// Tells those who may see the page that somebody has named them there.
    pub async fn tell(
        &self,
        connection: &mut MySqlConnection,
        kind: Kind,
        named: impl IntoIterator<Item = (String, Value)>,
    ) -> sqlx::Result<Notifications> {
        let mut speaker = Speaker {
            connection,
            page_id: self.page_id,
            owner_id: self.owner_id,
            user_id: self.user_id,
        };
        let mut others = speaker.others().await?;
        let choices = speaker.choices().await?;
        if kind == Kind::Mention {
            let muted = muted(speaker.connection, &others).await?;
            others.retain(|id| !muted.contains(id));
        }
        let mut told = HashSet::new();
        let mut notifications = Vec::new();
        for (id, data) in named {
            let ids = if id == EVERYBODY {
                others.iter().cloned().collect()
            } else {
                vec![id]
            };
            for id in ids {
                let is_wanted = others.contains(&id) && choices.get(&id) != Some(&Notify::None);
                if is_wanted && told.insert(id.clone()) {
                    let notification = speaker.insert(&id, kind, data.clone()).await?;
                    notifications.push((id, notification));
                }
            }
        }
        Ok(notifications)
    }
}

/// Notes whom the text of a page calls, and tells those whom it did not call there before.
pub(super) async fn write_mentions(
    connection: &mut MySqlConnection,
    naming: &Naming<'_>,
    mentions: &BTreeSet<(String, String)>,
    text_of: impl Fn(&str) -> String,
) -> sqlx::Result<Notifications> {
    let known = sqlx::query!("SELECT block_id, user_id FROM memo_mention WHERE page_id = ?", naming.page_id);
    let known = known.fetch_all(&mut *connection).await?;
    let known: BTreeSet<_> = known.into_iter().map(|row| (row.block_id, row.user_id)).collect();
    if known == *mentions {
        return Ok(Vec::new());
    }
    for (block_id, user_id) in known.difference(mentions) {
        sqlx::query!(
            "DELETE FROM memo_mention WHERE page_id = ? AND block_id = ? AND user_id = ?",
            naming.page_id,
            block_id,
            user_id
        )
        .execute(&mut *connection)
        .await?;
    }
    let mut new = Vec::new();
    for (block_id, user_id) in mentions.difference(&known) {
        sqlx::query!(
            "INSERT INTO memo_mention (page_id, block_id, user_id) VALUES (?, ?, ?)",
            naming.page_id,
            block_id,
            user_id
        )
        .execute(&mut *connection)
        .await?;
        new.push((user_id.clone(), json!({ "blockId": block_id, "text": shown(&text_of(block_id)) })));
    }
    naming.tell(connection, Kind::Mention, new).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_whom_a_text_calls() {
        let text = "[@김서연](/app/u/abc-1) 그리고 [@모두](</app/u/all>), [글](/app/p/abc), /app/u/";
        assert_eq!(targets(text, USER_ADDRESS).collect::<Vec<_>>(), ["abc-1", "all"]);
        let file = Uuid::new_v4();
        assert_eq!(
            files_in(&format!("![사진](/app/f/{file}) [x](/app/f/x)")),
            HashSet::from([file.to_string()])
        );
    }

    #[test]
    fn tells_everybody_what_they_want_to_hear() {
        let cases = [
            (Notify::All, false, false, Some(Kind::Comment)),
            (Notify::All, true, true, Some(Kind::Mention)),
            (Notify::Replies, false, false, None),
            (Notify::Replies, false, true, Some(Kind::Reply)),
            (Notify::Mentions, false, true, None),
            (Notify::Mentions, true, false, Some(Kind::Mention)),
            (Notify::None, true, true, None),
        ];
        for (notify, is_called, takes_part, kind) in cases {
            assert_eq!(
                kind_for(notify, is_called, takes_part, Kind::Comment),
                kind,
                "{notify:?} {is_called} {takes_part}"
            );
        }
    }
}
