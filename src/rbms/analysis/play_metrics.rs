use std::{collections::BTreeMap, ops::Range};

use serde::{Deserialize, Serialize};

use super::{
    bp_runs::{BpRuns, RunNote, compute_bp_runs},
    constants::{
        ANALYSIS_VERSION, BpmBand, CONTEXT_TOP_TAGS, DENSITY_BUCKET_TOP, DENSITY_BUCKET_WIDTH, GAUGE_DROP_LOOKBACK_MS, Hand, LANE_HANDS,
        LANE_NAMES, MICROS_PER_MILLI, NPS_SUMMARY_DECIMALS, PEAK_NPS_DECIMALS, SCRATCH_LANE, SEGMENT_COUNT, SEGMENT_TOP_TAGS,
        SOFLAN_PHASE_US, SOFLAN_SETTLED_US, TIMING_HISTOGRAM_RANGE_MS,
    },
    gauge::GaugeDrop,
    local_density::{DensityContext, LocalDensity, PeakNps, local_densities, nps_bin, nps_bin_key, peak_nps, peak_rows_per_second},
    number::{count, float, index, round_ratio, round_to_decimals, sum, whole},
    pattern_tags::{
        Pattern, PatternTag, SoflanEvent, TagSet, TempoLookup, classify_pattern, density_window, density_window_counts, soflan_events,
    },
    play_cells::{CompactCell, EX_PER_PGREAT, Grade, Group, Hit, TagCounts, TagNotes, TimingMoments},
    record::Record,
    tag_combos::{Combo, compute_tag_combos},
};
use crate::javascript::number::round;

/// What became of a note. A note that took no judgement has no grade.
#[derive(Clone, Copy, Debug)]
pub struct Judgement {
    pub grade: Option<Grade>,
    pub err_us: i64,
}

/// A part of a training chart.
#[derive(Clone, Debug, Deserialize)]
pub struct TrainingSpan {
    pub index: i64,
    pub kind: String,
    pub focus_key: String,
    pub from_us: i64,
    pub to_us: i64,
}

pub struct PlayMetricsInput<'a> {
    /// The notes on the lanes that the player saw, ordered by time.
    pub pattern: &'a Pattern,
    /// One for each note.
    pub judgements: &'a [Judgement],
    pub empty_poor_times_us: &'a [i64],
    pub length_us: f64,
    pub gauge_drops: &'a [GaugeDrop],
    /// Nothing unless this is a training chart.
    pub training: Option<&'a [TrainingSpan]>,
}

/// How many notes were early or late, by judgement.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct SideCounts {
    pub pgreat: i64,
    pub great: i64,
    pub good: i64,
    pub bad: i64,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Tally {
    pub pgreat: i64,
    pub great: i64,
    pub good: i64,
    pub bad: i64,
    pub poor: i64,
    pub fast: SideCounts,
    pub slow: SideCounts,
    pub notes: i64,
    pub ex_score: i64,
    /// Nothing without a judged note, which is not the same as 0.
    pub ex_ratio: Option<f64>,
}

impl Tally {
    fn add(&mut self, Hit { grade, err_us }: Hit) {
        let side = if err_us >= 0 { &mut self.fast } else { &mut self.slow };
        match grade {
            Grade::PGreat => {
                self.pgreat += 1;
                side.pgreat += 1;
            }
            Grade::Great => {
                self.great += 1;
                side.great += 1;
            }
            Grade::Good => {
                self.good += 1;
                side.good += 1;
            }
            Grade::Bad => {
                self.bad += 1;
                side.bad += 1;
            }
            Grade::Poor => self.poor += 1,
        }
        self.notes += 1;
        self.ex_score += grade.ex_score();
    }

    fn finish(mut self) -> Self {
        self.ex_ratio = (self.notes > 0).then(|| round_ratio(float(self.ex_score) / float(EX_PER_PGREAT * self.notes)));
        self
    }
}

impl FromIterator<Hit> for Tally {
    fn from_iter<I: IntoIterator<Item = Hit>>(hits: I) -> Self {
        let mut tally = Self::default();
        for hit in hits {
            tally.add(hit);
        }
        tally.finish()
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct TimingBucket {
    pub ms: i64,
    pub notes: i64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct TimingSummary {
    pub notes: i64,
    pub mean_us: i64,
    pub median_us: i64,
    pub stdev_us: i64,
    pub iqr_us: i64,
    pub histogram_ms: Vec<TimingBucket>,
}

/// One of the equal parts of a play.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Segment {
    pub id: String,
    pub from_ms: i64,
    pub to_ms: i64,
    /// The judged notes of the chart, whether the player reached them or not.
    pub chart_notes: i64,
    pub notes: i64,
    pub ex_score: i64,
    pub bp: i64,
    pub combo_breaks: i64,
    pub fast: i64,
    pub slow: i64,
    pub peak_nps: f64,
    pub mean_err_us: Option<i64>,
    pub top_tags: Vec<TagNotes>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct LaneTiming {
    pub notes: i64,
    pub mean_us: i64,
    pub moments: TimingMoments,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct Fatigue {
    pub first_third_ex_ratio: Option<f64>,
    pub last_third_ex_ratio: Option<f64>,
    pub delta: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct NpsCell {
    #[serde(flatten)]
    pub all: CompactCell,
    pub burst: CompactCell,
    pub sustained: CompactCell,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct LaneBp {
    pub notes: i64,
    pub bp: i64,
}

/// What the chart held around a drop of the gauge.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct GaugeDropContext {
    pub from_ms: i64,
    pub to_ms: i64,
    pub chart_notes: i64,
    pub bp: i64,
    pub mean_nps: f64,
    pub top_tags: Vec<TagNotes>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct SoflanPhases {
    pub events: i64,
    pub before: CompactCell,
    pub after: CompactCell,
    pub settled: CompactCell,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct TrainingSection {
    pub index: i64,
    pub kind: String,
    pub focus_key: String,
    pub from_ms: i64,
    pub to_ms: i64,
    pub chart_notes: i64,
    #[serde(flatten)]
    pub cell: CompactCell,
    pub moments: TimingMoments,
}

/// Whose lanes the figures are about.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    /// The chart's own.
    Original,
    /// What the player saw.
    Played,
}

/// The figures of one play.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct PlayMetrics {
    pub analysis_version: i64,
    pub layout: Layout,
    pub overall: Tally,
    pub by_tag: Record<PatternTag, Tally>,
    pub by_lane: Record<String, Tally>,
    pub by_density: Record<String, Tally>,
    pub segments: Vec<Segment>,
    pub empty_poor: i64,
    pub timing: TimingSummary,
    pub timing_by_lane: Record<String, LaneTiming>,
    pub fatigue: Fatigue,
    pub by_nps: Record<String, NpsCell>,
    pub peak_nps: PeakNps,
    pub peak_rps_2s: f64,
    pub timing_by_tag: Record<PatternTag, TimingMoments>,
    pub by_hand: Record<Hand, CompactCell>,
    pub timing_by_hand: Record<Hand, TimingMoments>,
    pub lane_bp: Record<String, LaneBp>,
    pub bp_runs: BpRuns,
    pub gauge_drop_contexts: Vec<GaugeDropContext>,
    pub gauge_drop_tag_totals: Record<PatternTag, i64>,
    pub gauge_drop_notes: i64,
    pub by_combo: Record<Combo, CompactCell>,
    pub by_tag_solo: Record<PatternTag, CompactCell>,
    pub by_bpm_band: Record<BpmBand, CompactCell>,
    pub soflan_phase: SoflanPhases,
    pub training_sections: Option<Vec<TrainingSection>>,
}

/// The value at a share of the ascending values, between two of them if need be.
fn quantile(sorted: &[f64], share: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let position = float(count(sorted.len()) - 1) * share;
    let [lower, upper] = [position.floor(), position.ceil()].map(|at| sorted[index(whole(at))]);
    lower + (upper - lower) * (position - position.floor())
}

/// How early and late notes were hit, in microseconds and as a histogram of whole milliseconds.
pub fn summarize_timing(errors_us: impl IntoIterator<Item = i64>) -> TimingSummary {
    let mut errors: Vec<i64> = errors_us.into_iter().collect();
    errors.sort_unstable();
    let sorted: Vec<f64> = errors.iter().copied().map(float).collect();
    let notes = count(sorted.len());
    let average = |total: f64| if notes > 0 { total / float(notes) } else { 0.0 };
    let mean = average(sum(sorted.iter().copied()));
    let variance = average(sum(sorted.iter().map(|value| (value - mean) * (value - mean))));
    let histogram_ms = errors
        .chunk_by(|left, right| left / MICROS_PER_MILLI == right / MICROS_PER_MILLI)
        .map(|bucket| TimingBucket {
            ms: bucket[0] / MICROS_PER_MILLI,
            notes: count(bucket.len()),
        })
        .filter(|bucket| bucket.ms.abs() <= TIMING_HISTOGRAM_RANGE_MS)
        .collect();
    TimingSummary {
        notes,
        mean_us: whole(round(mean)),
        median_us: whole(round(quantile(&sorted, 0.5))),
        stdev_us: whole(round(variance.sqrt())),
        iqr_us: whole(round(quantile(&sorted, 0.75) - quantile(&sorted, 0.25))),
        histogram_ms,
    }
}

fn density_bucket(notes: i64) -> String {
    if notes >= DENSITY_BUCKET_TOP {
        return format!("{DENSITY_BUCKET_TOP}+");
    }
    let low = notes / DENSITY_BUCKET_WIDTH * DENSITY_BUCKET_WIDTH;
    format!("{low}-{}", low + DENSITY_BUCKET_WIDTH - 1)
}

/// Names a lane. Lanes that seven keys do not have go by their number.
fn lane_name(lane: u8) -> String {
    LANE_NAMES
        .get(usize::from(lane))
        .map_or_else(|| lane.to_string(), |name| (*name).to_owned())
}

/// Orders lanes the way the original writes them: those with a number for a name come first.
fn lane_order(lane: u8) -> (bool, u8) {
    (lane == SCRATCH_LANE, lane)
}

type LaneOrder = (bool, u8);

/// A judged note of the chart.
#[derive(Clone, Copy)]
struct ChartNote {
    time_us: i64,
    lane: u8,
    tags: TagSet,
    density: LocalDensity,
    judgement: Judgement,
}

/// A note that took a judgement.
#[derive(Clone, Copy)]
struct JudgedNote {
    note: ChartNote,
    hit: Hit,
}

fn group_by<K: Ord>(entries: impl Iterator<Item = (K, Hit)>) -> BTreeMap<K, Group> {
    entries.fold(BTreeMap::new(), |mut groups: BTreeMap<K, Group>, (key, hit)| {
        groups.entry(key).or_default().add(hit);
        groups
    })
}

fn tally_by<K: PartialEq>(entries: impl Iterator<Item = (K, Hit)>) -> Record<K, Tally> {
    let mut tallies = Record::default();
    for (key, hit) in entries {
        tallies.get_or_insert_with(key, Tally::default).add(hit);
    }
    tallies
        .into_entries()
        .into_iter()
        .map(|(key, tally)| (key, tally.finish()))
        .collect()
}

fn cells_of<K: Copy>(groups: &BTreeMap<K, Group>) -> Record<K, CompactCell> {
    groups.iter().map(|(key, group)| (*key, group.cell)).collect()
}

fn moments_of<K: Copy>(groups: &BTreeMap<K, Group>) -> Record<K, TimingMoments> {
    groups.iter().map(|(key, group)| (*key, group.moments.finish())).collect()
}

/// Splits a play into equal parts.
#[derive(Clone, Copy)]
struct Segments {
    length_us: f64,
}

impl Segments {
    fn at(self, time_us: i64) -> usize {
        let at = (float(time_us) * float(SEGMENT_COUNT) / self.length_us).floor();
        index(whole(at).min(SEGMENT_COUNT - 1))
    }

    fn edge_ms(self, at: i64) -> i64 {
        whole((float(at) * self.length_us / float(SEGMENT_COUNT) / float(MICROS_PER_MILLI)).floor())
    }

    fn summarize(self, chart: &[ChartNote], judged: &[JudgedNote], empty_poor_times_us: &[i64]) -> Vec<Segment> {
        #[derive(Clone, Default)]
        struct Part {
            chart_notes: i64,
            peak_nps: f64,
            tags: TagCounts,
            cell: CompactCell,
            combo_breaks: i64,
            timed: i64,
            err_us: f64,
        }
        let mut parts = vec![Part::default(); index(SEGMENT_COUNT)];
        for note in chart {
            let part = &mut parts[self.at(note.time_us)];
            part.chart_notes += 1;
            part.peak_nps = part.peak_nps.max(note.density.nps2);
            part.tags.add(note.tags);
        }
        let mut is_combo = false;
        for JudgedNote { note, hit } in judged {
            let part = &mut parts[self.at(note.time_us)];
            part.cell.add(*hit);
            if hit.grade != Grade::Poor {
                part.timed += 1;
                part.err_us += float(hit.err_us);
            }
            let is_break = hit.grade.is_break();
            part.combo_breaks += i64::from(is_break && is_combo);
            is_combo = !is_break;
        }
        for time_us in empty_poor_times_us {
            parts[self.at(*time_us)].cell.bp += 1;
        }
        (0..)
            .zip(parts)
            .map(|(at, part)| Segment {
                id: format!("s{at:02}"),
                from_ms: self.edge_ms(at),
                to_ms: self.edge_ms(at + 1),
                chart_notes: part.chart_notes,
                notes: part.cell.notes,
                ex_score: part.cell.ex_score,
                bp: part.cell.bp,
                combo_breaks: part.combo_breaks,
                fast: part.cell.fast,
                slow: part.cell.slow,
                peak_nps: round_to_decimals(part.peak_nps, PEAK_NPS_DECIMALS),
                mean_err_us: (part.timed > 0).then(|| whole(round(part.err_us / float(part.timed)))),
                top_tags: part.tags.top(SEGMENT_TOP_TAGS),
            })
            .collect()
    }
}

/// How much worse the last third of a play went than the first.
fn fatigue_of(judged: &[JudgedNote], length_us: f64) -> Fatigue {
    let third = |is_in: &dyn Fn(f64) -> bool| {
        let notes = judged.iter().filter(|entry| is_in(float(entry.note.time_us) * 3.0));
        notes.map(|entry| entry.hit).collect::<Tally>().ex_ratio
    };
    let first = third(&|tripled| tripled < length_us);
    let last = third(&|tripled| tripled >= length_us * 2.0);
    Fatigue {
        first_third_ex_ratio: first,
        last_third_ex_ratio: last,
        delta: first.zip(last).map(|(first, last)| round_ratio(last - first)),
    }
}

fn nps_cells(judged: &[JudgedNote]) -> Record<String, NpsCell> {
    let mut cells: BTreeMap<i64, NpsCell> = BTreeMap::new();
    for JudgedNote { note, hit } in judged {
        let cell = cells.entry(nps_bin(note.density.nps2)).or_default();
        cell.all.add(*hit);
        match note.density.context {
            DensityContext::Burst => cell.burst.add(*hit),
            DensityContext::Sustained => cell.sustained.add(*hit),
            DensityContext::Mixed => {}
        }
    }
    cells.into_iter().map(|(bin, cell)| (nps_bin_key(bin), cell)).collect()
}

fn lane_timings(judged: &[JudgedNote], lanes: &BTreeMap<LaneOrder, Group>) -> Record<String, LaneTiming> {
    let mut timed: BTreeMap<LaneOrder, (i64, f64)> = BTreeMap::new();
    for JudgedNote { note, hit } in judged.iter().filter(|entry| entry.hit.grade.is_clean()) {
        let (notes, err_us) = timed.entry(lane_order(note.lane)).or_default();
        *notes += 1;
        *err_us += float(hit.err_us);
    }
    timed
        .into_iter()
        .map(|(lane, (notes, err_us))| {
            let timing = LaneTiming {
                notes,
                mean_us: whole(round(err_us / float(notes))),
                moments: lanes.get(&lane).copied().unwrap_or_default().moments.finish(),
            };
            (lane_name(lane.1), timing)
        })
        .collect()
}

/// Where the notes are that belong to a drop.
fn drop_places(drop: &GaugeDrop, chart: &[ChartNote]) -> Range<usize> {
    let micros = |ms: i64| ms.saturating_mul(MICROS_PER_MILLI);
    let [from_us, to_us] = [micros(drop.from_ms - GAUGE_DROP_LOOKBACK_MS), micros(drop.to_ms)];
    let end = chart.partition_point(|note| note.time_us <= to_us);
    chart[..end].partition_point(|note| note.time_us < from_us)..end
}

/// The notes up to a place of the chart.
#[derive(Clone, Copy, Default)]
struct NotesBefore {
    bp: i64,
    tags: TagCounts,
}

#[derive(Default)]
struct GaugeDropFigures {
    contexts: Vec<GaugeDropContext>,
    /// The judged notes of all drops, each counted once.
    tags: TagCounts,
    notes: i64,
}

/// What the chart held around the drops. The notes are ordered by time. Many drops may share many notes, so only the densities are
/// read again for each drop, whose sum depends on where it starts.
fn gauge_drop_figures(drops: &[GaugeDrop], chart: &[ChartNote]) -> GaugeDropFigures {
    let mut figures = GaugeDropFigures::default();
    if drops.is_empty() {
        return figures;
    }
    let nps: Vec<_> = chart.iter().map(|note| note.density.nps2).collect();
    let mut before = vec![NotesBefore::default()];
    before.extend(chart.iter().scan(NotesBefore::default(), |so_far, note| {
        so_far.bp += i64::from(note.judgement.grade.is_some_and(Grade::is_break));
        so_far.tags.add(note.tags);
        Some(*so_far)
    }));
    // How many more drops hold a note than the one before it.
    let mut changes = vec![0_i64; chart.len() + 1];
    for drop in drops {
        let places = drop_places(drop, chart);
        changes[places.start] += 1;
        changes[places.end] -= 1;
        let [start, end] = [places.start, places.end].map(|at| &before[at]);
        let notes = count(places.len());
        figures.contexts.push(GaugeDropContext {
            from_ms: drop.from_ms,
            to_ms: drop.to_ms,
            chart_notes: notes,
            bp: end.bp - start.bp,
            mean_nps: if notes > 0 {
                round_to_decimals(sum(nps[places].iter().copied()) / float(notes), NPS_SUMMARY_DECIMALS)
            } else {
                0.0
            },
            top_tags: end.tags.since(&start.tags).top(CONTEXT_TOP_TAGS),
        });
    }
    let mut holding = 0;
    for (note, change) in chart.iter().zip(changes) {
        holding += change;
        if holding > 0 && note.judgement.grade.is_some() {
            figures.tags.add(note.tags);
            figures.notes += 1;
        }
    }
    figures
}

enum SoflanPhase {
    Before,
    After,
    Settled,
}

/// Finds which part of the nearest tempo change a time is in.
struct SoflanLookup {
    events: Vec<SoflanEvent>,
    /// No event reaches further.
    reach_us: i64,
}

impl SoflanLookup {
    fn new(mut events: Vec<SoflanEvent>) -> Self {
        events.sort_by_key(|event| event.time_us);
        let longest_stop = events.iter().map(|event| event.stop_us).max().unwrap_or_default().max(0);
        Self {
            events,
            reach_us: longest_stop + SOFLAN_SETTLED_US,
        }
    }

    fn phase_at(&self, time_us: i64) -> Option<SoflanPhase> {
        let (past, coming) = self.events.split_at(self.events.partition_point(|event| event.time_us <= time_us));
        let earlier = past
            .iter()
            .rev()
            .take_while(|event| event.time_us >= time_us - self.reach_us)
            .find(|event| time_us < event.time_us + event.stop_us + SOFLAN_SETTLED_US);
        let later = coming.first().filter(|event| event.time_us - time_us <= SOFLAN_PHASE_US);
        match (earlier, later) {
            (Some(earlier), later) if later.is_none_or(|later| time_us - earlier.time_us <= later.time_us - time_us) => {
                let is_after = time_us < earlier.time_us + earlier.stop_us + SOFLAN_PHASE_US;
                Some(if is_after { SoflanPhase::After } else { SoflanPhase::Settled })
            }
            (_, later) => later.map(|_| SoflanPhase::Before),
        }
    }
}

fn soflan_phases(pattern: &Pattern, judged: &[JudgedNote]) -> SoflanPhases {
    let events = soflan_events(&pattern.tempo, pattern.init_bpm);
    let mut phases = SoflanPhases {
        events: count(events.len()),
        ..SoflanPhases::default()
    };
    let lookup = SoflanLookup::new(events);
    for JudgedNote { note, hit } in judged {
        match lookup.phase_at(note.time_us) {
            Some(SoflanPhase::Before) => phases.before.add(*hit),
            Some(SoflanPhase::After) => phases.after.add(*hit),
            Some(SoflanPhase::Settled) => phases.settled.add(*hit),
            None => {}
        }
    }
    phases
}

fn training_section(span: &TrainingSpan, chart: &[ChartNote], judged: &[JudgedNote]) -> TrainingSection {
    let is_in = |note: &ChartNote| (span.from_us..span.to_us).contains(&note.time_us);
    let mut group = Group::default();
    for entry in judged.iter().filter(|entry| is_in(&entry.note)) {
        group.add(entry.hit);
    }
    TrainingSection {
        index: span.index,
        kind: span.kind.clone(),
        focus_key: span.focus_key.clone(),
        from_ms: span.from_us.div_euclid(MICROS_PER_MILLI),
        to_ms: span.to_us.div_euclid(MICROS_PER_MILLI),
        chart_notes: count(chart.iter().filter(|note| is_in(note)).count()),
        cell: group.cell,
        moments: group.moments.finish(),
    }
}

/// The judged notes of the chart with what is known about them.
fn chart_notes(input: &PlayMetricsInput<'_>) -> Vec<ChartNote> {
    let notes = &input.pattern.notes;
    notes
        .iter()
        .zip(classify_pattern(input.pattern))
        .zip(local_densities(notes))
        .zip(input.judgements)
        .filter(|(((note, _), _), _)| note.kind.is_judged())
        .map(|(((note, tags), density), judgement)| ChartNote {
            time_us: note.time_us,
            lane: note.lane,
            tags,
            density,
            judgement: *judgement,
        })
        .collect()
}

/// The figures of a play from its notes as the client judged them. Those that add up across plays are kept as sums.
pub fn compute_play_metrics(input: &PlayMetricsInput<'_>) -> PlayMetrics {
    let notes = &input.pattern.notes;
    let chart = chart_notes(input);
    let judged: Vec<JudgedNote> = chart
        .iter()
        .filter_map(|note| {
            let Judgement { grade, err_us } = note.judgement;
            grade.map(|grade| JudgedNote {
                note: *note,
                hit: Hit { grade, err_us },
            })
        })
        .collect();
    let hits = || judged.iter().map(|entry| entry.hit);
    let tagged = || judged.iter().flat_map(|entry| entry.note.tags.iter().map(|tag| (tag, entry.hit)));

    let length_us = if input.length_us > 0.0 {
        input.length_us
    } else {
        float(notes.iter().map(|note| note.time_us).max().unwrap_or_default() + 1)
    };
    let window_counts = density_window_counts(notes);
    let tempo = TempoLookup::new(input.pattern);

    let mut by_tag = tally_by(tagged()).into_entries();
    by_tag.sort_by_key(|(tag, _)| *tag);
    let mut by_lane = tally_by(judged.iter().map(|entry| (lane_order(entry.note.lane), entry.hit))).into_entries();
    by_lane.sort_by_key(|(lane, _)| *lane);
    let tags = group_by(tagged());
    let lanes = group_by(judged.iter().map(|entry| (lane_order(entry.note.lane), entry.hit)));
    let hands = group_by(
        judged
            .iter()
            .filter_map(|entry| LANE_HANDS.get(usize::from(entry.note.lane)).map(|hand| (*hand, entry.hit))),
    );
    let bands = group_by(
        judged
            .iter()
            .map(|entry| (BpmBand::of(tempo.bpm_at(entry.note.time_us)), entry.hit)),
    );
    let (by_combo, by_tag_solo) = compute_tag_combos(judged.iter().map(|entry| (entry.note.tags, entry.hit)));
    let run_notes: Vec<_> = judged
        .iter()
        .map(|JudgedNote { note, hit }| RunNote {
            time_us: note.time_us,
            grade: hit.grade,
            tags: note.tags,
            nps2: note.density.nps2,
        })
        .collect();
    let drops = gauge_drop_figures(input.gauge_drops, &chart);

    PlayMetrics {
        analysis_version: ANALYSIS_VERSION,
        layout: Layout::Played,
        overall: hits().collect(),
        by_tag: by_tag.into_iter().collect(),
        by_lane: by_lane.into_iter().map(|((_, lane), tally)| (lane_name(lane), tally)).collect(),
        by_density: tally_by(judged.iter().map(|entry| {
            let notes = window_counts[density_window(entry.note.time_us)];
            (density_bucket(notes), entry.hit)
        })),
        segments: Segments { length_us }.summarize(&chart, &judged, input.empty_poor_times_us),
        empty_poor: count(input.empty_poor_times_us.len()),
        timing: summarize_timing(hits().filter(|hit| hit.grade.is_clean()).map(|hit| hit.err_us)),
        timing_by_lane: lane_timings(&judged, &lanes),
        fatigue: fatigue_of(&judged, length_us),
        by_nps: nps_cells(&judged),
        peak_nps: peak_nps(notes),
        peak_rps_2s: peak_rows_per_second(notes),
        timing_by_tag: moments_of(&tags),
        by_hand: cells_of(&hands),
        timing_by_hand: moments_of(&hands),
        lane_bp: lanes
            .iter()
            .map(|((_, lane), Group { cell, .. })| {
                let bp = LaneBp {
                    notes: cell.notes,
                    bp: cell.bp,
                };
                (lane_name(*lane), bp)
            })
            .collect(),
        bp_runs: compute_bp_runs(&run_notes),
        gauge_drop_contexts: drops.contexts,
        gauge_drop_tag_totals: drops.tags.to_record(),
        gauge_drop_notes: drops.notes,
        by_combo,
        by_tag_solo,
        by_bpm_band: cells_of(&bands),
        soflan_phase: soflan_phases(input.pattern, &judged),
        training_sections: input
            .training
            .map(|spans| spans.iter().map(|span| training_section(span, &chart, &judged)).collect()),
    }
}
