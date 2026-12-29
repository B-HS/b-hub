//! What a page has to do with other parts of the hub, such as an event in the calendar. All of that stays where it is, and only what it
//! was called is noted here. Whoever makes a connection is the only one who ever sees it, also when others read the page.

use std::collections::HashMap;

use chrono::NaiveDate;
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::{MySqlConnection, MySqlPool, types::Json};
use uuid::Uuid;

use super::{Memo, access::Role, live::LiveEvent, page::Icon, space::Space};
use crate::{
    calendar::{CalendarEvent, Move, Moved, Schedule},
    error::{AppError, Result, is_duplicate, retry_locked},
    time::Timestamp,
};

/// How many connections of one user a page may have.
const MAX_OF_PAGE: i64 = 200;
const MAX_TARGETS: usize = 500;
const MAX_TARGET_CHARS: usize = 255;
const MAX_TITLE_CHARS: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum TargetKind {
    Event,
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
    title: String,
    created_at: Timestamp,
}

impl Target {
    fn kind(&self) -> TargetKind {
        match self {
            Self::Event { .. } => TargetKind::Event,
        }
    }

    fn new(kind: TargetKind, target: String, occurrence_date: Option<NaiveDate>) -> Self {
        match kind {
            TargetKind::Event => Self::Event {
                uid: target,
                occurrence_date,
            },
        }
    }

    /// How it is stored.
    fn parts(&self) -> (String, Option<NaiveDate>) {
        match self {
            Self::Event { uid, occurrence_date } => (uid.clone(), *occurrence_date),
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

fn short(title: &str) -> String {
    title.chars().take(MAX_TITLE_CHARS).collect()
}

impl Memo {
    /// Whether the user wants to see the calendar here. Nobody has to say so who has used it before.
    pub async fn calendar_use(&self, user_id: &str) -> Result<CalendarUse> {
        let settings = self.settings(user_id).await?;
        let state = match settings.shows_calendar {
            Some(true) => CalendarState::On,
            Some(false) => CalendarState::Off,
            None if self.calendar.is_used(user_id).await? => CalendarState::On,
            None => CalendarState::Ask,
        };
        let time_zone = self.calendar.zone(user_id).await?.name().to_owned();
        Ok(CalendarUse { state, time_zone })
    }

    /// Finds what the target is called, and writes it the way it is stored.
    async fn known(&self, user_id: &str, target: Target) -> Result<(Target, String)> {
        match target {
            Target::Event { uid, occurrence_date } => {
                let event = self.calendar.event(user_id, &uid).await?;
                let zone = self.calendar.zone(user_id).await?;
                let is_recurring = event.content.rrule.is_some();
                let (uid, title) = (event.uid.clone(), event.content.summary.clone());
                event.occurrence(occurrence_date, zone).ok_or(AppError::CalendarEventNotFound)?;
                let occurrence_date = occurrence_date.filter(|_| is_recurring);
                Ok((Target::Event { uid, occurrence_date }, title))
            }
        }
    }

    pub async fn connect(&self, user_id: &str, page_id: Uuid, new: NewConnection) -> Result<Connection> {
        let page_id = page_id.to_string();
        self.open(user_id, &page_id, Role::Viewer).await?;
        let (target, title) = self.known(user_id, new.target).await?;
        let id = retry_locked(|| self.store_connection(user_id, &page_id, new.id, &target, &title)).await?;
        let id = id.ok_or(AppError::MemoLimitReached)?;
        let rows = self.connection_rows(user_id, &page_id).await?;
        let row = rows.into_iter().find(|row| row.id == id).ok_or(AppError::MemoIdTaken)?;
        self.tell_of_connection(user_id, &page_id);
        let shown = self.show(user_id, vec![row]).await?;
        shown.into_iter().next().ok_or(AppError::MemoConnectionNotFound)
    }

    /// Returns the connection that there is now, which may be an older one with the same target. There is none when the page is full.
    async fn store_connection(&self, user_id: &str, page_id: &str, id: Uuid, target: &Target, title: &str) -> sqlx::Result<Option<String>> {
        let mut transaction = self.database.begin().await?;
        let space = Space::lock(&mut transaction, user_id).await?;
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
            "INSERT INTO memo_connection (id, space_id, page_id, kind, target, occurrence_date, title) VALUES (?, ?, ?, ?, ?, ?, ?)",
            id,
            space.id,
            page_id,
            target.kind(),
            name,
            occurrence_date,
            short(title)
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
                      connection.occurrence_date, connection.title, connection.created_at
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
    async fn show(&self, user_id: &str, rows: Vec<Row>) -> Result<Vec<Connection>> {
        let names = |kind| {
            rows.iter()
                .filter(move |row| row.kind == kind)
                .map(|row| &*row.target)
                .collect::<Vec<_>>()
        };
        let (events, zone) = self.calendar.events_named(user_id, &names(TargetKind::Event)).await?;
        let events: HashMap<_, _> = events.into_iter().map(|event| (event.uid.clone(), event)).collect();
        let show = |row: Row| {
            let (title, detail) = match row.kind {
                TargetKind::Event => {
                    let event = events.get(&row.target);
                    let title = event.map(|event| event.content.summary.clone());
                    let occurrence = event.and_then(|event| event.clone().occurrence(row.occurrence_date, zone));
                    (title, occurrence.map(Detail::from))
                }
            };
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
