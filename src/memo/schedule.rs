//! What happens at a certain time: reminders ring, and templates make rows. Reminders are part of dates, wherever somebody writes one.
//! What is here comes from there, and only knows in addition when it is next.

use std::{collections::HashMap, str::FromStr, time::Duration};

use chrono::{LocalResult, NaiveDateTime, NaiveTime, TimeDelta, TimeZone};
use chrono_tz::Tz;
use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::{MySqlConnection, types::Json};
use tokio::{select, time::sleep};
use uuid::Uuid;

use super::{
    Memo, NewWrittenPage,
    notification::{Kind, NewNotification},
    settings::Settings,
    source::Moment,
    space::Space,
    webhook,
};
use crate::{
    calendar::Recurrence,
    error::{AppError, Result, retry_locked},
    extract::Reason,
    time::Timestamp,
};

/// When reminders of whole days ring.
const MORNING: NaiveTime = NaiveTime::from_hms_opt(9, 0, 0).expect("there is such a time");
const MAX_BEFORE: TimeDelta = TimeDelta::days(366);
const MAX_SNOOZE: TimeDelta = TimeDelta::days(366);
/// Something earlier may be written in the meantime, also on another server while one takes over from the other.
const LONGEST_SLEEP: Duration = Duration::from_secs(30);
/// How long to wait when the database is away.
const PAUSE: Duration = Duration::from_secs(20);
const AT_ONCE: u32 = 100;
const MAX_LISTED: u32 = 500;

/// Lets a date tell somebody that it is there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "GivenReminder")]
pub struct Reminder {
    before: Before,
    alert: Alert,
    #[serde(skip_serializing_if = "Option::is_none")]
    repeat: Option<Recurrence>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum GivenReminder {
    /// Only how long before.
    Before(Before),
    Whole {
        #[serde(default)]
        before: Before,
        #[serde(default)]
        alert: Alert,
        #[serde(default)]
        repeat: Option<Recurrence>,
    },
}

/// A period as ISO 8601 writes it, such as `PT15M` or `P1D`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
struct Before(TimeDelta);

/// Alarms ring until somebody turns them off, even if the device is silent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Alert {
    #[default]
    Notification,
    Alarm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum ScheduleKind {
    Reminder,
    Template,
}

/// Where a reminder is written.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Origin {
    /// A block, and what the client calls the reminder in it.
    Block(String, String),
    Property(Uuid),
}

/// A reminder that somebody has written, with the date that it belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub origin: Origin,
    pub from: Moment,
    pub time_zone: Option<String>,
    pub reminder: Reminder,
}

/// Which reminders of a page are replaced.
#[derive(Clone, Copy, Debug)]
pub enum Part<'a> {
    Body,
    Properties(&'a [String]),
}

/// When something happens for the first time, and how it goes on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Timing {
    starts_at: Timestamp,
    zone: Tz,
    /// Whether it goes by the clock of the user, wherever they are. Reminders of whole days do.
    is_local: bool,
    repeat: Option<Recurrence>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    pub id: String,
    pub page_id: String,
    kind: ScheduleKind,
    alert: Alert,
    block_id: Option<String>,
    property_id: Option<String>,
    starts_at: Timestamp,
    time_zone: String,
    #[serde(serialize_with = "plainly")]
    repeat: Option<Json<Recurrence>>,
    /// Missing when it is over, or when somebody is done with it.
    next_at: Option<Timestamp>,
}

#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct TemplateRecurrence {
    /// When the first row is made.
    starts_at: Timestamp,
    #[garde(inner(custom(is_zone)))]
    #[serde(default)]
    time_zone: Option<String>,
    #[garde(dive)]
    repeat: Recurrence,
}

/// Something whose time has come.
struct Due {
    id: String,
    page_id: String,
    user_id: String,
    kind: ScheduleKind,
    alert: Alert,
    block_id: Option<String>,
    property_id: Option<String>,
    starts_at: Timestamp,
    time_zone: String,
    rule: Option<Json<Recurrence>>,
    next_at: Timestamp,
    /// Whether it still means something, because the page is there and the property belongs to it.
    is_alive: bool,
}

#[allow(clippy::ref_option, reason = "serde calls it like this")]
fn plainly<S: serde::Serializer>(rule: &Option<Json<Recurrence>>, serializer: S) -> Result<S::Ok, S::Error> {
    rule.as_ref().map(|rule| &rule.0).serialize(serializer)
}

fn is_zone(zone: &str, (): &()) -> garde::Result {
    if Tz::from_str(zone).is_ok() {
        Ok(())
    } else {
        Err(Reason::InvalidValue.into())
    }
}

impl Default for Before {
    fn default() -> Self {
        Self(TimeDelta::zero())
    }
}

impl TryFrom<String> for Before {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        const MISTAKE: &str = "not a period such as PT15M or P1D";
        let period = text.strip_prefix('P').ok_or(MISTAKE)?;
        let (days, rest) = period.split_once('T').unwrap_or((period, ""));
        let mut minutes: i64 = 0;
        let mut has_any = false;
        for (part, units) in [(days, [('W', 7 * 24 * 60), ('D', 24 * 60)]), (rest, [('H', 60), ('M', 1)])] {
            let mut part = part;
            for (unit, length) in units {
                if let Some((number, others)) = part.split_once(unit) {
                    let number: u32 = number.parse().map_err(|_| MISTAKE)?;
                    minutes = minutes.saturating_add(i64::from(number) * length);
                    part = others;
                    has_any = true;
                }
            }
            if !part.is_empty() && part != "0S" {
                return Err(MISTAKE);
            }
            has_any |= part == "0S";
        }
        let before = TimeDelta::try_minutes(minutes).filter(|before| has_any && *before <= MAX_BEFORE);
        before.map(Self).ok_or(MISTAKE)
    }
}

impl From<Before> for String {
    fn from(Before(before): Before) -> Self {
        let (days, minutes) = (before.num_days(), before.num_minutes() % (24 * 60));
        let (hours, minutes) = (minutes / 60, minutes % 60);
        match (days, hours, minutes) {
            (0, 0, _) => format!("PT{minutes}M"),
            (0, _, 0) => format!("PT{hours}H"),
            (0, ..) => format!("PT{hours}H{minutes}M"),
            (_, 0, 0) => format!("P{days}D"),
            (_, 0, _) => format!("P{days}DT{minutes}M"),
            (_, _, 0) => format!("P{days}DT{hours}H"),
            _ => format!("P{days}DT{hours}H{minutes}M"),
        }
    }
}

impl TryFrom<GivenReminder> for Reminder {
    type Error = &'static str;

    fn try_from(given: GivenReminder) -> Result<Self, Self::Error> {
        match given {
            GivenReminder::Before(before) => Ok(Self { before, ..Self::default() }),
            GivenReminder::Whole { before, alert, repeat } => {
                if repeat.as_ref().is_some_and(|repeat| repeat.validate().is_err()) {
                    return Err("the rule cannot be read");
                }
                Ok(Self { before, alert, repeat })
            }
        }
    }
}

impl Origin {
    /// Two pages may have a reminder of the same name, when one is a copy of the other.
    fn schedule_id(&self, page_id: &str) -> String {
        let name = match self {
            Self::Block(_, name) => format!("{page_id}/{name}"),
            Self::Property(id) => format!("{page_id}/{id}"),
        };
        id_of(&name)
    }
}

/// The name of something that is always the same for the same reason.
pub(super) fn id_of(reason: &str) -> String {
    let digest = Sha256::digest(reason);
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&digest[..16]);
    uuid::Builder::from_custom_bytes(bytes).into_uuid().to_string()
}

/// What a clock shows somewhere, as the moment that it is there. An hour that a clock skips begins when it goes on.
fn moment_of(local: NaiveDateTime, zone: Tz) -> Timestamp {
    let moment = match zone.from_local_datetime(&local) {
        LocalResult::Single(moment) | LocalResult::Ambiguous(moment, _) => moment.to_utc(),
        LocalResult::None => zone
            .from_local_datetime(&(local + TimeDelta::hours(1)))
            .earliest()
            .map_or_else(|| local.and_utc(), |moment| moment.to_utc()),
    };
    moment.into()
}

fn clock_at(moment: Timestamp, zone: Tz) -> NaiveDateTime {
    moment.utc().with_timezone(&zone).naive_local()
}

impl Timing {
    fn of(wanted: &Wanted, home: Tz) -> Option<Self> {
        let Before(before) = wanted.reminder.before;
        let (starts_at, zone, is_local) = match wanted.from {
            Moment::Day(day) => (moment_of(day.and_time(MORNING).checked_sub_signed(before)?, home), home, true),
            Moment::Time(time) => {
                let own = wanted.time_zone.as_ref().and_then(|zone| Tz::from_str(zone).ok());
                (time.utc().checked_sub_signed(before)?.into(), own.unwrap_or(home), false)
            }
        };
        Timestamp::checked(starts_at.utc()).ok().map(|starts_at| Self {
            starts_at,
            zone,
            is_local,
            repeat: wanted.reminder.repeat.clone(),
        })
    }

    /// Something that a user has given a rule for.
    pub(super) fn repeated(starts_at: Timestamp, zone: Tz, repeat: Recurrence) -> Self {
        Self {
            starts_at,
            zone,
            is_local: false,
            repeat: Some(repeat),
        }
    }

    /// When it happens next after a moment. It repeats at the same time of the day, whatever the clocks are set to.
    pub(super) fn next(&self, after: Timestamp) -> Option<Timestamp> {
        let Some(repeat) = &self.repeat else {
            return Some(self.starts_at).filter(|starts_at| *starts_at > after);
        };
        // Rules know whole seconds, and leave out what would begin before the first one.
        let shown = |moment| Timestamp::from(clock_at(moment, self.zone).and_utc()).whole_second();
        let rule = Recurrence {
            until: repeat.until.map(shown),
            ..repeat.clone()
        };
        let moments = rule.starts(shown(self.starts_at));
        let mut moments = moments.map(|shown| moment_of(shown.utc().naive_utc(), self.zone));
        moments
            .find(|moment| *moment > after)
            .filter(|moment| Timestamp::checked(moment.utc()).is_ok())
    }
}

/// Where the user is.
pub(super) async fn home(connection: &mut MySqlConnection, space_id: &str) -> sqlx::Result<Tz> {
    let settings = sqlx::query!(
        r#"SELECT settings AS "settings: Json<Settings>" FROM memo_space WHERE id = ?"#,
        space_id
    );
    Ok(settings.fetch_one(connection).await?.settings.0.time_zone.0)
}

/// Replaces the reminders of a part of a page. Those that are as before keep what has happened to them. Returns whether any is different.
pub(super) async fn write(
    connection: &mut MySqlConnection,
    space: &mut Space,
    page_id: &str,
    part: Part<'_>,
    wanted: &[Wanted],
) -> sqlx::Result<bool> {
    let known = sqlx::query!(
        r#"SELECT id, alert AS "alert: Alert", block_id, property_id, starts_at, time_zone, is_local AS "is_local: bool", rule AS "rule: Json<Recurrence>"
           FROM memo_schedule WHERE page_id = ? AND kind = 'reminder'"#,
        page_id
    );
    let known = known.fetch_all(&mut *connection).await?.into_iter().filter(|row| match part {
        Part::Body => row.property_id.is_none(),
        Part::Properties(ids) => row.property_id.as_ref().is_some_and(|id| ids.contains(id)),
    });
    let mut known: HashMap<_, _> = known.map(|row| (row.id.clone(), row)).collect();
    if wanted.is_empty() && known.is_empty() {
        return Ok(false);
    }
    let home = home(connection, &space.id).await?;
    let mut has_changed = false;
    for wanted in wanted {
        let Some(timing) = Timing::of(wanted, home) else { continue };
        let id = wanted.origin.schedule_id(page_id);
        let (block_id, property_id) = match &wanted.origin {
            Origin::Block(id, _) => (Some(id.clone()), None),
            Origin::Property(id) => (None, Some(id.to_string())),
        };
        if let Some(row) = known.remove(&id) {
            let is_same = row.alert == wanted.reminder.alert
                && row.block_id == block_id
                && (row.starts_at, &*row.time_zone, row.is_local) == (timing.starts_at, timing.zone.name(), timing.is_local)
                && row.rule.map(|rule| rule.0) == timing.repeat;
            if is_same {
                continue;
            }
        }
        has_changed = true;
        sqlx::query!(
            "INSERT INTO memo_schedule (id, page_id, user_id, kind, alert, block_id, property_id, starts_at, time_zone, is_local, rule, next_at)
             VALUES (?, ?, ?, 'reminder', ?, ?, ?, ?, ?, ?, ?, ?) AS new
             ON DUPLICATE KEY UPDATE alert = new.alert, block_id = new.block_id, starts_at = new.starts_at, time_zone = new.time_zone,
                 is_local = new.is_local, rule = new.rule, next_at = new.next_at",
            id,
            page_id,
            space.user_id,
            wanted.reminder.alert,
            block_id,
            property_id,
            timing.starts_at,
            timing.zone.name(),
            timing.is_local,
            timing.repeat.as_ref().map(Json),
            timing.next(Timestamp::now())
        )
        .execute(&mut *connection)
        .await?;
        space.record_schedule(connection, &id, page_id).await?;
    }
    for id in known.into_keys() {
        has_changed = true;
        forget(connection, space, &id).await?;
    }
    Ok(has_changed)
}

async fn forget(connection: &mut MySqlConnection, space: &mut Space, id: &str) -> sqlx::Result<()> {
    sqlx::query!("DELETE FROM memo_schedule WHERE id = ?", id)
        .execute(&mut *connection)
        .await?;
    space.record_deleted_schedule(connection, id).await
}

/// Forgets the reminders in a property that has no dates anymore.
pub(super) async fn forget_property(connection: &mut MySqlConnection, space: &mut Space, property_id: &str) -> sqlx::Result<()> {
    let ids = sqlx::query_scalar!("SELECT id FROM memo_schedule WHERE property_id = ?", property_id);
    for id in ids.fetch_all(&mut *connection).await? {
        forget(connection, space, &id).await?;
    }
    Ok(())
}

/// Lets what goes by the clock of the user go by another one.
pub(super) async fn take_along(connection: &mut MySqlConnection, space: &mut Space, zone: Tz) -> sqlx::Result<()> {
    let rows = sqlx::query!(
        r#"SELECT id, page_id, starts_at, time_zone, rule AS "rule: Json<Recurrence>" FROM memo_schedule WHERE user_id = ? AND is_local"#,
        space.user_id
    );
    for row in rows.fetch_all(&mut *connection).await? {
        let old = Tz::from_str(&row.time_zone).unwrap_or(Tz::UTC);
        let timing = Timing {
            starts_at: moment_of(clock_at(row.starts_at, old), zone),
            zone,
            is_local: true,
            repeat: row.rule.map(|rule| rule.0),
        };
        sqlx::query!(
            "UPDATE memo_schedule SET starts_at = ?, time_zone = ?, next_at = IF(next_at IS NULL, NULL, ?) WHERE id = ?",
            timing.starts_at,
            zone.name(),
            timing.next(Timestamp::now()),
            row.id
        )
        .execute(&mut *connection)
        .await?;
        space.record_schedule(connection, &row.id, &row.page_id).await?;
    }
    Ok(())
}

macro_rules! select_schedules {
    ($condition:literal, $($argument:expr),* $(,)?) => {
        sqlx::query_as!(
            Schedule,
            r#"SELECT schedule.id, schedule.page_id, schedule.kind AS "kind: ScheduleKind", schedule.alert AS "alert: Alert", schedule.block_id,
                      schedule.property_id, schedule.starts_at, schedule.time_zone, schedule.rule AS "repeat: Json<Recurrence>", schedule.next_at
               FROM memo_schedule AS schedule JOIN memo_page AS page ON page.id = schedule.page_id
               LEFT JOIN memo_property AS property ON property.id = schedule.property_id "# + $condition,
            $($argument),*
        )
    };
}

/// Lists the schedules that have changed between two numbers.
pub(super) async fn changed(connection: &mut MySqlConnection, space_id: &str, first: u64, last: u64) -> sqlx::Result<Vec<Schedule>> {
    select_schedules!(
        "JOIN memo_change ON memo_change.space_id = page.space_id AND memo_change.entity = 'schedule' AND memo_change.entity_id = schedule.id
         WHERE page.space_id = ? AND memo_change.seq > ? AND memo_change.seq <= ? ORDER BY memo_change.seq",
        space_id,
        first,
        last
    )
    .fetch_all(connection)
    .await
}

impl Memo {
    /// Lists what happens next, up to a moment.
    pub async fn schedules(&self, user_id: &str, until: Option<Timestamp>) -> Result<Vec<Schedule>> {
        let schedules = select_schedules!(
            "WHERE schedule.user_id = ? AND schedule.next_at IS NOT NULL AND (? IS NULL OR schedule.next_at <= ?)
               AND page.trashed_at IS NULL AND (page.is_template = FALSE OR schedule.kind = 'template')
               AND (schedule.property_id IS NULL OR (property.deleted_at IS NULL AND property.source_id = page.source_id))
             ORDER BY schedule.next_at, schedule.id LIMIT ?",
            user_id,
            until,
            until,
            MAX_LISTED
        );
        Ok(schedules.fetch_all(&self.database).await?)
    }

    async fn change_schedule(
        &self,
        user_id: &str,
        id: Uuid,
        next: impl Fn(&Timing, Option<Timestamp>) -> Option<Timestamp> + Send + Sync,
    ) -> Result<Schedule> {
        let id = id.to_string();
        let changed = retry_locked(async || {
            let mut transaction = self.database.begin().await?;
            let mut space = Space::lock(&mut transaction, user_id).await?;
            let schedule = select_schedules!("WHERE schedule.id = ? AND schedule.user_id = ? FOR UPDATE", id, user_id);
            let Some(mut schedule) = schedule.fetch_optional(&mut *transaction).await? else {
                return Ok(None);
            };
            let timing = Timing {
                starts_at: schedule.starts_at,
                zone: Tz::from_str(&schedule.time_zone).unwrap_or(Tz::UTC),
                is_local: false,
                repeat: schedule.repeat.as_ref().map(|rule| rule.0.clone()),
            };
            schedule.next_at = next(&timing, schedule.next_at);
            sqlx::query!("UPDATE memo_schedule SET next_at = ? WHERE id = ?", schedule.next_at, id)
                .execute(&mut *transaction)
                .await?;
            // Nobody needs to hear of it anymore.
            let now = Timestamp::now();
            sqlx::query!(
                "UPDATE memo_notification SET read_at = COALESCE(read_at, ?), archived_at = ? WHERE schedule_id = ? AND archived_at IS NULL",
                now,
                now,
                id
            )
            .execute(&mut *transaction)
            .await?;
            space.record_schedule(&mut transaction, &id, &schedule.page_id).await?;
            space.save(&mut transaction).await?;
            transaction.commit().await?;
            Ok(Some((schedule, space.seq)))
        });
        let (schedule, seq) = changed.await?.ok_or(AppError::MemoScheduleNotFound)?;
        self.live.changed(user_id, seq);
        self.live.notified(user_id, None);
        self.bell.notify_one();
        Ok(schedule)
    }

    /// Lets a reminder be over. If it repeats, only this once.
    pub async fn complete(&self, user_id: &str, id: Uuid) -> Result<Schedule> {
        self.space(user_id).await?;
        let has_rung = sqlx::query_scalar!(
            "SELECT 1 FROM memo_notification WHERE schedule_id = ? AND archived_at IS NULL LIMIT 1",
            id.to_string()
        );
        let has_rung = has_rung.fetch_optional(&self.database).await?.is_some();
        let next = move |timing: &Timing, next: Option<Timestamp>| {
            let now = Timestamp::now();
            // Whoever is done before it rings does not want to hear of it then.
            let done_until = if has_rung { now } else { next.map_or(now, |next| next.max(now)) };
            timing.next(done_until)
        };
        self.change_schedule(user_id, id, next).await
    }

    pub async fn snooze(&self, user_id: &str, id: Uuid, until: Timestamp) -> Result<Schedule> {
        self.space(user_id).await?;
        let now = Timestamp::now();
        if until <= now || until > now + MAX_SNOOZE {
            return Err(AppError::invalid_field("until", Reason::OutOfRange));
        }
        self.change_schedule(user_id, id, move |_, _| Some(until)).await
    }

    /// Lets a template make a row from time to time, or stops that.
    pub async fn repeat_template(&self, user_id: &str, page_id: Uuid, wanted: Option<TemplateRecurrence>) -> Result<Option<Schedule>> {
        self.space(user_id).await?;
        let page = self.found(user_id, &page_id.to_string()).await?;
        if !page.is_template {
            return Err(AppError::MemoNoTemplate);
        }
        let id = id_of(&format!("{}/template", page.id));
        let seq = retry_locked(async || {
            let mut transaction = self.database.begin().await?;
            let mut space = Space::lock(&mut transaction, user_id).await?;
            if let Some(wanted) = &wanted {
                let home = home(&mut transaction, &space.id).await?;
                let own = wanted.time_zone.as_ref().and_then(|zone| Tz::from_str(zone).ok());
                let timing = Timing {
                    starts_at: wanted.starts_at,
                    zone: own.unwrap_or(home),
                    is_local: own.is_none(),
                    repeat: Some(wanted.repeat.clone()),
                };
                sqlx::query!(
                    "INSERT INTO memo_schedule (id, page_id, user_id, kind, starts_at, time_zone, is_local, rule, next_at)
                     VALUES (?, ?, ?, 'template', ?, ?, ?, ?, ?) AS new
                     ON DUPLICATE KEY UPDATE starts_at = new.starts_at, time_zone = new.time_zone, is_local = new.is_local, rule = new.rule,
                         next_at = new.next_at",
                    id,
                    page.id,
                    user_id,
                    timing.starts_at,
                    timing.zone.name(),
                    timing.is_local,
                    Json(&wanted.repeat),
                    timing.next(Timestamp::now())
                )
                .execute(&mut *transaction)
                .await?;
                space.record_schedule(&mut transaction, &id, &page.id).await?;
            } else {
                forget(&mut transaction, &mut space, &id).await?;
            }
            space.save(&mut transaction).await?;
            transaction.commit().await?;
            Ok(space.seq)
        });
        self.live.changed(user_id, seq.await?);
        self.bell.notify_one();
        let schedule = select_schedules!("WHERE schedule.id = ?", id);
        Ok(schedule.fetch_optional(&self.database).await?)
    }

    /// Does everything at its time until the server ends. Another one goes on with it then.
    pub async fn keep_time(&self) {
        while !self.background.is_closing() {
            let wait = match self.ring_due().await {
                Ok(Some(next)) => (next - Timestamp::now()).to_std().unwrap_or_default().min(LONGEST_SLEEP),
                Ok(None) => LONGEST_SLEEP,
                Err(error) => {
                    tracing::error!(%error, "reminders are late");
                    PAUSE
                }
            };
            select! {
                () = sleep(wait) => {}
                () = self.bell.notified() => {}
                _ = self.background.closed_at() => {}
            }
        }
    }

    /// Does everything whose time has come, and tells when something comes next.
    pub async fn ring_due(&self) -> Result<Option<Timestamp>> {
        loop {
            let due = sqlx::query_as!(
                Due,
                r#"SELECT schedule.id, schedule.page_id, schedule.user_id, schedule.kind AS "kind: ScheduleKind", schedule.alert AS "alert: Alert",
                          schedule.block_id, schedule.property_id, schedule.starts_at, schedule.time_zone, schedule.rule AS "rule: Json<Recurrence>",
                          schedule.next_at AS "next_at!",
                          page.trashed_at IS NULL AND page.is_template = (schedule.kind = 'template')
                              AND (schedule.property_id IS NULL OR (property.deleted_at IS NULL AND property.source_id = page.source_id)) AS "is_alive!: bool"
                   FROM memo_schedule AS schedule JOIN memo_page AS page ON page.id = schedule.page_id
                   LEFT JOIN memo_property AS property ON property.id = schedule.property_id
                   WHERE schedule.next_at <= ? ORDER BY schedule.next_at LIMIT ?"#,
                Timestamp::now(),
                AT_ONCE
            );
            let due = due.fetch_all(&self.database).await?;
            let is_all = due.len() < AT_ONCE as usize;
            for due in due {
                self.ring(due).await?;
            }
            if is_all {
                break;
            }
        }
        let next = sqlx::query_scalar!(r#"SELECT MIN(next_at) AS "next_at: Timestamp" FROM memo_schedule WHERE next_at IS NOT NULL"#);
        let next = next.fetch_one(&self.database).await?;
        let of_automations = self.run_due().await?;
        Ok(next.into_iter().chain(of_automations).min())
    }

    async fn ring(&self, due: Due) -> Result<()> {
        if due.kind == ScheduleKind::Template && due.is_alive {
            self.make_row(&due).await?;
        }
        let timing = Timing {
            starts_at: due.starts_at,
            zone: Tz::from_str(&due.time_zone).unwrap_or(Tz::UTC),
            is_local: false,
            repeat: due.rule.as_ref().map(|rule| rule.0.clone()),
        };
        let now = Timestamp::now();
        let mut transaction = self.database.begin().await?;
        // Two servers may be there while one takes over from the other, and only one of them finds it as it was.
        let taken = sqlx::query!(
            "UPDATE memo_schedule SET next_at = ?, last_run_at = ? WHERE id = ? AND next_at = ?",
            timing.next(now),
            due.next_at,
            due.id,
            due.next_at
        );
        let is_taken = taken.execute(&mut *transaction).await?.rows_affected() > 0;
        let notification = if is_taken && due.is_alive && due.kind == ScheduleKind::Reminder {
            let new = NewNotification {
                user_id: &due.user_id,
                kind: Kind::Reminder,
                actor_id: None,
                page_id: Some(&due.page_id),
                schedule_id: Some(&due.id),
                data: json!({ "at": due.next_at, "alert": due.alert, "blockId": due.block_id, "propertyId": due.property_id }),
            };
            let details = json!({ "reminder": { "scheduleId": due.id, "at": due.next_at, "alert": due.alert } });
            webhook::announce(&mut transaction, &due.page_id, webhook::Event::ReminderDue, details).await?;
            Some(new.insert(&mut transaction).await?)
        } else {
            None
        };
        transaction.commit().await?;
        if let Some(notification) = notification {
            self.live.notified(&due.user_id, Some(notification));
            self.courier.call(&due.user_id);
            self.tell_devices(&due.user_id, notification);
        }
        Ok(())
    }

    /// Makes a row of a template. It has the same name every time that this is tried, so there is never more than one.
    async fn make_row(&self, due: &Due) -> Result<()> {
        let id = Uuid::parse_str(&id_of(&format!("{}/{}", due.id, due.next_at.millis()))).unwrap_or_default();
        let new = NewWrittenPage::from_template(id, due.page_id.parse().unwrap_or_default());
        match self.create(&due.user_id, new).await {
            Err(error) if error.is_lasting() => {
                tracing::warn!(%error, schedule_id = %due.id, "a template could not make a row");
                Ok(())
            }
            result => result.map(drop),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn reads_periods() {
        for (text, minutes) in [
            ("PT15M", 15),
            ("P1D", 1440),
            ("PT1H30M", 90),
            ("P1W", 10080),
            ("PT0S", 0),
            ("P1DT2H", 1560),
        ] {
            let before = Before::try_from(text.to_owned()).unwrap();
            assert_eq!(before.0.num_minutes(), minutes, "{text}");
            assert_eq!(Before::try_from(String::from(before)).unwrap(), before, "{text}");
        }
        for text in ["", "P", "PT", "15", "P-1D", "PT5X", "P2Y", "P9999D"] {
            assert!(Before::try_from(text.to_owned()).is_err(), "{text}");
        }
    }

    #[test]
    fn repeats_by_the_clock_on_the_wall() {
        let rule = |text: &str| serde_json::from_str::<Recurrence>(text).unwrap();
        let timing = Timing {
            starts_at: at("2027-03-27T08:00:00.000Z"),
            zone: Tz::Europe__Berlin,
            is_local: false,
            repeat: Some(rule(r#"{ "freq": "DAILY" }"#)),
        };
        // The clocks go forward on the 28th, and it is still nine o'clock.
        assert_eq!(timing.next(at("2027-03-27T08:00:00.000Z")), Some(at("2027-03-28T07:00:00.000Z")));
        let last = Timing {
            repeat: Some(rule(r#"{ "freq": "DAILY", "count": 2 }"#)),
            ..timing.clone()
        };
        assert_eq!(last.next(at("2027-03-28T07:00:00.000Z")), None);
        let once = Timing { repeat: None, ..timing };
        assert_eq!(once.next(at("2027-03-27T07:59:00.000Z")), Some(once.starts_at));
        assert_eq!(once.next(once.starts_at), None);
        // Two o'clock is skipped that night.
        let skipped = moment_of("2027-03-28T02:30:00".parse().unwrap(), Tz::Europe__Berlin);
        assert_eq!(skipped, at("2027-03-28T01:30:00.000Z"));
    }
}
