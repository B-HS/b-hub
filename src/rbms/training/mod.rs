//! Charts that are made for one player. An AI service plans them from the weaknesses of the player, and the server lays the notes.

pub mod plan;
mod store;
mod view;

use std::collections::HashMap;

use super::{
    Rbms,
    ai::{Language, Subject, clean_line, no_credential, not_enough_data, profile_digest},
    analysis::{
        constants::MICROS_PER_MILLI,
        number::round_ratio,
        play_metrics::TrainingSection,
        weakness_key::{DensityPart, WeaknessKey},
        weakness_profile::{Unit, WeaknessProfile},
    },
    error::{Code, RbmsError, Result},
    folder::{
        MAX_FOLDERS, NewFolderItem,
        input::{FolderContent, MAX_NOTE_LENGTH},
    },
    synthesis::{
        CorrectedPlan, NewChart, PatternDocument, Plan, Spec, SpecInput, WrittenChart, correct, pack, short_id, synthesize, write_chart,
    },
    trace::PreparedPattern,
};
use crate::{
    domain::Domain,
    heavy::{self, Lane},
    time::Timestamp,
    token::generate_short,
};
use plan::{ChartRequest, MAX_PREVIOUS, PlanInput, PreviousChart, can_train, feature, plan_input, refine};
use store::{MAX_CHARTS, Origin, Snapshot, StoredChart, Target, Texts, write};
use view::{Kept, Progress, Removed, ShownPlay, focus_keys, is_focus, kinds};

pub use view::{ChartDetail, ChartList, CompletedRemoval, ListedChart, Removal, Shown};

const CREATION: &str = "rbms training chart";
const REMOVAL: &str = "rbms training chart removal";
const ID_PREFIX: &str = "tc_";
const ID_DIGITS: usize = 32;
const ARTIST: &str = "R-BMS";
/// Fewer plays with a trace say too little about a player.
const MIN_PLAYS: i64 = 10;
/// How often something that nobody has time for is tried before a chart that was paid for is given up. Each time takes three seconds.
const ATTEMPTS: usize = 8;

/// A chart as the player downloads it.
pub struct Archive {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// What an account wants, and what it was found to be possible with.
struct Order {
    account_id: String,
    request: ChartRequest,
    language: Language,
    input: PlanInput,
    profile: WeaknessProfile,
    fingerprint: String,
    computed_at: i64,
}

/// A chart that is ready to be stored.
struct Laid {
    spec: Spec,
    written: WrittenChart,
    note_count: usize,
    length_us: i64,
    /// The layout as an administrator would upload it.
    pattern: Vec<u8>,
}

/// Whether a chart can have this id. It is the only secret of the address of a download.
pub fn is_chart_id(id: &str) -> bool {
    id.strip_prefix(ID_PREFIX)
        .is_some_and(|digits| digits.len() == ID_DIGITS && digits.bytes().all(|digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f')))
}

pub fn missing() -> RbmsError {
    Code::TrainingChartNotFound.into()
}

fn too_many_charts() -> RbmsError {
    RbmsError::from(Code::TrainingChartLimit).with_cause(format!("{MAX_CHARTS} charts are kept"))
}

/// The name and the description of the folder that the charts are put into. It keeps those of the page that the first chart was made on.
fn folder_texts(language: Language) -> (&'static str, &'static str) {
    match language {
        Language::Ko => (
            "훈련곡",
            "AI 분석으로 만든 훈련곡입니다. R-BMS 선곡 화면의 MY FOLDERS 에서 바로 받아 플레이할 수 있습니다.",
        ),
        Language::En => (
            "Training",
            "Training charts made from your AI analysis. Download and play them from MY FOLDERS on the R-BMS song select.",
        ),
        Language::Ja => (
            "トレーニング",
            "AI分析から作ったトレーニング譜面です。R-BMSの選曲画面のMY FOLDERSからそのままダウンロードしてプレイできます。",
        ),
    }
}

/// Tells the player in the folder what a chart trains.
fn folder_note(spec: &Spec) -> String {
    let first = spec.sections.iter().find(|section| is_focus(&section.plan.focus_key));
    let intent = first.map_or_else(String::new, |section| section.plan.intent.clone());
    let parts = [focus_keys(spec).join(", "), intent];
    let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    clean_line(&parts.join(" · "), MAX_NOTE_LENGTH)
}

fn folder_item(chart: &StoredChart) -> NewFolderItem {
    NewFolderItem {
        md5: chart.md5.clone(),
        sha256: Some(chart.sha256.clone()),
        title: chart.title.clone(),
        artist: ARTIST.to_owned(),
        note: folder_note(&chart.spec),
    }
}

/// What a profile says about a weakness: as one of its lists has it, or else as it was measured.
fn target_of(profile: &WeaknessProfile, key: &str) -> Option<Target> {
    let key: WeaknessKey = key.parse().ok()?;
    let listed = profile.weaknesses.iter().chain(&profile.strengths).find(|item| item.key == key);
    let listed = listed.and_then(|item| {
        Some(Target {
            value: item.value?,
            unit: item.unit,
            notes: item.notes,
            charts: item.charts,
            evidence: item.evidence,
        })
    });
    let measured = || {
        let cell = profile.cells.iter().find(|cell| cell.key == key)?;
        Some(Target {
            value: cell.value?,
            unit: cell.unit,
            notes: cell.notes,
            charts: cell.charts,
            evidence: cell.evidence,
        })
    };
    let limit = || {
        let is_limit = key == WeaknessKey::Density(DensityPart::Limit);
        Some(Target {
            value: profile.density.limit_nps_ex.filter(|_| is_limit)?,
            unit: Unit::Nps,
            notes: profile.window.notes,
            charts: profile.window.charts,
            evidence: profile.density.evidence,
        })
    };
    listed.or_else(measured).or_else(limit)
}

fn lay(chart: &NewChart<'_>, corrected: CorrectedPlan) -> Laid {
    let (spec, notes) = synthesize(SpecInput::new(chart, corrected));
    let written = write_chart(&spec, &notes);
    let document = PatternDocument::new(&spec, &written);
    Laid {
        note_count: document.playable_notes,
        length_us: document.notes.time_us.last().copied().unwrap_or_default(),
        pattern: serde_json::to_vec(&document).expect("a layout can be written as JSON"),
        spec,
        written,
    }
}

fn column<T: TryInto<i32>>(number: T) -> i32 {
    number.try_into().unwrap_or(i32::MAX)
}

/// Tries something again for as long as there is no room for it.
async fn insist<T, F: Future<Output = Result<T>>>(attempt: impl Fn() -> F) -> Result<T> {
    for _ in 1..ATTEMPTS {
        let result = attempt().await;
        if !matches!(&result, Err(error) if error.code() == Code::ServiceUnavailable) {
            return result;
        }
    }
    attempt().await
}

impl Rbms {
    /// Lists the charts of a player for a page at this address.
    pub async fn training_charts(&self, account_id: &str, origin: &str) -> Result<ChartList> {
        let charts = self.stored_charts(account_id, usize::MAX).await?;
        let used = charts.len();
        let stats = self.play_stats(account_id, None).await?;
        let stats: HashMap<&str, _> = stats.iter().map(|stats| (stats.chart_id.as_str(), stats)).collect();
        let charts = charts
            .iter()
            .map(|chart| ListedChart::new(chart, stats.get(chart.id.as_str()).copied(), origin));
        Ok(ChartList {
            charts: charts.collect(),
            used,
            limit: MAX_CHARTS,
            can_create: used < MAX_CHARTS,
            needs_key: self.ai.credentials(account_id).await?.is_empty(),
        })
    }

    /// A chart of a player with their latest runs, and what has become of the weaknesses that it was made for.
    pub async fn training_chart(&self, account_id: &str, id: &str, origin: &str) -> Result<ChartDetail> {
        let chart = self.stored_chart(account_id, id).await?.ok_or_else(missing)?;
        let stats = self.play_stats(account_id, Some(id)).await?;
        let plays = self.shown_plays(account_id, &chart.sha256).await?;
        let progress = self.progress_since(account_id, &chart).await?;
        Ok(ChartDetail::new(chart, origin, stats.first(), plays, progress))
    }

    async fn shown_plays(&self, account_id: &str, sha256: &str) -> Result<Vec<ShownPlay>> {
        let plays = self.plays_on_chart(account_id, sha256).await?;
        if plays.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<&str> = plays.iter().map(|play| play.score_id.as_str()).collect();
        let analyzed = self.plays_of_scores(account_id, &ids).await?;
        let sections = analyzed.plays.into_iter().filter_map(|analyzed| {
            let sections = analyzed.summary.metrics?.training_sections?;
            Some((analyzed.play.score_id, sections))
        });
        let mut sections: HashMap<String, Vec<TrainingSection>> = sections.collect();
        let shown = plays.into_iter().map(|play| {
            let sections = sections.remove(&play.score_id);
            ShownPlay::new(play, sections)
        });
        Ok(shown.collect())
    }

    async fn progress_since(&self, account_id: &str, chart: &StoredChart) -> Result<Vec<Progress>> {
        let targets = &chart.snapshot.targets;
        let keys: Vec<&str> = targets.iter().map(|(key, _)| key.as_str()).collect();
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        let measured = self.measure_weaknesses(account_id, chart.created_at, &keys).await?;
        let progress = targets
            .iter()
            .map(|(key, before)| Progress::new(key, *before, measured.get(key).copied().flatten()));
        Ok(progress.collect())
    }

    /// Makes a chart. Everything that can be refused is looked at before the service is asked, because the player pays for the answer.
    pub async fn create_training_chart(
        &self,
        account_id: &str,
        request: ChartRequest,
        language: Language,
        origin: &str,
    ) -> Result<ChartDetail> {
        let order = self.prepare_order(account_id, request, language).await?;
        let (rbms, origin) = (self.clone(), origin.to_owned());
        // From here on it goes on without the player, or an answer that arrives later would have been paid for nothing.
        let work = async move {
            let chart = rbms.carry_out(&order).await?;
            // Nobody has played it yet.
            let progress = chart.snapshot.targets.iter().map(|(key, before)| Progress::new(key, *before, None));
            let progress = progress.collect();
            Ok(ChartDetail::new(chart, &origin, None, Vec::new(), progress))
        };
        self.services.background.complete(CREATION, work).await
    }

    async fn prepare_order(&self, account_id: &str, request: ChartRequest, language: Language) -> Result<Order> {
        if self.count_charts(account_id).await? >= MAX_CHARTS {
            return Err(too_many_charts());
        }
        if self.ai.credentials(account_id).await?.is_empty() {
            return Err(no_credential());
        }
        self.check_folder_room(account_id).await?;
        let current = self.weakness_profile(account_id).await?;
        if current.profile.window.plays < MIN_PLAYS {
            return Err(not_enough_data("traced_plays"));
        }
        if !can_train(&current.profile, request.focus_key) {
            return Err(not_enough_data("weakness_profile"));
        }
        let previous = self.previous_charts(account_id).await?;
        let summary = self.level_summary(account_id).await?;
        let symbol = &self.bundled_table()?.symbol;
        let frontier = summary.frontier.and_then(|at| summary.levels.get(at));
        let frontier = frontier.map(|level| format!("{symbol}{}", level.level));
        let digest = profile_digest(&current.profile)?;
        Ok(Order {
            account_id: account_id.to_owned(),
            request,
            language,
            input: plan_input(&current.profile, &digest, &previous, request, frontier.as_deref()),
            profile: current.profile,
            fingerprint: current.fingerprint,
            computed_at: current.computed_at,
        })
    }

    async fn check_folder_room(&self, account_id: &str) -> Result<()> {
        if self.folders(account_id).await?.len() < MAX_FOLDERS || self.linked_folder(account_id).await?.is_some() {
            Ok(())
        } else {
            Err(Code::TrainingFolderUnavailable.into())
        }
    }

    async fn previous_charts(&self, account_id: &str) -> Result<Vec<PreviousChart>> {
        let mut previous = Vec::new();
        for chart in self.stored_charts(account_id, MAX_PREVIOUS).await? {
            let plays = self.plays_on_chart(account_id, &chart.sha256).await?;
            let ratios: Vec<f64> = plays.iter().filter_map(store::ScoreRow::ex_ratio).collect();
            let result_delta = match ratios[..] {
                [latest, .., first] => Some(round_ratio(latest - first)),
                _ => None,
            };
            previous.push(PreviousChart {
                created_at: chart.created_at,
                focus_keys: focus_keys(&chart.spec),
                kinds: kinds(&chart.spec),
                result_delta,
            });
        }
        Ok(previous)
    }

    /// Asks for a plan, and stores the chart that comes out. The answer is kept by [`super::ai::Ai::interpret`], so if the chart cannot be
    /// stored after all, the next try starts from the same plan.
    async fn carry_out(&self, order: &Order) -> Result<StoredChart> {
        let Order { account_id, request, .. } = order;
        let subject_key = request.subject_key();
        let subject = Subject {
            account_id,
            key: &subject_key,
        };
        let keys = order.input.allowed_keys.clone();
        let feature = feature(order.language);
        let answer = self
            .ai
            .interpret(&feature, subject, &order.input.digest, move |plan| refine(plan, &keys));
        let answer = answer.await?;
        let plan: Plan = answer.output;

        let id = format!("{ID_PREFIX}{}", generate_short());
        let created_at = Timestamp::now().millis();
        let laid = insist(|| self.lay_plan(order, &plan, &id, created_at)).await?;
        let document = serde_json::json!({
            "focus_key": request.focus_key,
            "intensity": request.intensity,
            "plan": plan,
            "advice": plan.advice,
            "description": plan.description,
        });
        let targets = focus_keys(&laid.spec).into_iter();
        let targets = targets.filter_map(|key| target_of(&order.profile, &key).map(|target| (key, target)));
        let chart = StoredChart {
            id,
            md5: laid.written.md5,
            sha256: laid.written.sha256,
            title: laid.spec.title.clone(),
            play_level: column(laid.spec.play_level),
            bpm: column(laid.spec.base_bpm),
            note_count: column(laid.note_count),
            length_ms: column(laid.length_us.div_euclid(MICROS_PER_MILLI)),
            created_at,
            spec: laid.spec,
            texts: Texts {
                description: plan.description,
                advice: plan.advice,
            },
            snapshot: Snapshot {
                profile_version: order.profile.profile_version,
                fingerprint: order.fingerprint.clone(),
                computed_at: order.computed_at,
                targets: targets.collect(),
            },
        };
        let origin = Origin {
            request: &write(&document)?,
            provider: answer.provider.name(),
            model: &answer.model,
            bms: &laid.written.bytes,
        };
        if !self.store_chart(account_id, &chart, &origin).await? {
            return Err(too_many_charts());
        }

        // The chart is there now. The next one puts what is missing into the folder, and without the pattern its runs are only analyzed
        // less closely.
        if let Err(error) = insist(|| self.fill_training_folder(account_id, order.language)).await {
            tracing::error!(?error, step = "folder", "a step after storing a training chart failed");
        }
        if let Err(error) = insist(|| self.store_own_pattern(account_id, &laid.pattern)).await {
            tracing::error!(?error, step = "pattern", "a step after storing a training chart failed");
        }
        Ok(chart)
    }

    async fn lay_plan(&self, order: &Order, plan: &Plan, id: &str, created_at: i64) -> Result<Laid> {
        let (plan, input) = (plan.clone(), order.input.clone());
        let (id, account_id, intensity) = (id.to_owned(), order.account_id.clone(), order.request.intensity);
        let work = move || {
            let keys: Vec<&str> = input.allowed_keys.iter().map(String::as_str).collect();
            let chart = NewChart {
                id: &id,
                account_id: &account_id,
                created_at,
                intensity,
            };
            correct(&plan, &keys, &input.bounds).map(|corrected| lay(&chart, corrected))
        };
        let laid = heavy::run(Domain::Rbms, Lane::Shared, work).await?;
        laid.map_err(|error| RbmsError::from(Code::AiOutputInvalid).with_cause(error.to_string()))
    }

    async fn store_own_pattern(&self, account_id: &str, pattern: &[u8]) -> Result<()> {
        let pattern = pattern.to_vec();
        let pattern = heavy::run(Domain::Rbms, Lane::Shared, move || PreparedPattern::read(&pattern)).await??;
        self.store_pattern(pattern, Some(account_id)).await?;
        Ok(())
    }

    /// Puts all charts of a player that are missing there at the top of the folder for them. If somebody changes the folder in the
    /// meantime, it stays as it is, and the next chart fills it.
    async fn fill_training_folder(&self, account_id: &str, language: Language) -> Result<()> {
        let folder_id = match self.linked_folder(account_id).await? {
            Some(folder_id) => folder_id,
            None => self.create_training_folder(account_id, language).await?,
        };
        let Some(folder) = self.folder(account_id, &folder_id, None).await? else {
            return Ok(());
        };
        let charts = self.stored_charts(account_id, usize::MAX).await?;
        let is_missing = |chart: &&StoredChart| folder.items.iter().all(|item| item.md5 != chart.md5);
        let added: Vec<_> = charts.iter().filter(is_missing).collect();
        if added.is_empty() {
            return Ok(());
        }
        let mut items: Vec<_> = added.iter().copied().map(folder_item).collect();
        items.extend(folder.items.into_iter().map(|item| NewFolderItem {
            md5: item.md5,
            sha256: Some(item.sha256).filter(|sha256| !sha256.is_empty()),
            title: item.title,
            artist: item.artist,
            note: item.note,
        }));
        let content = FolderContent {
            items,
            base_updated_at: Some(folder.summary.updated_at),
            ..FolderContent::default()
        };
        match self.replace_folder(account_id, &folder_id, &content).await {
            Err(error) if error.code() == Code::IrFolderConflict => return Ok(()),
            replaced => drop(replaced?),
        }
        // Somebody may have deleted one of them since they were read.
        let charts = self.stored_charts(account_id, usize::MAX).await?;
        for gone in added.iter().filter(|added| charts.iter().all(|chart| chart.id != added.id)) {
            self.forget_deleted_chart(account_id, &gone.md5).await;
        }
        Ok(())
    }

    async fn take_out_of_folders(&self, account_id: &str, md5: &str) -> Result<()> {
        for folder_id in self.folders_with(account_id, md5).await? {
            match self.remove_from_folder(account_id, &folder_id, &[md5.to_owned()]).await {
                Err(error) if error.code() == Code::IrFolderNotFound => {}
                changed => drop(changed?),
            }
        }
        Ok(())
    }

    /// Takes a chart that is deleted already out of the folders that got it meanwhile.
    async fn forget_deleted_chart(&self, account_id: &str, md5: &str) {
        if let Err(error) = insist(|| self.take_out_of_folders(account_id, md5)).await {
            tracing::error!(?error, step = "folder", "a step after deleting a training chart failed");
        }
    }

    /// Creates the folder for training charts and returns its id. When two are created at once, the later one goes away again.
    async fn create_training_folder(&self, account_id: &str, language: Language) -> Result<String> {
        let (name, description) = folder_texts(language);
        let now = Timestamp::now();
        let created = match self.create_folder(account_id, name, description).await {
            Err(error) if error.code() == Code::IrFolderNameTaken => {
                let dated = format!("{name} {}", now.utc().date_naive());
                self.create_folder(account_id, &dated, description).await?
            }
            created => created?,
        };
        let linked = self.link_folder(account_id, &created, now.millis()).await?;
        if linked != created {
            insist(|| self.remove_folder(account_id, &created)).await?;
        }
        Ok(linked)
    }

    /// Counts what would go away with a chart, and what would stay.
    pub async fn training_removal(&self, account_id: &str, id: &str) -> Result<Removal> {
        let chart = self.stored_chart(account_id, id).await?.ok_or_else(missing)?;
        self.removal_of(account_id, &chart).await
    }

    async fn removal_of(&self, account_id: &str, chart: &StoredChart) -> Result<Removal> {
        let folders = self.folders_with(account_id, &chart.md5).await?;
        let (scores, replays) = self.count_results(account_id, &chart.sha256).await?;
        Ok(Removal {
            removes: Removed {
                training_chart: 1,
                folder_items: folders.len(),
            },
            keeps: Kept {
                chart_pattern: self.chart_features(&[&chart.md5]).await?.len(),
                scores,
                traces: self.trace_count(account_id, &chart.sha256).await?,
                replays,
            },
        })
    }

    /// Deletes a chart and takes it out of all folders of the player. Its runs stay.
    pub async fn remove_training_chart(&self, account_id: &str, id: &str) -> Result<CompletedRemoval> {
        let chart = self.stored_chart(account_id, id).await?.ok_or_else(missing)?;
        let removal = self.removal_of(account_id, &chart).await?;
        let (rbms, account_id) = (self.clone(), account_id.to_owned());
        let work = async move {
            // There may be no room to change a folder. The chart goes last, so that the player can try again then.
            rbms.take_out_of_folders(&account_id, &chart.md5).await?;
            if !rbms.delete_chart(&account_id, &chart.id).await? {
                return Err(missing());
            }
            // Until then, another chart that was made may have put this one back.
            rbms.forget_deleted_chart(&account_id, &chart.md5).await;
            Ok(CompletedRemoval { removal, removed: true })
        };
        self.services.background.complete(REMOVAL, work).await
    }

    /// Packs a chart for whoever knows its id.
    pub async fn training_archive(&self, id: &str) -> Result<Archive> {
        if !is_chart_id(id) {
            return Err(missing());
        }
        let chart = self.chart_bytes(id).await?.ok_or_else(missing)?;
        let name = format!("rbms-training-{}.zip", short_id(id));
        let id = id.to_owned();
        let bytes = heavy::run(Domain::Rbms, Lane::Shared, move || pack(&id, &chart)).await?;
        Ok(Archive { name, bytes })
    }
}

#[cfg(test)]
mod tests;
