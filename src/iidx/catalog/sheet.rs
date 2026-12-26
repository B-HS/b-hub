use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

use chrono::NaiveDate;
use regex::Regex;
use scraper::{ElementRef, Html, Node, Selector};
use unicode_normalization::UnicodeNormalization;

use crate::{
    iidx::chart_title::chart_id,
    javascript::text::{WHITESPACE, is_whitespace, trim},
};

/// The order of the rows.
const RANKS: [&str; 10] = ["F", "E", "D", "C", "B", "B+", "A", "A+", "S", "S+"];
const DIFFICULTY_SUFFIXES: [(&str, &str); 4] = [("[H]", "H"), ("[h]", "H"), ("[L]", "L"), ("[l]", "L")];
const DEFAULT_DIFFICULTY: &str = "A";
const COUNT_LABEL: &str = "譜面";
const RANK_COLUMN: usize = 1;
const FIRST_VERSION_COLUMN: usize = 2;
/// Rows begin with their number and a rank, and end with the same rank.
const MIN_COLUMNS: usize = 4;
const MAX_CELL_SPAN: usize = 64;
const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;
/// `Date.UTC` takes smaller numbers for years of the last century, so the original does not accept them.
const MIN_YEAR: i32 = 100;
const RED: [&str; 2] = ["#ff0000", "rgb(255, 0, 0)"];

static TABLE: LazyLock<Selector> = LazyLock::new(|| selector("table.waffle"));
static ROW: LazyLock<Selector> = LazyLock::new(|| selector("tr"));
static UNREADABLE: LazyLock<Selector> = LazyLock::new(|| selector("template, select"));
static STYLE: LazyLock<Selector> = LazyLock::new(|| selector("style"));
static COUNT: LazyLock<Regex> = LazyLock::new(|| pattern(&format!("([0-9]+)[{WHITESPACE}]*{COUNT_LABEL}")));
static COLOR: LazyLock<Regex> =
    LazyLock::new(|| pattern(&format!("(?:^|;)[{WHITESPACE}]*(?i-u:color)[{WHITESPACE}]*:[{WHITESPACE}]*([^;]+)")));
static IMPORTANT: LazyLock<Regex> = LazyLock::new(|| pattern(&format!("[{WHITESPACE}]*!important[{WHITESPACE}]*$")));
static CLASS_RULE: LazyLock<Regex> = LazyLock::new(|| pattern(&format!(r"\.([A-Za-z][A-Za-z0-9_-]*)[{WHITESPACE}]*\{{([^}}]*)\}}")));
static UPDATED_ON: LazyLock<Regex> = LazyLock::new(|| {
    let separator = format!("[{WHITESPACE}]*[/-][{WHITESPACE}]*");
    pattern(&format!(
        "最終更新[{WHITESPACE}]*([0-9]{{4}}){separator}([0-9]{{1,2}}){separator}([0-9]{{1,2}})"
    ))
});

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ParseError {
    #[error("원본 표를 찾을 수 없습니다.")]
    NoTable,
    #[error("원본 표에 해석할 수 없는 태그가 있습니다.")]
    UnreadableMarkup,
    #[error("원본 표의 셀 병합 구조를 해석할 수 없습니다.")]
    CellSpan,
    #[error("원본 표의 표시 곡 수가 올바르지 않습니다.")]
    InvalidCount,
    #[error("원본 표의 곡 수 헤더가 없습니다.")]
    NoCount,
    #[error("원본 표의 버전 헤더를 찾을 수 없습니다.")]
    NoVersions,
    #[error("원본 표의 양쪽 난이도 표기가 일치하지 않습니다.")]
    RanksDiffer,
    #[error("버전이 없는 열에서 곡을 찾았습니다.")]
    ChartWithoutVersion,
    #[error("원본 표에 중복된 곡이 있습니다.")]
    DuplicateChart,
    #[error("원본 표의 난이도 행이 누락되었거나 순서가 잘못되었습니다.")]
    RankOrder,
    #[error("원본 표의 표시 곡 수와 실제 곡 수가 다릅니다.")]
    WrongCount,
    #[error("노마게와 하드 표의 표시 곡 수가 다릅니다.")]
    CountsDiffer,
    #[error("같은 곡의 원본 버전 표기가 서로 다릅니다.")]
    VersionsDiffer,
    #[error("노마게와 하드 표의 곡 구성이 서로 다릅니다.")]
    ChartsDiffer,
    #[error("원본 표의 갱신일을 해석할 수 없습니다.")]
    InvalidDate,
}

/// A chart in one of the two tables.
pub struct SheetChart {
    pub id: String,
    pub title: String,
    pub difficulty: &'static str,
    pub version: String,
    pub rank: &'static str,
    pub is_personal: bool,
}

/// A piece of text in one color.
struct Run<'a> {
    text: &'a str,
    is_red: bool,
}

struct Line<'a> {
    title: &'a str,
    difficulty: &'static str,
    is_personal: bool,
}

/// Reads a table whose rows are ranks and whose columns are versions. Whatever is not as expected makes it fail, because a table that
/// is only half understood would take charts from the catalog.
pub fn read_charts(html: &str) -> Result<Vec<SheetChart>, ParseError> {
    let document = Html::parse_document(html);
    let table = document.select(&TABLE).next().ok_or(ParseError::NoTable)?;
    // Parsers do not agree on the text in these, and another title would be another chart.
    if table.select(&UNREADABLE).next().is_some() {
        return Err(ParseError::UnreadableMarkup);
    }
    let rows: Vec<_> = table.select(&ROW).map(cells).collect::<Result<_, _>>()?;
    let (header_index, expected_count) = find_header(&rows)?;
    let versions = read_versions(&rows[header_index]);
    if versions.iter().all(Option::is_none) {
        return Err(ParseError::NoVersions);
    }

    let class_colors = class_colors(&document);
    let mut ranks = Vec::new();
    let mut ids = HashSet::new();
    let mut charts = Vec::new();
    for (index, cells) in rows.iter().enumerate() {
        if index == header_index || cells.len() < MIN_COLUMNS {
            continue;
        }
        let name = normalize_rank(cells[RANK_COLUMN]);
        let Some(rank) = RANKS.into_iter().find(|rank| *rank == name) else {
            continue;
        };
        let last_column = cells.len() - 1;
        if normalize_rank(cells[last_column]) != rank {
            return Err(ParseError::RanksDiffer);
        }
        ranks.push(rank);

        for column in FIRST_VERSION_COLUMN..last_column {
            let cell = cells[column];
            if column > FIRST_VERSION_COLUMN && cells[column - 1] == cell {
                continue;
            }
            let Some(version) = versions.get(column).and_then(Option::as_ref) else {
                if trim(&text_of(cell)).is_empty() {
                    continue;
                }
                return Err(ParseError::ChartWithoutVersion);
            };
            for runs in read_lines(cell, &class_colors) {
                let text: String = runs.iter().map(|run| run.text).collect();
                let Some(line) = read_line(&text, &runs) else { continue };
                let id = chart_id(line.title, line.difficulty);
                if !ids.insert(id.clone()) {
                    return Err(ParseError::DuplicateChart);
                }
                charts.push(SheetChart {
                    id,
                    title: line.title.to_owned(),
                    difficulty: line.difficulty,
                    version: version.clone(),
                    rank,
                    is_personal: line.is_personal,
                });
            }
        }
    }

    if ranks != RANKS {
        return Err(ParseError::RankOrder);
    }
    if charts.len() as u64 != expected_count {
        return Err(ParseError::WrongCount);
    }
    Ok(charts)
}

/// Reads when the authors last changed the tables, if the introduction says so.
pub fn read_updated_on(html: &str) -> Result<Option<NaiveDate>, ParseError> {
    let document = Html::parse_document(html);
    let Some(table) = document.select(&TABLE).next() else {
        return Ok(None);
    };
    let text: String = text_of(table).nfkc().collect();
    let Some(date) = UPDATED_ON.captures(&text) else {
        return Ok(None);
    };
    let (_, [year, month, day]) = date.extract();
    let number = |digits: &str| digits.parse().map_err(|_| ParseError::InvalidDate);
    let year = year.parse().map_err(|_| ParseError::InvalidDate)?;
    let date = NaiveDate::from_ymd_opt(year, number(month)?, number(day)?);
    date.filter(|_| year >= MIN_YEAR).map(Some).ok_or(ParseError::InvalidDate)
}

/// Lists the cells of a row by column. Those that take several columns are there several times.
fn cells(row: ElementRef<'_>) -> Result<Vec<ElementRef<'_>>, ParseError> {
    let mut cells = Vec::new();
    for cell in row.child_elements().filter(|child| matches!(child.value().name(), "td" | "th")) {
        let span = cell.attr("colspan").map_or(Some(1), parse_span).ok_or(ParseError::CellSpan)?;
        cells.extend(std::iter::repeat_n(cell, span));
    }
    Ok(cells)
}

/// Reads a number the way `parseInt` does, which ignores what comes after it.
fn parse_span(text: &str) -> Option<usize> {
    let text = text.trim_start_matches(is_whitespace);
    let text = text.strip_prefix('+').unwrap_or(text);
    let end = text.find(|char: char| !char.is_ascii_digit()).unwrap_or(text.len());
    text[..end].parse().ok().filter(|span| (1..=MAX_CELL_SPAN).contains(span))
}

/// Finds the row that says how many charts there are.
fn find_header(rows: &[Vec<ElementRef<'_>>]) -> Result<(usize, u64), ParseError> {
    let mut header = None;
    for (index, cells) in rows.iter().enumerate() {
        let mut texts = cells.iter().map(|cell| text_of(*cell).nfkc().collect::<String>());
        let Some(text) = texts.find(|text| text.contains(COUNT_LABEL)) else {
            continue;
        };
        let Some(count) = COUNT.captures(&text) else { continue };
        let count = count[1].parse().ok().filter(|count| (1..=MAX_SAFE_INTEGER).contains(count));
        let count = count.filter(|_| header.is_none()).ok_or(ParseError::InvalidCount)?;
        header = Some((index, count));
    }
    header.ok_or(ParseError::NoCount)
}

/// Lists the versions by column.
fn read_versions(header: &[ElementRef<'_>]) -> Vec<Option<String>> {
    let last_column = header.len().saturating_sub(1);
    let version = |(column, cell): (usize, &ElementRef<'_>)| {
        let text = text_of(*cell);
        let version = trim(&text);
        let is_version = (FIRST_VERSION_COLUMN..last_column).contains(&column) && !version.is_empty();
        is_version.then(|| version.to_owned())
    };
    header.iter().enumerate().map(version).collect()
}

fn text_of(element: ElementRef<'_>) -> String {
    element.text().collect()
}

fn normalize_rank(cell: ElementRef<'_>) -> String {
    let text: String = text_of(cell).nfkc().collect();
    trim(&text).to_uppercase()
}

/// Whether declarations make text red, or nothing if they do not say what color it has.
fn is_red(declarations: &str) -> Option<bool> {
    let color = trim(&COLOR.captures(declarations)?[1]).to_lowercase();
    Some(RED.contains(&&*IMPORTANT.replace(&color, "")))
}

/// Finds the classes that give text a color, and whether that is red.
fn class_colors(document: &Html) -> HashMap<String, bool> {
    let styles: Vec<_> = document.select(&STYLE).map(text_of).collect();
    let styles = styles.join("\n");
    let rules = CLASS_RULE.captures_iter(&styles).map(|rule| rule.extract().1);
    rules
        .filter_map(|[class, declarations]| Some((class.to_owned(), is_red(declarations)?)))
        .collect()
}

/// Splits a cell where its lines break. The markup may be nested deeply, so this does not call itself.
fn read_lines<'a>(cell: ElementRef<'a>, class_colors: &HashMap<String, bool>) -> Vec<Vec<Run<'a>>> {
    let mut lines = vec![Vec::new()];
    // The elements around the current node, and whether each of them is red.
    let mut parents = Vec::new();
    for node in cell.descendants() {
        while parents
            .last()
            .is_some_and(|(id, _)| node.parent().is_none_or(|parent| parent.id() != *id))
        {
            parents.pop();
        }
        let inherited = parents.last().is_some_and(|(_, is_red)| *is_red);
        match node.value() {
            Node::Text(text) => {
                let line = lines.last_mut().expect("there is always a line");
                line.push(Run { text, is_red: inherited });
            }
            Node::Element(element) => {
                if element.name() == "br" {
                    lines.push(Vec::new());
                }
                let classes = element.attr("class").unwrap_or_default().split(is_whitespace);
                let class_color = classes.filter_map(|class| class_colors.get(class).copied()).next_back();
                let own_color = element.attr("style").and_then(is_red);
                parents.push((node.id(), own_color.or(class_color).unwrap_or(inherited)));
            }
            _ => {}
        }
    }
    lines
}

/// Reads a title with the difficulty behind it. Opinions differ about a chart whose title is red, whatever color the difficulty has.
fn read_line<'a>(text: &'a str, runs: &[Run<'_>]) -> Option<Line<'a>> {
    let start = text.len() - text.trim_start_matches(is_whitespace).len();
    let trimmed = trim(text);
    let with_difficulty = |(suffix, difficulty)| Some((trimmed.strip_suffix(suffix)?, difficulty));
    let (name, difficulty) = DIFFICULTY_SUFFIXES
        .into_iter()
        .find_map(with_difficulty)
        .unwrap_or((trimmed, DEFAULT_DIFFICULTY));
    let title = trim(name);
    if title.is_empty() {
        return None;
    }

    let end = start + name.len();
    let mut offset = 0;
    let is_personal = runs.iter().any(|run| {
        let run_start = offset;
        offset += run.text.len();
        run.is_red && run_start < end && offset > start && !trim(run.text).is_empty()
    });
    Some(Line {
        title,
        difficulty,
        is_personal,
    })
}

fn selector(text: &str) -> Selector {
    Selector::parse(text).expect("the selector is valid")
}

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("the pattern is valid")
}
