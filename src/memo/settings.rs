//! What a user has chosen for all of their memos. The hub needs some of it itself, and keeps the rest for the clients.

use std::{collections::BTreeSet, str::FromStr};

use chrono_tz::Tz;
use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::types::Json;

use super::{
    Memo, schedule,
    space::{Choice, Space},
};
use crate::{
    error::{AppError, Result},
    extract::Reason,
    time::Timestamp,
};

/// How much the clients may store on their own.
const MAX_CLIENT_BYTES: usize = 16 * 1024;

/// Everything that nobody has chosen has a value nevertheless.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Where days begin and end when somebody looks for "today".
    pub time_zone: TimeZone,
    pub week_starts_on: WeekStart,
    /// How lists are sorted that have no order of their own.
    default_sort: DefaultSort,
    /// Whether lists have a heading for each period.
    groups_by_date: bool,
    /// What the first line of a new page is.
    first_line: FirstLine,
    /// Whether items go to the end of their list when they are checked.
    sorts_checked_items: bool,
    /// Whether letters after a `#` become a tag.
    detects_tags: bool,
    math_results: MathResults,
    /// Whether a quick note goes on with the last one.
    pub continues_quick_note: bool,
    /// Whether notifications on devices leave out what a page is called.
    pub hides_titles: bool,
    /// Whether nobody can call the user to a page by their name.
    pub mutes_mentions: bool,
    /// Whether the calendar shows up among the memos. Clients ask those who have never had an event.
    pub shows_calendar: Option<bool>,
    /// Whatever else clients want to have on all devices, by names of their own.
    client: Map<String, Value>,
    /// The names of those that the user has chosen, also if that is what they would be anyway. Clients have values of their own for the
    /// others.
    chosen: BTreeSet<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct TimeZone(pub Tz);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WeekStart {
    #[default]
    Sunday,
    Monday,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum DefaultSort {
    #[default]
    EditedAt,
    CreatedAt,
    Title,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum FirstLine {
    #[default]
    Title,
    Heading,
    Subheading,
    Body,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum MathResults {
    #[default]
    Insert,
    Suggest,
    Off,
}

/// What is left out stays as it is. Names in `client` that are `null` are taken away.
#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct SettingsChanges {
    time_zone: Option<TimeZone>,
    week_starts_on: Option<WeekStart>,
    default_sort: Option<DefaultSort>,
    groups_by_date: Option<bool>,
    first_line: Option<FirstLine>,
    sorts_checked_items: Option<bool>,
    detects_tags: Option<bool>,
    math_results: Option<MathResults>,
    continues_quick_note: Option<bool>,
    hides_titles: Option<bool>,
    mutes_mentions: Option<bool>,
    shows_calendar: Option<bool>,
    #[garde(custom(is_short))]
    #[serde(default)]
    client: Map<String, Value>,
}

impl Default for TimeZone {
    fn default() -> Self {
        Self(Tz::Asia__Seoul)
    }
}

impl TryFrom<String> for TimeZone {
    type Error = chrono_tz::ParseError;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        Tz::from_str(&name).map(Self)
    }
}

impl From<TimeZone> for String {
    fn from(TimeZone(zone): TimeZone) -> Self {
        zone.name().to_owned()
    }
}

fn is_short(client: &Map<String, Value>, (): &()) -> garde::Result {
    let length = serde_json::to_string(client).map_or(usize::MAX, |text| text.len());
    if length <= MAX_CLIENT_BYTES {
        Ok(())
    } else {
        Err(Reason::TooLong.with_limit(MAX_CLIENT_BYTES))
    }
}

impl Settings {
    /// Counts what is not as it would be anyway among the chosen, because nobody has noted that in the beginning.
    fn note_chosen(&mut self) {
        let (own, others) = (json!(self), json!(Self::default()));
        let names = own.as_object().into_iter().flatten();
        let is_setting = |name: &str| !matches!(name, "client" | "chosen");
        let names = names.filter(|(name, value)| is_setting(name) && others.get(name) != Some(value));
        self.chosen.extend(names.map(|(name, _)| name.clone()));
    }

    fn change(&mut self, changes: SettingsChanges) {
        let chosen = &mut self.chosen;
        let mut choose = |name: &str| chosen.insert(name.to_owned());
        macro_rules! set {
            ($setting:ident, $name:literal) => {
                if let Some(wanted) = changes.$setting {
                    self.$setting = wanted;
                    choose($name);
                }
            };
        }
        set!(time_zone, "timeZone");
        set!(week_starts_on, "weekStartsOn");
        set!(default_sort, "defaultSort");
        set!(groups_by_date, "groupsByDate");
        set!(first_line, "firstLine");
        set!(sorts_checked_items, "sortsCheckedItems");
        set!(detects_tags, "detectsTags");
        set!(math_results, "mathResults");
        set!(continues_quick_note, "continuesQuickNote");
        set!(hides_titles, "hidesTitles");
        set!(mutes_mentions, "mutesMentions");
        if let Some(wanted) = changes.shows_calendar {
            self.shows_calendar = Some(wanted);
            choose("showsCalendar");
        }
        for (name, value) in changes.client {
            if value.is_null() {
                self.client.shift_remove(&name);
            } else {
                self.client.insert(name, value);
            }
        }
    }
}

impl Memo {
    pub async fn settings(&self, user_id: &str) -> Result<Settings> {
        let space = self.space(user_id).await?;
        let settings = sqlx::query_scalar!(
            r#"SELECT settings AS "settings: Json<Settings>" FROM memo_space WHERE id = ?"#,
            space.id
        );
        let Json(mut settings) = settings.fetch_one(&self.database).await?;
        settings.note_chosen();
        Ok(settings)
    }

    pub async fn change_settings(&self, user_id: &str, changes: SettingsChanges) -> Result<Settings> {
        self.space(user_id).await?;
        let mut transaction = self.database.begin().await?;
        let row = sqlx::query!(
            r#"SELECT id, settings AS "settings: Json<Settings>" FROM memo_space WHERE user_id = ? FOR UPDATE"#,
            user_id
        )
        .fetch_one(&mut *transaction)
        .await?;
        let mut settings = row.settings.0;
        settings.note_chosen();
        let zone = settings.time_zone;
        settings.change(changes);
        // What came in is short, but there may be more of it every time.
        if is_short(&settings.client, &()).is_err() {
            return Err(AppError::MemoLimitReached);
        }
        sqlx::query!(
            "UPDATE memo_space SET settings = ?, updated_at = ? WHERE id = ?",
            Json(&settings),
            Timestamp::now(),
            row.id
        )
        .execute(&mut *transaction)
        .await?;
        let mut space = Space::lock(&mut transaction, user_id).await?;
        space.record_choice(&mut transaction, Choice::Settings).await?;
        if settings.time_zone != zone {
            schedule::take_along(&mut transaction, &mut space, settings.time_zone.0).await?;
            self.bell.notify_one();
        }
        space.save(&mut transaction).await?;
        transaction.commit().await?;
        self.tell(&space);
        Ok(settings)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn keeps_what_a_change_leaves_out() {
        let mut settings: Settings = serde_json::from_value(json!({})).unwrap();
        let changes = json!({ "timeZone": "Europe/Berlin", "client": { "sidebar": { "width": 280 }, "theme": "dark" } });
        settings.change(serde_json::from_value(changes).unwrap());
        settings.change(serde_json::from_value(json!({ "weekStartsOn": "monday", "client": { "theme": null } })).unwrap());
        let settings = json!(settings);
        assert_eq!(settings["timeZone"], "Europe/Berlin");
        assert_eq!(settings["weekStartsOn"], "monday");
        assert_eq!(settings["defaultSort"], "editedAt");
        assert_eq!(settings["client"], json!({ "sidebar": { "width": 280 } }));
        assert_eq!(settings["chosen"], json!(["timeZone", "weekStartsOn"]));
        assert!(serde_json::from_value::<SettingsChanges>(json!({ "timeZone": "Mars/Base" })).is_err());
    }

    #[test]
    fn tells_what_was_chosen_from_what_nobody_has_touched() {
        let mut settings: Settings = serde_json::from_value(json!({ "groupsByDate": false, "detectsTags": true })).unwrap();
        settings.note_chosen();
        assert_eq!(json!(settings)["chosen"], json!(["detectsTags"]));
        settings.change(serde_json::from_value(json!({ "groupsByDate": false })).unwrap());
        assert_eq!(
            json!(settings)["chosen"],
            json!(["detectsTags", "groupsByDate"]),
            "off is a choice as well"
        );
    }
}
