//! What a page has to do with other parts of the hub, such as an event in the calendar. All of that stays where it is, and only what it
//! was called is noted here. Whoever makes a connection is the only one who ever sees it, also when others read the page.

use std::collections::HashMap;

use chrono::NaiveDate;
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{MySqlConnection, MySqlPool, types::Json};
use uuid::Uuid;

use super::{
    Memo, Neighbors, NewWrittenPage,
    access::Role,
    blog_file::MissingFile,
    document::{Document, Titles, drop_files, keep_public, link, quoted, replace_files, shown_files, to_markdown},
    live::LiveEvent,
    page::{Icon, NewPage, Page},
    space::Space,
};
use crate::{
    blog::{BasedOn, NewPost, PostLabel},
    calendar::{CalendarEvent, Move, Moved, Schedule},
    drive::Asset,
    error::{AppError, Result, is_duplicate, retry_locked},
    extract::Reason,
    mail::{EmailAddress, MessageSummary, text_of_html},
    time::Timestamp,
    trender::ArticleLabel,
};

/// How many connections of one user a page may have.
const MAX_OF_PAGE: i64 = 200;
const MAX_TARGETS: usize = 500;
const MAX_TARGET_CHARS: usize = 255;
const MAX_TITLE_CHARS: usize = 1000;
/// Longer names of messages are not noted. Those are only for finding a message again.
const MAX_REFERENCE_CHARS: usize = 500;
/// How much of a message comes along.
const MAX_MAIL_CHARS: usize = 20_000;
/// How much of an article comes along. Whoever wants to read all of it goes there.
const MAX_ARTICLE_CHARS: usize = 2000;
const MAX_POST_TITLE_CHARS: usize = 255;
const MAX_POST_CHARS: usize = 300_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum TargetKind {
    Event,
    Mail,
    Article,
    /// A file in the drive. Those that are written into a page are something else.
    File,
    /// A post of the blog that was made of the page.
    Post,
}

/// What a page is connected to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Validate)]
#[serde(tag = "kind", rename_all = "lowercase", rename_all_fields = "camelCase")]
#[garde(allow_unvalidated)]
pub enum Target {
    Event {
        #[garde(length(chars, min = 1, max = MAX_TARGET_CHARS))]
        uid: String,
        /// The day on which one repetition begins. Without it, all of them are meant.
        #[serde(default)]
        occurrence_date: Option<NaiveDate>,
    },
    Mail {
        message_id: i32,
    },
    Article {
        article_id: i64,
    },
    File {
        asset_id: i32,
    },
    Post {
        post_id: i32,
    },
}

/// The client chooses the id, so that sending it again does not connect the page twice.
#[derive(Debug, Deserialize, Validate)]
pub struct NewConnection {
    #[garde(skip)]
    id: Uuid,
    #[serde(flatten)]
    #[garde(dive)]
    target: Target,
}

/// Asks which pages are connected to some of what a list shows.
#[derive(Debug, Deserialize, Validate)]
pub struct ConnectionQuery {
    #[garde(skip)]
    kind: TargetKind,
    #[garde(length(min = 1, max = MAX_TARGETS), inner(length(chars, max = MAX_TARGET_CHARS)))]
    targets: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    id: String,
    page_id: String,
    #[serde(flatten)]
    target: Target,
    /// What it is called now, or what it was called before it was gone.
    title: String,
    /// Missing when it is gone, or when the user may not see it anymore.
    detail: Option<Detail>,
    created_at: Timestamp,
}

/// What there is to see of the other end.
#[derive(Debug, Serialize)]
#[serde(untagged)]
enum Detail {
    Event(EventDetail),
    Mail(MailDetail),
    Article(ArticleLabel),
    File(FileDetail),
    Post(PostLabel),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct EventDetail {
    #[serde(flatten)]
    schedule: Schedule,
    is_all_day: bool,
    is_recurring: bool,
    location: Option<String>,
    color: Option<String>,
    group_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MailDetail {
    account_id: i32,
    thread_id: Option<String>,
    from: Option<EmailAddress>,
    snippet: Option<String>,
    is_read: bool,
    has_attachments: bool,
    received_at: Option<Timestamp>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FileDetail {
    mime_type: String,
    /// What it is for people, such as `image`.
    #[serde(rename = "type")]
    kind: String,
    size_bytes: i64,
    folder_id: Option<String>,
    thumbnail: Option<String>,
}

/// Makes a page of something, and connects the two. Without a title the page is called like what it comes from.
#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct NewClip {
    #[garde(dive)]
    page: NewPage,
    #[garde(dive)]
    target: Target,
    /// Whether what is written in a message comes along. Whoever may read the page reads it then.
    #[garde(skip)]
    #[serde(default)]
    includes_text: bool,
    /// Begins the page with something to do.
    #[garde(skip)]
    #[serde(default)]
    is_task: bool,
}

#[derive(Debug, Serialize)]
pub struct Clip {
    page: Page,
    connection: Connection,
}

/// Sends a page to the blog, where only its writers see it. The client chooses the id, so that sending it again does not make another.
#[derive(Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewBlogDraft {
    id: Uuid,
    /// Writes over what somebody has changed there since the last time.
    #[serde(default)]
    overwrites: bool,
    /// Makes another post, although there is one from the last time.
    #[serde(default)]
    is_new: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlogDraft {
    connection: Connection,
    /// How many files are missing there.
    missing_file_count: usize,
    missing_files: Vec<MissingFile>,
}

/// Something to connect a page to, as the other part of the hub has it.
struct Known {
    target: Target,
    title: String,
    reference: Option<String>,
}

/// A page that is connected to something, for those who look at the other end.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectedPage {
    id: String,
    #[serde(flatten)]
    target: Target,
    page: PageLabel,
}

#[derive(Debug, Serialize)]
struct PageLabel {
    id: String,
    title: String,
    icon: Option<Json<Icon>>,
}

/// Whether the calendar shows up among the memos.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarUse {
    state: CalendarState,
    /// Where the clocks of the events are.
    time_zone: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum CalendarState {
    On,
    Off,
    /// The user has never had an event, so clients ask first.
    Ask,
}

struct Row {
    id: String,
    page_id: String,
    kind: TargetKind,
    target: String,
    occurrence_date: Option<NaiveDate>,
    reference: Option<String>,
    title: String,
    created_at: Timestamp,
}

impl Row {
    /// The other end by its number, if it has one.
    fn number<T: std::str::FromStr>(&self, kind: TargetKind) -> Option<T> {
        self.target.parse().ok().filter(|_| self.kind == kind)
    }
}

impl Target {
    fn kind(&self) -> TargetKind {
        match self {
            Self::Event { .. } => TargetKind::Event,
            Self::Mail { .. } => TargetKind::Mail,
            Self::Article { .. } => TargetKind::Article,
            Self::File { .. } => TargetKind::File,
            Self::Post { .. } => TargetKind::Post,
        }
    }

    fn new(kind: TargetKind, target: String, occurrence_date: Option<NaiveDate>) -> Self {
        // Only numbers are stored for the others.
        let number = target.parse::<i64>().unwrap_or_default();
        let short = i32::try_from(number).unwrap_or_default();
        match kind {
            TargetKind::Event => Self::Event {
                uid: target,
                occurrence_date,
            },
            TargetKind::Mail => Self::Mail { message_id: short },
            TargetKind::Article => Self::Article { article_id: number },
            TargetKind::File => Self::File { asset_id: short },
            TargetKind::Post => Self::Post { post_id: short },
        }
    }

    /// How it is stored.
    fn parts(&self) -> (String, Option<NaiveDate>) {
        match self {
            Self::Event { uid, occurrence_date } => (uid.clone(), *occurrence_date),
            Self::Mail { message_id: id } | Self::File { asset_id: id } | Self::Post { post_id: id } => (id.to_string(), None),
            Self::Article { article_id } => (article_id.to_string(), None),
        }
    }
}

impl From<CalendarEvent> for Detail {
    fn from(event: CalendarEvent) -> Self {
        let content = event.content;
        Self::Event(EventDetail {
            schedule: Schedule::new(content.dtstart, content.dtend, content.is_all_day),
            is_all_day: content.is_all_day,
            is_recurring: content.rrule.is_some(),
            location: content.location,
            color: content.color,
            group_id: content.group_id,
        })
    }
}

impl From<MessageSummary> for Detail {
    fn from(message: MessageSummary) -> Self {
        Self::Mail(MailDetail {
            account_id: message.account_id,
            thread_id: message.thread_id,
            from: message.from_address.map(|address| address.0),
            snippet: message.snippet,
            is_read: message.is_read,
            has_attachments: message.has_attachments,
            received_at: message.received_at.or(message.sent_at),
        })
    }
}

impl From<Asset> for Detail {
    fn from(asset: Asset) -> Self {
        Self::File(FileDetail {
            mime_type: asset.mime_type,
            kind: asset.kind,
            size_bytes: asset.size_bytes,
            folder_id: asset.folder_id,
            thumbnail: asset.thumbnail,
        })
    }
}

fn short(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

/// The beginning of a text, which says that there is more.
fn beginning(text: &str, max_chars: usize) -> String {
    let beginning = short(text, max_chars);
    if beginning.len() < text.len() {
        format!("{beginning}…")
    } else {
        beginning
    }
}

fn by_id<K: Eq + std::hash::Hash, T>(items: Vec<T>, id: impl Fn(&T) -> K) -> HashMap<K, T> {
    items.into_iter().map(|item| (id(&item), item)).collect()
}

impl Memo {
    /// Whether the user wants to see the calendar here. Nobody has to say so who has used it before.
    pub async fn calendar_use(&self, user_id: &str) -> Result<CalendarUse> {
        let settings = self.settings(user_id).await?;
        let state = match settings.shows_calendar {
            Some(true) => CalendarState::On,
            Some(false) => CalendarState::Off,
            None if self.neighbors.calendar.is_used(user_id).await? => CalendarState::On,
            None => CalendarState::Ask,
        };
        let time_zone = self.neighbors.calendar.zone(user_id).await?.name().to_owned();
        Ok(CalendarUse { state, time_zone })
    }

    /// Finds what the target is called, and writes it the way it is stored.
    async fn known(&self, user_id: &str, target: Target) -> Result<Known> {
        let known = |target, title| Known {
            target,
            title,
            reference: None,
        };
        match target {
            Target::Event { uid, occurrence_date } => {
                let event = self.neighbors.calendar.event(user_id, &uid).await?;
                let zone = self.neighbors.calendar.zone(user_id).await?;
                let is_recurring = event.content.rrule.is_some();
                let (uid, title) = (event.uid.clone(), event.content.summary.clone());
                event.occurrence(occurrence_date, zone).ok_or(AppError::CalendarEventNotFound)?;
                let occurrence_date = occurrence_date.filter(|_| is_recurring);
                Ok(known(Target::Event { uid, occurrence_date }, title))
            }
            Target::Mail { message_id } => {
                let found = self.neighbors.mail.summaries(user_id, &[message_id]).await?;
                let message = found.into_iter().next().ok_or(AppError::MailMessageNotFound)?;
                let reference = message.message_id_header;
                Ok(Known {
                    reference: reference.filter(|name| name.chars().count() <= MAX_REFERENCE_CHARS),
                    ..known(target, message.subject.unwrap_or_default())
                })
            }
            Target::Article { article_id } => {
                let found = self.neighbors.trender.article_labels(&[article_id]).await?;
                let article = found.into_iter().next().ok_or(AppError::TrenderArticleNotFound)?;
                Ok(known(target, article.title))
            }
            Target::File { asset_id } => {
                let found = self.drive.assets_named(user_id, &[asset_id]).await?;
                let asset = found.into_iter().next().ok_or(AppError::DriveAssetNotFound)?;
                Ok(known(target, asset.original_name))
            }
            // Only sending a page there does this.
            Target::Post { .. } => Err(AppError::invalid_field("kind", Reason::InvalidValue)),
        }
    }

    pub async fn connect(&self, user_id: &str, page_id: Uuid, new: NewConnection) -> Result<Connection> {
        let page_id = page_id.to_string();
        self.open(user_id, &page_id, Role::Viewer).await?;
        let known = self.known(user_id, new.target).await?;
        self.connect_known(user_id, &page_id, new.id, &known).await
    }

    async fn connect_known(&self, user_id: &str, page_id: &str, id: Uuid, known: &Known) -> Result<Connection> {
        let id = retry_locked(|| self.store_connection(user_id, page_id, id, known)).await?;
        let id = id.ok_or(AppError::MemoLimitReached)?;
        let rows = self.connection_rows(user_id, page_id).await?;
        let row = rows.into_iter().find(|row| row.id == id).ok_or(AppError::MemoIdTaken)?;
        self.tell_of_connection(user_id, page_id);
        let shown = self.show(user_id, vec![row]).await?;
        shown.into_iter().next().ok_or(AppError::MemoConnectionNotFound)
    }

    /// Makes a page of a message, an article, a file or an event, and connects the two.
    pub async fn clip(&self, user_id: &str, new: NewClip) -> Result<Clip> {
        let NewClip { mut page, target, .. } = new;
        let known = self.known(user_id, target).await?;
        if page.title.trim().is_empty() {
            page.title = short(&known.title, MAX_TITLE_CHARS);
        }
        let mut text = Vec::new();
        if new.is_task {
            text.push(format!("- [ ] {}", quoted(&page.title).trim_start_matches("> ")));
        }
        match known.target {
            Target::Article { article_id } => {
                let article = self.neighbors.trender.article(article_id).await?;
                let content = article.content().map_or_else(String::new, text_of_html);
                text.push(quoted(&beginning(&content, MAX_ARTICLE_CHARS)));
                let label = self.neighbors.trender.article_labels(&[article_id]).await?.into_iter().next();
                let label = label.filter(|label| label.url.starts_with("https://") || label.url.starts_with("http://"));
                text.extend(label.map(|label| link(&label.source_value, &label.url)));
            }
            Target::Mail { message_id } if new.includes_text => {
                let message = self.neighbors.mail.message(user_id, message_id).await?;
                text.push(quoted(&beginning(&message.text(), MAX_MAIL_CHARS)));
            }
            _ => {}
        }
        text.retain(|part| !part.is_empty());
        let id = page.id;
        let page = self.create(user_id, NewWrittenPage::new(page, text.join("\n\n"))).await?;
        // Both have the same id, so everything is there once however often this is sent.
        let connection = self.connect_known(user_id, &page.id, id, &known).await?;
        Ok(Clip { page, connection })
    }

    /// Writes a page into a post that is not public, or into what is kept aside for one that is. Links to other pages and comments
    /// stay here. Its files come along, as copies that everybody can open.
    pub async fn send_to_blog(&self, user_id: &str, page_id: Uuid, new: NewBlogDraft) -> Result<BlogDraft> {
        let (page, opened) = self.open_page(user_id, &page_id.to_string(), Role::Viewer).await?;
        if !opened.is_own() {
            return Err(AppError::MemoNotAllowed);
        }
        let stored = self.stored(user_id, page_id).await?;
        let read = |state: &[u8], updates: &[Vec<u8>]| {
            let mut nodes = Document::load(state, updates)?.nodes();
            keep_public(&mut nodes, &Titles::new());
            Ok(nodes)
        };
        let mut nodes = stored.with(read).await?;
        let (files, missing_files) = self.open_files_for_blog(&opened.space, shown_files(&nodes)).await?;
        replace_files(&mut nodes, &files);
        let missing_file_count = drop_files(&mut nodes);
        let text = to_markdown(&nodes, &Titles::new());
        if text.chars().count() > MAX_POST_CHARS {
            return Err(AppError::MemoDocumentTooLarge);
        }
        let title = short(&page.title, MAX_POST_TITLE_CHARS);
        let rows = self.connection_rows(user_id, &page.id).await?;
        // The same request again has made its post already.
        let own = new.id.to_string();
        let last = rows.iter().rev().filter(|row| row.kind == TargetKind::Post);
        let last = last
            .clone()
            .find(|row| row.id == own)
            .or_else(|| last.clone().next().filter(|_| !new.is_new));
        let blog = &self.neighbors.blog;
        if let Some((row, post_id)) = last.and_then(|row| Some((row, row.number(TargetKind::Post)?)))
            && !blog.post_labels(&[post_id]).await?.is_empty()
        {
            let based_on = BasedOn::new(row.reference.clone().unwrap_or_default(), new.overwrites);
            let draft = blog.rewrite_draft(post_id, title.clone(), text, &based_on).await?;
            sqlx::query!(
                "UPDATE memo_connection SET reference = ?, title = ? WHERE id = ?",
                draft.revision(),
                title,
                row.id
            )
            .execute(&self.database)
            .await?;
            let id = row.id.clone();
            let row = self.connection_rows(user_id, &page.id).await?.into_iter().find(|row| row.id == id);
            let row = row.ok_or(AppError::MemoConnectionNotFound)?;
            self.tell_of_connection(user_id, &page.id);
            let shown = self.show(user_id, vec![row]).await?;
            let connection = shown.into_iter().next().ok_or(AppError::MemoConnectionNotFound)?;
            return Ok(BlogDraft {
                connection,
                missing_file_count,
                missing_files,
            });
        }
        let (post_id, revision) = blog.create_post(NewPost::draft(new.id, title.clone(), text)).await?.into_parts();
        let known = Known {
            target: Target::Post { post_id },
            title,
            reference: Some(revision),
        };
        let connection = self.connect_known(user_id, &page.id, new.id, &known).await?;
        Ok(BlogDraft {
            connection,
            missing_file_count,
            missing_files,
        })
    }

    /// Returns the connection that there is now, which may be an older one with the same target. There is none when the page is full.
    async fn store_connection(&self, user_id: &str, page_id: &str, id: Uuid, known: &Known) -> sqlx::Result<Option<String>> {
        let mut transaction = self.database.begin().await?;
        let space = Space::lock(&mut transaction, user_id).await?;
        let target = &known.target;
        let (name, occurrence_date) = target.parts();
        let same = sqlx::query_scalar!(
            "SELECT id FROM memo_connection WHERE space_id = ? AND kind = ? AND target = ? AND page_id = ? AND occurrence_date <=> ? LIMIT 1",
            space.id,
            target.kind(),
            name,
            page_id,
            occurrence_date
        );
        if let Some(same) = same.fetch_optional(&mut *transaction).await? {
            return Ok(Some(same));
        }
        let count = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM memo_connection WHERE page_id = ? AND space_id = ?",
            page_id,
            space.id
        );
        if count.fetch_one(&mut *transaction).await? >= MAX_OF_PAGE {
            return Ok(None);
        }
        let id = id.to_string();
        let inserted = sqlx::query!(
            "INSERT INTO memo_connection (id, space_id, page_id, kind, target, occurrence_date, reference, title)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            id,
            space.id,
            page_id,
            target.kind(),
            name,
            occurrence_date,
            known.reference,
            short(&known.title, MAX_TITLE_CHARS)
        );
        match inserted.execute(&mut *transaction).await {
            // Something else has this id. Whoever asked does not find it among what the page is connected to.
            Err(error) if !is_duplicate(&error) => return Err(error),
            _ => {}
        }
        transaction.commit().await?;
        Ok(Some(id))
    }

    async fn connection_rows(&self, user_id: &str, page_id: &str) -> sqlx::Result<Vec<Row>> {
        let rows = sqlx::query_as!(
            Row,
            r#"SELECT connection.id, connection.page_id, connection.kind AS "kind: TargetKind", connection.target,
                      connection.occurrence_date, connection.reference, connection.title, connection.created_at
               FROM memo_connection AS connection JOIN memo_space AS space ON space.id = connection.space_id
               WHERE connection.page_id = ? AND space.user_id = ? ORDER BY connection.created_at, connection.id"#,
            page_id,
            user_id
        );
        rows.fetch_all(&self.database).await
    }

    /// What the user has connected a page to.
    pub async fn connections(&self, user_id: &str, page_id: Uuid) -> Result<Vec<Connection>> {
        let page_id = page_id.to_string();
        self.open(user_id, &page_id, Role::Viewer).await?;
        let rows = self.connection_rows(user_id, &page_id).await?;
        self.show(user_id, rows).await
    }

    /// Looks up the other ends.
    async fn show(&self, user_id: &str, mut rows: Vec<Row>) -> Result<Vec<Connection>> {
        let Neighbors {
            blog,
            calendar,
            mail,
            trender,
        } = &self.neighbors;
        let mut messages = by_id(mail.summaries(user_id, &numbers(&rows, TargetKind::Mail)).await?, |message| {
            message.id
        });
        for row in &mut rows {
            let is_gone = row.number(TargetKind::Mail).is_some_and(|id: i32| !messages.contains_key(&id));
            if is_gone && let Some(id) = self.find_moved_message(user_id, row).await? {
                row.target = id.to_string();
                messages.extend(by_id(mail.summaries(user_id, &[id]).await?, |message| message.id));
            }
        }
        let uids: Vec<_> = rows
            .iter()
            .filter(|row| row.kind == TargetKind::Event)
            .map(|row| &*row.target)
            .collect();
        let (articles, files, posts) = (
            numbers(&rows, TargetKind::Article),
            numbers(&rows, TargetKind::File),
            numbers(&rows, TargetKind::Post),
        );
        let ((events, zone), articles, files, posts) = tokio::try_join!(
            calendar.events_named(user_id, &uids),
            trender.article_labels(&articles),
            self.drive.assets_named(user_id, &files),
            blog.post_labels(&posts)
        )?;
        let events = by_id(events, |event| event.uid.clone());
        let articles = by_id(articles, |article| article.id);
        let files = by_id(files, |file| file.id);
        let posts = by_id(posts, |post| post.id);
        let look_up = |row: &Row| -> Option<(String, Option<Detail>)> {
            let id: Option<i32> = row.target.parse().ok();
            Some(match row.kind {
                TargetKind::Event => {
                    let event = events.get(&row.target)?;
                    let occurrence = event.clone().occurrence(row.occurrence_date, zone);
                    (event.content.summary.clone(), occurrence.map(Detail::from))
                }
                TargetKind::Mail => {
                    let message = messages.get(&id?)?;
                    (message.subject.clone().unwrap_or_default(), Some(message.clone().into()))
                }
                TargetKind::Article => {
                    let article = articles.get(&row.target.parse().ok()?)?;
                    (article.title.clone(), Some(Detail::Article(article.clone())))
                }
                TargetKind::File => {
                    let file = files.get(&id?)?;
                    (file.original_name.clone(), Some(file.clone().into()))
                }
                TargetKind::Post => {
                    let post = posts.get(&id?)?;
                    (post.title.clone(), Some(Detail::Post(post.clone())))
                }
            })
        };
        let show = |row: Row| {
            let (title, detail) = look_up(&row).map_or((None, None), |(title, detail)| (Some(title), detail));
            Connection {
                id: row.id,
                page_id: row.page_id,
                title: title.unwrap_or(row.title),
                target: Target::new(row.kind, row.target, row.occurrence_date),
                detail,
                created_at: row.created_at,
            }
        };
        Ok(rows.into_iter().map(show).collect())
    }

    /// Finds a message that has another number now, and notes that. One that is gone is not looked for again.
    async fn find_moved_message(&self, user_id: &str, row: &Row) -> sqlx::Result<Option<i32>> {
        let Some(name) = &row.reference else {
            return Ok(None);
        };
        let id = self.neighbors.mail.id_of_named(user_id, name).await?;
        sqlx::query!(
            "UPDATE memo_connection SET target = COALESCE(?, target), reference = IF(?, reference, NULL) WHERE id = ?",
            id.map(|id| id.to_string()),
            id.is_some(),
            row.id
        )
        .execute(&self.database)
        .await?;
        Ok(id)
    }

    /// Finds the pages that the user has connected to something. Those in the trash do not count.
    pub async fn connected_pages(&self, user_id: &str, query: &ConnectionQuery) -> Result<Vec<ConnectedPage>> {
        let found = sqlx::query!(
            r#"SELECT connection.id, connection.target, connection.occurrence_date, page.id AS page_id, page.title,
                      page.icon AS "icon: Json<Icon>"
               FROM memo_connection AS connection JOIN memo_space AS space ON space.id = connection.space_id
               JOIN JSON_TABLE(?, '$[*]' COLUMNS (target varchar(255) COLLATE utf8mb4_bin PATH '$')) AS wanted ON wanted.target = connection.target
               JOIN memo_page AS page ON page.id = connection.page_id
               WHERE space.user_id = ? AND connection.kind = ? AND page.trashed_at IS NULL ORDER BY connection.created_at, connection.id"#,
            Json(&query.targets),
            user_id,
            query.kind
        );
        let found = found.fetch_all(&self.database).await?;
        // The page of somebody else may not be shared anymore.
        let ids = found.iter().filter_map(|row| Uuid::parse_str(&row.page_id).ok()).collect();
        let visible = self.visible_to(user_id, ids).await?;
        let is_visible = |id: &str| Uuid::parse_str(id).is_ok_and(|id| visible.contains(&id));
        let pages = found.into_iter().filter(|row| is_visible(&row.page_id)).map(|row| ConnectedPage {
            id: row.id,
            target: Target::new(query.kind, row.target, row.occurrence_date),
            page: PageLabel {
                id: row.page_id,
                title: row.title,
                icon: row.icon,
            },
        });
        Ok(pages.collect())
    }

    /// Only takes the connection away. Both ends stay as they are.
    pub async fn disconnect(&self, user_id: &str, id: Uuid) -> Result<()> {
        let id = id.to_string();
        let page_id = sqlx::query_scalar!(
            "SELECT connection.page_id FROM memo_connection AS connection JOIN memo_space AS space ON space.id = connection.space_id
             WHERE connection.id = ? AND space.user_id = ?",
            id,
            user_id
        );
        let page_id = page_id
            .fetch_optional(&self.database)
            .await?
            .ok_or(AppError::MemoConnectionNotFound)?;
        sqlx::query!("DELETE FROM memo_connection WHERE id = ?", id)
            .execute(&self.database)
            .await?;
        self.tell_of_connection(user_id, &page_id);
        Ok(())
    }

    fn tell_of_connection(&self, user_id: &str, page_id: &str) {
        self.live.send(
            user_id,
            &LiveEvent::Connected {
                page_id: page_id.to_owned(),
            },
        );
    }
}

fn numbers<T: std::str::FromStr>(rows: &[Row], kind: TargetKind) -> Vec<T> {
    rows.iter().filter_map(|row| row.number(kind)).collect()
}

/// Lets connections follow events that got another identifier or another day.
pub async fn follow_events(database: &MySqlPool, user_id: &str, moves: &[Move]) -> sqlx::Result<()> {
    if moves.is_empty() {
        return Ok(());
    }
    retry_locked(|| async {
        let mut transaction = database.begin().await?;
        let space_id = sqlx::query_scalar!("SELECT id FROM memo_space WHERE user_id = ? FOR UPDATE", user_id);
        if let Some(space_id) = space_id.fetch_optional(&mut *transaction).await? {
            for one in moves {
                follow(&mut transaction, &space_id, one).await?;
            }
        }
        transaction.commit().await
    })
    .await
}

async fn follow(connection: &mut MySqlConnection, space_id: &str, one: &Move) -> sqlx::Result<()> {
    let Move { from, to, moved, days, .. } = one;
    let (first, last) = match *moved {
        Moved::All => (None, None),
        Moved::One(date) => (Some(date), Some(date)),
        Moved::Following(date) => (Some(date), None),
    };
    // What was one of many is the only one now.
    let is_single = matches!(moved, Moved::One(_));
    sqlx::query!(
        "UPDATE memo_connection SET target = ?, occurrence_date = IF(?, NULL, occurrence_date + INTERVAL ? DAY)
         WHERE space_id = ? AND kind = 'event' AND target = ? AND occurrence_date IS NOT NULL
         AND (? IS NULL OR occurrence_date >= ?) AND (? IS NULL OR occurrence_date <= ?)",
        to,
        is_single,
        days,
        space_id,
        from,
        first,
        first,
        last,
        last
    )
    .execute(&mut *connection)
    .await?;
    if from == to {
        return Ok(());
    }
    if one.is_rest_gone {
        sqlx::query!(
            "UPDATE memo_connection SET target = ? WHERE space_id = ? AND kind = 'event' AND target = ? AND occurrence_date IS NULL",
            to,
            space_id,
            from
        )
        .execute(connection)
        .await?;
    } else if matches!(moved, Moved::Following(_)) {
        // The page is about all repetitions, and those are two events now.
        sqlx::query!(
            "INSERT INTO memo_connection (id, space_id, page_id, kind, target, title)
             SELECT UUID(), space_id, page_id, kind, ?, title FROM memo_connection
             WHERE space_id = ? AND kind = 'event' AND target = ? AND occurrence_date IS NULL",
            to,
            space_id,
            from
        )
        .execute(connection)
        .await?;
    }
    Ok(())
}
