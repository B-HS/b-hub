//! The ranks that players earn with courses.

pub mod award;
mod eligibility;

use std::collections::HashMap;

use regex::Regex;
use serde::Serialize;
use sqlx::{FromRow, MySql, MySqlPool, QueryBuilder};
use strum::{EnumIter, EnumString, IntoEnumIterator, IntoStaticStr};

pub use award::{all_dan_courses, award_for_courses};

use super::{
    Rbms,
    course::definition::CourseDan,
    error::{Code, RbmsError, Result},
};
use crate::{
    error::retry_locked,
    javascript::text::{WHITESPACE, length},
    sql::push_list,
    time::Timestamp,
};

/// What the label of a dan starts with that was earned with assistance. Older versions of the game only show the label.
const ASSISTED_PREFIX: &str = "A-";
/// How long a label may be.
const MAX_LABEL_LENGTH: usize = 64;

/// The dans that belong together, in the order in which they are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, EnumIter, EnumString, IntoStaticStr)]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum DanSystem {
    Genoside2018Sp,
    Genoside2018Dp,
    Stella,
    Satellite,
}

/// A dan that others see next to a player.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DisplayedDan {
    pub system: DanSystem,
    /// The name of the system.
    pub name: &'static str,
    /// Starts with `A-` when the dan was earned with assistance, because older versions of the game only show the label.
    pub label: String,
    pub assisted: bool,
}

/// Which dan of a system somebody shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DanChoice {
    /// The highest one, and next to it the highest one with assistance if that is higher.
    Auto,
    Hidden,
    Label {
        label: String,
        is_assisted: bool,
    },
}

#[derive(Debug, Serialize)]
struct ShownChoice {
    mode: &'static str,
    label: Option<String>,
    assisted: bool,
}

#[derive(Debug, Serialize)]
struct AcquiredDan {
    label: String,
    assisted: bool,
    rank: i32,
    course_hash: String,
    course_name: String,
    course_gauge: String,
    acquired_at: i64,
}

#[derive(Debug, Serialize)]
struct OwnSystem {
    system: DanSystem,
    name: &'static str,
    display: ShownChoice,
    shown: Vec<DisplayedDan>,
    acquired: Vec<AcquiredDan>,
}

/// The dans of a player with what others see of them.
#[derive(Debug, Serialize)]
pub struct OwnDans {
    systems: Vec<OwnSystem>,
}

#[derive(Clone, Debug, FromRow)]
struct HeldDan {
    account_id: String,
    system: String,
    label: String,
    assisted: bool,
    rank: i32,
    course_hash: String,
    course_name: Option<String>,
    course_gauge: String,
    acquired_at: i64,
}

#[derive(Debug, FromRow)]
struct StoredChoice {
    account_id: String,
    system: String,
    label: Option<String>,
    assisted: bool,
}

impl DanSystem {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Genoside2018Sp => "GENOSIDE 2018 SP",
            Self::Genoside2018Dp => "GENOSIDE 2018 DP",
            Self::Stella => "Stella",
            Self::Satellite => "Satellite",
        }
    }

    /// The group that the courses of this are in.
    const fn group(self) -> &'static str {
        match self {
            Self::Genoside2018Sp => "genoside-2018-sp",
            Self::Genoside2018Dp => "genoside-2018-dp",
            Self::Stella => "stella-st",
            Self::Satellite => "stella-sl",
        }
    }

    /// Reads the dan that a course earns from its name, and for some systems from its place in the group. Other courses, such as those
    /// for practice, earn none.
    pub fn dan_of(group: &str, name: &str, index: usize) -> Option<CourseDan> {
        let system = Self::iter().find(|system| system.group() == group)?;
        let (label, rank) = match system {
            Self::Genoside2018Sp => by_place(name, "GENOSIDE 2018 段位認定 ", index)?,
            Self::Genoside2018Dp => by_place(name, "GENOSIDE 2018 DP段位認定 ", index)?,
            Self::Stella => by_level(name, "Stella Skill Simulator", "st")?,
            Self::Satellite => by_level(name, "Satellite Skill Analyzer", "sl")?,
        };
        Some(CourseDan { system, label, rank })
    }
}

fn by_place(name: &str, prefix: &str, index: usize) -> Option<(String, i32)> {
    let label = name
        .strip_prefix(prefix)
        .filter(|label| (1..=MAX_LABEL_LENGTH).contains(&length(label)))?;
    Some((label.to_owned(), i32::try_from(index).ok()? + 1))
}

/// Reads names such as `Stella Skill Simulator 4th st0`.
fn by_level(name: &str, series: &str, symbol: &str) -> Option<(String, i32)> {
    let pattern = Regex::new(&format!(r"^{series} [^{WHITESPACE}]+ {symbol}([0-9]+)$")).expect("the expression is valid");
    let rank: i32 = pattern.captures(name)?[1].parse().ok()?;
    Some((format!("{symbol}{rank}"), rank))
}

impl DanChoice {
    fn of(stored: Option<&StoredChoice>) -> Self {
        match stored {
            None => Self::Auto,
            Some(StoredChoice { label: None, .. }) => Self::Hidden,
            Some(StoredChoice {
                label: Some(label),
                assisted,
                ..
            }) => Self::Label {
                label: label.clone(),
                is_assisted: *assisted,
            },
        }
    }

    /// Picks from the dans of a system, which begin with the lowest one.
    fn pick<'a>(&self, held: &[&'a HeldDan]) -> Vec<&'a HeldDan> {
        // Of several with the same rank, the first one counts.
        let highest = |is_assisted: bool| {
            let dans = held.iter().copied().filter(|dan| dan.assisted == is_assisted);
            dans.rev().max_by_key(|dan| dan.rank)
        };
        match self {
            Self::Hidden => Vec::new(),
            Self::Label { label, is_assisted } => {
                let chosen = held.iter().copied().find(|dan| dan.label == *label && dan.assisted == *is_assisted);
                chosen.into_iter().collect()
            }
            Self::Auto => {
                let regular = highest(false);
                let assisted = highest(true).filter(|assisted| regular.is_none_or(|regular| regular.rank < assisted.rank));
                regular.into_iter().chain(assisted).collect()
            }
        }
    }
}

impl From<DanChoice> for ShownChoice {
    fn from(choice: DanChoice) -> Self {
        let (mode, label, assisted) = match choice {
            DanChoice::Auto => ("auto", None, false),
            DanChoice::Hidden => ("hidden", None, false),
            DanChoice::Label { label, is_assisted } => ("label", Some(label), is_assisted),
        };
        Self { mode, label, assisted }
    }
}

/// What accounts have earned and what they want to show of it. A system that only a newer server knows is left out.
struct Dans {
    held: Vec<HeldDan>,
    choices: Vec<StoredChoice>,
}

impl Dans {
    async fn read(database: &MySqlPool, account_ids: &[&str]) -> sqlx::Result<Self> {
        let mut held: QueryBuilder<MySql> = QueryBuilder::new(
            "SELECT dan.account_id, dan.`system`, dan.label, dan.assisted, dan.`rank`, dan.course_hash, course.name AS course_name,
                    dan.course_gauge, dan.acquired_at
             FROM rbms_user_dan dan LEFT JOIN rbms_course course ON course.course_hash = dan.course_hash WHERE dan.account_id IN ",
        );
        push_list(&mut held, account_ids.iter().copied());
        held.push(" ORDER BY dan.`rank`, dan.assisted");
        let mut choices: QueryBuilder<MySql> =
            QueryBuilder::new("SELECT account_id, `system`, label, assisted FROM rbms_user_dan_display WHERE account_id IN ");
        push_list(&mut choices, account_ids.iter().copied());
        Ok(Self {
            held: held.build_query_as().fetch_all(database).await?,
            choices: choices.build_query_as().fetch_all(database).await?,
        })
    }

    fn of(&self, account_id: &str, system: DanSystem) -> (Vec<&HeldDan>, DanChoice, Vec<DisplayedDan>) {
        let id = <&str>::from(system);
        let held = self.held.iter().filter(|dan| dan.account_id == account_id && dan.system == id);
        let held: Vec<_> = held.collect();
        let choice = self
            .choices
            .iter()
            .find(|choice| choice.account_id == account_id && choice.system == id);
        let choice = DanChoice::of(choice);
        let shown = choice.pick(&held).into_iter().map(|dan| DisplayedDan {
            system,
            name: system.name(),
            label: format!("{}{}", if dan.assisted { ASSISTED_PREFIX } else { "" }, dan.label),
            assisted: dan.assisted,
        });
        let shown = shown.collect();
        (held, choice, shown)
    }
}

impl Rbms {
    /// The dans that accounts show, by the id of the account. Those who show none are missing.
    pub async fn displayed_dans(&self, account_ids: &[&str]) -> Result<HashMap<String, Vec<DisplayedDan>>> {
        if account_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let dans = Dans::read(&self.services.database, account_ids).await?;
        let shown = account_ids.iter().map(|id| {
            let shown = DanSystem::iter().flat_map(|system| dans.of(id, system).2);
            ((*id).to_owned(), shown.collect::<Vec<_>>())
        });
        Ok(shown.filter(|(_, shown)| !shown.is_empty()).collect())
    }

    /// Everything that an account has earned, for its owner.
    pub async fn own_dans(&self, account_id: &str) -> Result<OwnDans> {
        let dans = Dans::read(&self.services.database, &[account_id]).await?;
        let systems = DanSystem::iter().map(|system| {
            let (held, choice, shown) = dans.of(account_id, system);
            let acquired = held.into_iter().cloned().map(|dan| AcquiredDan {
                label: dan.label,
                assisted: dan.assisted,
                rank: dan.rank,
                course_hash: dan.course_hash,
                course_name: dan.course_name.unwrap_or_default(),
                course_gauge: dan.course_gauge,
                acquired_at: dan.acquired_at,
            });
            OwnSystem {
                system,
                name: system.name(),
                display: choice.into(),
                shown,
                acquired: acquired.collect(),
            }
        });
        Ok(OwnDans {
            systems: systems.collect(),
        })
    }

    /// Changes which dan of a system others see. Nobody can show one that they do not have.
    pub async fn choose_dan(&self, account_id: &str, system: DanSystem, choice: &DanChoice) -> Result<()> {
        let database = &self.services.database;
        let id = <&str>::from(system);
        let (label, is_assisted) = match choice {
            DanChoice::Auto => {
                retry_locked(async || {
                    sqlx::query!(
                        "DELETE FROM rbms_user_dan_display WHERE account_id = ? AND `system` = ?",
                        account_id,
                        id
                    )
                    .execute(database)
                    .await
                })
                .await?;
                return Ok(());
            }
            DanChoice::Hidden => (None, false),
            DanChoice::Label { label, is_assisted } => (Some(label), *is_assisted),
        };
        if let Some(label) = label {
            let held = sqlx::query_scalar!(
                "SELECT COUNT(*) FROM rbms_user_dan WHERE account_id = ? AND `system` = ? AND label = ? AND assisted = ?",
                account_id,
                id,
                label,
                is_assisted
            );
            if held.fetch_one(database).await? == 0 {
                return Err(RbmsError::from(Code::ValidationError).with_field("label"));
            }
        }
        retry_locked(async || {
            sqlx::query!(
                "INSERT INTO rbms_user_dan_display (account_id, `system`, label, assisted) VALUES (?, ?, ?, ?) AS new
                 ON DUPLICATE KEY UPDATE label = new.label, assisted = new.assisted, updated_at = ?",
                account_id,
                id,
                label,
                is_assisted,
                Timestamp::now()
            )
            .execute(database)
            .await
        })
        .await?;
        Ok(())
    }
}
