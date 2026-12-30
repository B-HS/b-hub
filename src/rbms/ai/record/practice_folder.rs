//! Folders of charts to practise with. The AI only suggests one, which is stored when the player says so.

use std::collections::{HashMap, HashSet};

use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use strum::{EnumString, IntoStaticStr};
use unicode_normalization::UnicodeNormalization;

use super::{
    ANALYSIS_VERSION, MAX_OUTPUT_TOKENS, Notice, check_md5, check_table_id, count_characters,
    goal::is_goal_id,
    hash, present,
    progress::{Candidate, ChartProgress, FeaturesOfCharts, charts_for_weakness},
    require,
};
use crate::{
    error::{is_duplicate, retry_locked},
    extract::Reason,
    javascript::text::{deserialize_trimmed, trim},
    rbms::{
        Rbms,
        ai::{
            ASSIST_GRADE_RULE, DIGEST_IS_DATA_RULE, DIGEST_KEY_RULE, Effort, Feature, Interpretation, Language, Output, Shape, Subject,
            clean_line, fits_line, hash_input, not_enough_data,
        },
        analysis::{pattern_tags::PatternTag, weakness_key::WeaknessKey, weakness_profile::ProfileItem},
        error::{Code, RbmsError, Result},
        folder::{MAX_FOLDERS, NewFolderItem, input::FolderContent},
        score::value::{deserialize_name, deserialize_objects},
        table::Table,
    },
    time::Timestamp,
};

const MAX_CANDIDATES: usize = 60;
const MAX_ITEMS: usize = 30;
const NAME_PREFIX: &str = "AI 연습 · ";
const MAX_NAME_LENGTH: usize = 40;
const MAX_MEMO_LENGTH: usize = 100;
const MAX_DESCRIPTION_LENGTH: usize = 255;
const MAX_TAG_LENGTH: usize = 32;
const TASK: &str = "rbms practice folder";
const INVALID_SOURCE: &str = "invalid_source";

/// Why the charts of a folder were chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, EnumString, IntoStaticStr)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum SourceKind {
    /// The next challenges.
    Recommend,
    /// A pattern.
    Tag,
    /// What a goal still needs.
    Goal,
    /// A weakness of the profile.
    Weakness,
}

/// Where the charts of a folder come from.
#[derive(Clone, Debug, Deserialize, Validate)]
#[cfg_attr(test, derive(Serialize))]
pub struct PracticeSource {
    #[serde(deserialize_with = "deserialize_name")]
    #[garde(skip)]
    source: SourceKind,
    #[serde(default, deserialize_with = "present")]
    #[garde(inner(custom(check_table_id)))]
    table: Option<String>,
    #[serde(default, deserialize_with = "present")]
    #[garde(inner(custom(check_tag)))]
    tag: Option<String>,
    #[serde(default, deserialize_with = "present")]
    #[garde(inner(custom(check_goal_id)))]
    goal_id: Option<String>,
    #[serde(default, deserialize_with = "present")]
    #[garde(skip)]
    focus_key: Option<WeaknessKey>,
}

/// The folder that a player wants to have.
#[derive(Debug, Deserialize, Validate)]
#[cfg_attr(test, derive(Serialize))]
pub struct NewPracticeFolder {
    #[serde(deserialize_with = "deserialize_trimmed")]
    #[garde(custom(check_name))]
    name_suffix: String,
    #[serde(deserialize_with = "deserialize_trimmed")]
    #[garde(custom(check_line::<MAX_DESCRIPTION_LENGTH>))]
    description: String,
    #[serde(deserialize_with = "deserialize_objects")]
    #[garde(length(min = 1, max = MAX_ITEMS), dive)]
    items: Vec<NewItem>,
}

#[derive(Debug, Deserialize, Validate)]
#[cfg_attr(test, derive(Serialize))]
struct NewItem {
    #[serde(deserialize_with = "hash")]
    #[garde(custom(check_md5))]
    md5: String,
    #[serde(deserialize_with = "deserialize_trimmed")]
    #[garde(custom(check_line::<MAX_MEMO_LENGTH>))]
    memo: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Suggestion {
    name_suffix: String,
    description: String,
    items: Vec<SuggestedItem>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SuggestedItem {
    md5: String,
    memo: String,
}

impl Output for Suggestion {
    const SHAPE: Shape = Shape::Object(&[
        ("name_suffix", Shape::Text),
        ("description", Shape::Text),
        ("items", Shape::List(&Shape::Object(&[("md5", Shape::Text), ("memo", Shape::Text)]))),
    ]);
}

#[derive(Debug, Serialize)]
struct FolderRoom {
    used: usize,
    limit: usize,
    can_create: bool,
}

#[derive(Debug, Serialize)]
pub struct PracticeView {
    source: SourceKind,
    table_id: String,
    tag: Option<PatternTag>,
    goal_id: Option<String>,
    focus_key: Option<WeaknessKey>,
    candidates: Vec<Candidate>,
    folders: FolderRoom,
    notice: Option<Notice>,
    ai: Option<Interpretation<Suggestion>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FolderOutcome {
    Created,
    Updated,
}

#[derive(Debug, Serialize)]
pub struct StoredFolder {
    pub outcome: FolderOutcome,
    folder_id: String,
    name: String,
    item_count: i32,
}

/// The charts that a source has at the moment.
#[derive(Debug)]
pub(super) struct Resolved {
    pub kind: SourceKind,
    pub table_id: String,
    pub tag: Option<PatternTag>,
    pub goal_id: Option<String>,
    pub focus_key: Option<WeaknessKey>,
    /// What the AI is told of the weakness.
    pub weakness: Value,
    /// What the goal is called.
    pub label: String,
    pub candidates: Vec<Candidate>,
    /// Whether nobody has uploaded a layout that the charts could be picked by.
    pub needs_patterns: bool,
}

fn check_tag(tag: &str, (): &()) -> garde::Result {
    let is_valid = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_';
    require((1..=MAX_TAG_LENGTH).contains(&tag.len()) && tag.bytes().all(is_valid))
}

fn check_goal_id(id: &str, (): &()) -> garde::Result {
    require(is_goal_id(id))
}

fn check_line<const MAX: usize>(text: &str, (): &()) -> garde::Result {
    if count_characters(text) > MAX {
        Err(Reason::TooLong.with_limit(MAX))
    } else {
        Ok(())
    }
}

fn check_name(name: &str, (): &()) -> garde::Result {
    if name.is_empty() {
        return Err(Reason::TooShort.with_limit(1));
    }
    check_line::<MAX_NAME_LENGTH>(name, &())
}

pub(super) fn feature(language: Language) -> Feature {
    let language = language.name();
    let system = [
        "You build one practice folder of charts for a rhythm game (BMS) player from charts the server already chose.",
        DIGEST_IS_DATA_RULE,
        "`source` says why these charts were chosen (next challenges, a pattern tag to practise, a goal, or a weakness of the player's profile in `source.weakness`, whose charts train it most) and `candidates` lists them.",
        &format!(
            "Choose at most `limits.max_items` charts from `candidates` only, by `md5`, in the order to play them, each with a {language} `memo` of at most `limits.memo_max` characters on one line."
        ),
        &format!(
            "`name_suffix` is a short {language} folder name of at most `limits.name_suffix_max` characters; `description` one {language} sentence of at most `limits.description_max` characters."
        ),
        "Chart `tags` describe the chart layout with no lane option (layout \"original\").",
        ASSIST_GRADE_RULE,
        DIGEST_KEY_RULE,
    ];
    Feature {
        name: "practice_folder",
        analysis_version: ANALYSIS_VERSION,
        prompt_version: 3,
        system: system.join("\n"),
        schema_name: "practice_folder",
        max_output_tokens: MAX_OUTPUT_TOKENS,
        effort: Some(Effort::Low),
    }
}

/// What a folder is called when the name of the AI does not fit.
const fn default_name(language: Language, source: SourceKind) -> &'static str {
    match (language, source) {
        (Language::Ko, SourceKind::Recommend) => "다음 도전",
        (Language::Ko, SourceKind::Tag) => "패턴 연습",
        (Language::Ko, SourceKind::Goal) => "목표",
        (Language::Ko, SourceKind::Weakness) => "약점 연습",
        (Language::En, SourceKind::Recommend) => "Next challenges",
        (Language::En, SourceKind::Tag) => "Pattern practice",
        (Language::En, SourceKind::Goal) => "Goal",
        (Language::En, SourceKind::Weakness) => "Weakness practice",
        (Language::Ja, SourceKind::Recommend) => "次の挑戦",
        (Language::Ja, SourceKind::Tag) => "パターン練習",
        (Language::Ja, SourceKind::Goal) => "目標",
        (Language::Ja, SourceKind::Weakness) => "弱点練習",
    }
}

/// Keeps the items that are candidates and have a memo that fits. Another chart is never put in the place of one that is left out.
pub(super) fn refine(output: Suggestion, candidates: &HashSet<String>, source: SourceKind, language: Language) -> Option<Suggestion> {
    let mut chosen = HashSet::new();
    let items = output
        .items
        .into_iter()
        .filter(|item| candidates.contains(&item.md5) && (trim(&item.memo).is_empty() || fits_line(&item.memo, MAX_MEMO_LENGTH)))
        .filter(|item| chosen.insert(item.md5.clone()))
        .take(MAX_ITEMS)
        .map(|item| SuggestedItem {
            memo: trim(&item.memo).to_owned(),
            ..item
        });
    let items: Vec<_> = items.collect();
    let fitting = |text: &str, max| fits_line(text, max).then(|| trim(text).to_owned());
    (!items.is_empty()).then(|| Suggestion {
        name_suffix: fitting(&output.name_suffix, MAX_NAME_LENGTH).unwrap_or_else(|| default_name(language, source).to_owned()),
        description: fitting(&output.description, MAX_DESCRIPTION_LENGTH).unwrap_or_default(),
        items,
    })
}

/// The charts for a weakness or a pattern, the ones that train it most first.
pub(super) fn pick_charts(
    pool: &[ChartProgress<'_>],
    key: WeaknessKey,
    features: &FeaturesOfCharts,
    limit_nps: Option<f64>,
) -> Vec<Candidate> {
    let charts = charts_for_weakness(pool, key, features, limit_nps);
    charts
        .iter()
        .take(MAX_CANDIDATES)
        .map(|chart| Candidate::of(chart, features))
        .collect()
}

pub(super) fn describe_weakness(item: &ProfileItem) -> Value {
    json!({ "key": item.key, "kind": item.kind, "value": item.value, "unit": item.unit, "evidence": item.evidence })
}

fn invalid_source(field: &str) -> RbmsError {
    RbmsError::invalid(field, INVALID_SOURCE)
}

impl Resolved {
    pub fn subject_key(&self) -> String {
        let source: &str = self.kind.into();
        let place = self.goal_id.as_ref().unwrap_or(&self.table_id);
        let tag = self.tag.map(|tag| <&str>::from(tag).to_owned());
        let detail = tag.or_else(|| self.focus_key.map(|key| key.to_string())).unwrap_or_default();
        format!("src:{source}:{place}:{detail}")
    }

    pub fn digest(&self) -> Value {
        json!({
            "source": {
                "kind": self.kind,
                "focus_tag": self.tag,
                "goal": self.goal_id.as_ref().map(|_| &self.label),
                "weakness": self.weakness,
            },
            "candidates": self.candidates,
            "limits": {
                "max_items": MAX_ITEMS,
                "name_suffix_max": MAX_NAME_LENGTH,
                "memo_max": MAX_MEMO_LENGTH,
                "description_max": MAX_DESCRIPTION_LENGTH,
            },
        })
    }

    pub fn notice(&self) -> Option<Notice> {
        if self.needs_patterns {
            Some(Notice::of("chart_patterns"))
        } else if self.candidates.is_empty() {
            Some(Notice::of("candidates"))
        } else {
            None
        }
    }

    /// Names a folder by everything in it, so that the same one is not made twice.
    pub fn preview_hash(&self, name: &str, description: &str, items: &[NewFolderItem]) -> String {
        let items: Vec<_> = items.iter().map(|item| json!([item.md5, item.note])).collect();
        let mut preview = json!({
            "source": self.kind,
            "table": self.table_id,
            "tag": self.tag,
            "goal": self.goal_id,
            "name": name,
            "description": description,
            "items": items,
        });
        if let Some(key) = self.focus_key {
            preview["focus"] = json!(key);
        }
        hash_input(preview)
    }
}

impl NewPracticeFolder {
    pub(super) fn name(&self) -> String {
        let name = clean_line(&self.name_suffix, MAX_NAME_LENGTH);
        format!("{NAME_PREFIX}{name}").nfc().collect()
    }

    pub(super) fn description(&self) -> String {
        clean_line(&self.description, MAX_DESCRIPTION_LENGTH)
    }

    /// The charts that are still candidates.
    pub(super) fn items(&self, candidates: &[Candidate]) -> Vec<NewFolderItem> {
        let candidates: HashMap<&str, &Candidate> = candidates.iter().map(|candidate| (candidate.md5.as_str(), candidate)).collect();
        let mut chosen = HashSet::new();
        let items = self.items.iter().filter(|item| chosen.insert(item.md5.as_str()));
        let items = items.filter_map(|item| {
            let candidate = candidates.get(item.md5.as_str())?;
            Some(NewFolderItem {
                md5: item.md5.clone(),
                sha256: None,
                title: candidate.title.clone(),
                artist: candidate.artist.clone(),
                note: clean_line(&item.memo, MAX_MEMO_LENGTH),
            })
        });
        items.collect()
    }
}

impl Rbms {
    /// The charts for a weakness, and whether there is a layout to pick them by.
    async fn charts_for_key(
        &self,
        account_id: &str,
        table: &Table,
        key: WeaknessKey,
        limit_nps: Option<f64>,
    ) -> Result<(Vec<Candidate>, bool)> {
        let progress = self.chart_progress(table, account_id).await?;
        let pool = progress.practice_pool();
        let features = self.features_of(&pool).await?;
        Ok((pick_charts(&pool, key, &features, limit_nps), features.is_empty()))
    }

    async fn resolve_source(&self, account_id: &str, input: &PracticeSource) -> Result<Resolved> {
        let resolved = |table_id: String, candidates: Vec<Candidate>, needs_patterns: bool| Resolved {
            kind: input.source,
            table_id,
            tag: None,
            goal_id: None,
            focus_key: None,
            weakness: Value::Null,
            label: String::new(),
            candidates,
            needs_patterns,
        };
        match input.source {
            SourceKind::Recommend => {
                let table = self.table_for_ai(input.table.as_deref())?;
                let built = self.build_recommendations(account_id, &table, MAX_CANDIDATES).await?;
                Ok(resolved(table.id.clone(), built.into_candidates(), false))
            }
            SourceKind::Goal => {
                let goal_id = input.goal_id.as_ref().ok_or_else(|| invalid_source("goal_id"))?;
                let goal = self.charts_of_goal(account_id, goal_id, MAX_CANDIDATES).await?;
                Ok(Resolved {
                    goal_id: Some(goal_id.clone()),
                    label: goal.label,
                    ..resolved(goal.table_id, goal.candidates, false)
                })
            }
            SourceKind::Tag => {
                let tag = input
                    .tag
                    .as_ref()
                    .and_then(|tag| tag.parse().ok())
                    .ok_or_else(|| invalid_source("tag"))?;
                let table = self.table_for_ai(input.table.as_deref())?;
                let (candidates, needs_patterns) = self.charts_for_key(account_id, &table, WeaknessKey::Tag(tag), None).await?;
                Ok(Resolved {
                    tag: Some(tag),
                    ..resolved(table.id.clone(), candidates, needs_patterns)
                })
            }
            SourceKind::Weakness => {
                let key = input.focus_key.ok_or_else(|| invalid_source("focus_key"))?;
                let profile = self.weakness_profile(account_id).await?.profile;
                let item = profile.weaknesses.iter().find(|item| item.key == key);
                let item = item.ok_or_else(|| not_enough_data("weakness_profile"))?;
                if !item.selectable_for_folder {
                    return Err(not_enough_data("candidates"));
                }
                let table = self.table_for_ai(input.table.as_deref())?;
                let limit_nps = profile.density.limit_nps_ex;
                let (candidates, needs_patterns) = self.charts_for_key(account_id, &table, key, limit_nps).await?;
                Ok(Resolved {
                    focus_key: Some(key),
                    weakness: describe_weakness(item),
                    ..resolved(table.id.clone(), candidates, needs_patterns)
                })
            }
        }
    }

    async fn folder_room(&self, account_id: &str) -> Result<FolderRoom> {
        let used = self.folders(account_id).await?.len();
        Ok(FolderRoom {
            used,
            limit: MAX_FOLDERS,
            can_create: used < MAX_FOLDERS,
        })
    }

    /// The charts of a source, with the folder that the AI suggested last.
    pub async fn practice_source(&self, account_id: &str, input: &PracticeSource, language: Language) -> Result<PracticeView> {
        let resolved = self.resolve_source(account_id, input).await?;
        let key = resolved.subject_key();
        let subject = Subject { account_id, key: &key };
        let ai = self.ai.last_interpretation(&feature(language), subject, &resolved.digest()).await?;
        Ok(PracticeView {
            source: resolved.kind,
            folders: self.folder_room(account_id).await?,
            notice: resolved.notice(),
            table_id: resolved.table_id,
            tag: resolved.tag,
            goal_id: resolved.goal_id,
            focus_key: resolved.focus_key,
            candidates: resolved.candidates,
            ai,
        })
    }

    /// Asks for a folder, which is not stored as one yet.
    pub async fn suggest_practice_folder(
        &self,
        account_id: &str,
        input: &PracticeSource,
        language: Language,
    ) -> Result<Interpretation<Suggestion>> {
        let resolved = self.resolve_source(account_id, input).await?;
        if let Some(Notice { need }) = resolved.notice() {
            return Err(not_enough_data(need));
        }
        let room = self.folder_room(account_id).await?;
        if !room.can_create {
            let cause = format!("folders: 1 more than {} of {}", room.used, room.limit);
            return Err(RbmsError::from(Code::IrFolderLimitExceeded).with_cause(cause));
        }
        let (key, digest) = (resolved.subject_key(), resolved.digest());
        let subject = Subject { account_id, key: &key };
        let candidates: HashSet<String> = resolved.candidates.into_iter().map(|candidate| candidate.md5).collect();
        let source = resolved.kind;
        let refine = move |output| refine(output, &candidates, source, language);
        self.ai.interpret(&feature(language), subject, &digest, refine).await
    }

    /// Stores the folder that the player has agreed to. The same one again changes the folder that is there instead of adding another.
    ///
    /// Once this has begun, it goes on without the player, so that no empty folder stays behind that nobody knows about. If there is no
    /// room to fill the folder, the next attempt does that.
    pub async fn store_practice_folder(&self, account_id: &str, input: &PracticeSource, new: &NewPracticeFolder) -> Result<StoredFolder> {
        let resolved = self.resolve_source(account_id, input).await?;
        let items = new.items(&resolved.candidates);
        if items.is_empty() {
            return Err(RbmsError::invalid("items", "no_candidate_items"));
        }
        let name = new.name();
        let description = new.description();
        let preview_hash = resolved.preview_hash(&name, &description, &items);
        let content = FolderContent {
            items,
            ..FolderContent::default()
        };
        let (rbms, account_id) = (self.clone(), account_id.to_owned());
        let store = async move {
            rbms.fill_practice_folder(&account_id, &preview_hash, &name, &description, &content)
                .await
        };
        self.services.background.complete(TASK, store).await
    }

    async fn fill_practice_folder(
        &self,
        account_id: &str,
        preview_hash: &str,
        name: &str,
        description: &str,
        content: &FolderContent,
    ) -> Result<StoredFolder> {
        let fill = async |folder_id: String, name: String, outcome| {
            let change = self.replace_folder(account_id, &folder_id, content).await?;
            Ok(StoredFolder {
                outcome,
                folder_id,
                name,
                item_count: change.item_count,
            })
        };
        if let Some((id, name)) = self.linked_practice_folder(account_id, preview_hash).await? {
            return fill(id, name, FolderOutcome::Updated).await;
        }
        let (created, name) = match self.create_dated_folder(account_id, name, description).await {
            Ok(created) => created,
            // Another request may have made the folder in the meantime, and taken the last place.
            Err(error) if matches!(error.code(), Code::IrFolderLimitExceeded | Code::IrFolderNameTaken) => {
                let (id, name) = self.linked_practice_folder(account_id, preview_hash).await?.ok_or(error)?;
                return fill(id, name, FolderOutcome::Updated).await;
            }
            Err(error) => return Err(error),
        };
        if self.link_practice_folder(account_id, preview_hash, &created).await? {
            return fill(created, name, FolderOutcome::Created).await;
        }
        if let Err(error) = self.remove_folder(account_id, &created).await {
            let code: &str = error.code().into();
            tracing::warn!(code, "an empty folder stays, because another request made the same one");
        }
        let (id, name) = self
            .linked_practice_folder(account_id, preview_hash)
            .await?
            .ok_or(Code::IrFolderNotFound)?;
        fill(id, name, FolderOutcome::Updated).await
    }

    /// Creates a folder, with the date behind its name if that is taken. Returns its id and its name.
    async fn create_dated_folder(&self, account_id: &str, name: &str, description: &str) -> Result<(String, String)> {
        match self.create_folder(account_id, name, description).await {
            Err(error) if error.code() == Code::IrFolderNameTaken => {
                let name = format!("{name} {}", Timestamp::now().utc().date_naive());
                Ok((self.create_folder(account_id, &name, description).await?, name))
            }
            created => Ok((created?, name.to_owned())),
        }
    }

    /// The id and the name of the folder that was made for a preview.
    async fn linked_practice_folder(&self, account_id: &str, preview_hash: &str) -> Result<Option<(String, String)>> {
        let folder = sqlx::query!(
            "SELECT folder.id, folder.name FROM rbms_ai_practice_folder link JOIN rbms_user_folder folder ON folder.id = link.folder_id
             WHERE link.account_id = ? AND link.preview_hash = ? AND folder.account_id = ?",
            account_id,
            preview_hash,
            account_id
        );
        let folder = folder.fetch_optional(&self.services.database).await?;
        Ok(folder.map(|folder| (folder.id, folder.name)))
    }

    /// Remembers the folder of a preview, unless there is one already.
    async fn link_practice_folder(&self, account_id: &str, preview_hash: &str, folder_id: &str) -> Result<bool> {
        let linked = retry_locked(async || {
            sqlx::query!(
                "INSERT INTO rbms_ai_practice_folder (account_id, preview_hash, folder_id, created_at) VALUES (?, ?, ?, ?)",
                account_id,
                preview_hash,
                folder_id,
                Timestamp::now().millis()
            )
            .execute(&self.services.database)
            .await
        });
        match linked.await {
            Err(error) if is_duplicate(&error) => Ok(false),
            linked => Ok(linked.map(|_| true)?),
        }
    }
}
