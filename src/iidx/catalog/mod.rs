//! The charts of the difficulty table that everybody's records refer to.

mod sheet;
mod sync;

use std::collections::HashMap;

use chrono::NaiveDate;
use serde::Serialize;
use sqlx::MySqlExecutor;

use self::sheet::{ParseError, read_charts, read_updated_on};
use super::Iidx;
use crate::time::Timestamp;

pub use sync::{SyncError, Syncing};

/// The only row that says where the charts are from.
const SOURCE_ID: &str = "primary";
const SHEETS_URL: &str = "https://docs.google.com/spreadsheets/d/e/2PACX-1vSUdp6iuEzE8Z5AL1hkoxzLexp89nJnLQMmICm6_MC0_UjCp1ImZFzabcZkvCpK7mcWvm_2t6iYoJRg/pubhtml/sheet?headers=false&gid=";
const NORMAL_SHEET: &str = "1873149697";
const HARD_SHEET: &str = "0";
const INTRO_SHEET: &str = "1525735813";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Chart {
    pub id: String,
    pub title: String,
    pub difficulty: String,
    pub version: String,
    pub normal_rank: Option<String>,
    pub hard_rank: Option<String>,
    pub normal_personal: bool,
    pub hard_personal: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogSource {
    /// When the authors last changed the tables, as far as they say.
    pub updated_at: Option<NaiveDate>,
    pub fetched_at: Option<Timestamp>,
    pub chart_count: usize,
    pub status: Status,
    pub url: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ready,
    Empty,
}

#[derive(Debug, Serialize)]
pub struct Catalog {
    pub charts: Vec<Chart>,
    pub source: CatalogSource,
}

impl CatalogSource {
    fn new(updated_at: Option<NaiveDate>, fetched_at: Option<Timestamp>, chart_count: usize, url: String) -> Self {
        let status = if chart_count > 0 { Status::Ready } else { Status::Empty };
        Self {
            updated_at,
            fetched_at,
            chart_count,
            status,
            url,
        }
    }
}

impl Iidx {
    /// The charts that the table has now, and where they are from.
    pub async fn catalog(&self) -> sqlx::Result<Catalog> {
        // Both have to be from the same moment, which they are in one transaction.
        let mut transaction = self.services.database.begin().await?;
        let source = read_source(&mut *transaction).await?;
        let charts = sqlx::query_as!(
            Chart,
            r#"
            SELECT id, title, difficulty, version, normal_rank, hard_rank,
                normal_personal AS "normal_personal: bool", hard_personal AS "hard_personal: bool"
            FROM iidx_chart
            WHERE is_active
            ORDER BY FIELD(difficulty, 'H', 'A', 'L'), id
            "#
        )
        .fetch_all(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(Catalog { charts, source })
    }

    /// A text that changes with the catalog, under which the site keeps its copy.
    pub async fn catalog_generation(&self) -> sqlx::Result<String> {
        let state = sqlx::query!("SELECT revision, fetched_at FROM iidx_catalog_source WHERE id = ?", SOURCE_ID)
            .fetch_optional(&self.services.database)
            .await?;
        let (revision, fetched_at) = state.map_or((0, None), |state| (state.revision, state.fetched_at));
        let fetched_at = fetched_at.map_or_else(|| "empty".to_owned(), |instant| instant.to_string());
        Ok(format!("{revision}:{fetched_at}"))
    }
}

async fn read_source(database: impl MySqlExecutor<'_>) -> sqlx::Result<CatalogSource> {
    let row = sqlx::query!(
        "SELECT updated_on, fetched_at, chart_count, url FROM iidx_catalog_source WHERE id = ?",
        SOURCE_ID
    )
    .fetch_optional(database)
    .await?;
    Ok(row.map_or_else(
        || CatalogSource::new(None, None, 0, sheet_url(NORMAL_SHEET)),
        |row| {
            let chart_count = usize::try_from(row.chart_count).unwrap_or_default();
            CatalogSource::new(row.updated_on, row.fetched_at, chart_count, row.url)
        },
    ))
}

fn sheet_url(sheet: &str) -> String {
    format!("{SHEETS_URL}{sheet}")
}

/// Puts the ranks of both tables together. They have to be about the same charts.
fn parse(normal: &str, hard: &str, intro: &str, fetched_at: Timestamp) -> Result<Catalog, ParseError> {
    let normal = read_charts(normal)?;
    let hard = read_charts(hard)?;
    if normal.len() != hard.len() {
        return Err(ParseError::CountsDiffer);
    }

    let mut charts: Vec<_> = normal
        .into_iter()
        .map(|chart| Chart {
            id: chart.id,
            title: chart.title,
            difficulty: chart.difficulty.to_owned(),
            version: chart.version,
            normal_rank: Some(chart.rank.to_owned()),
            hard_rank: None,
            normal_personal: chart.is_personal,
            hard_personal: false,
        })
        .collect();
    let places: HashMap<_, _> = charts.iter().enumerate().map(|(place, chart)| (chart.id.clone(), place)).collect();
    let mut is_missing = false;
    for hard_chart in hard {
        let Some(chart) = places.get(&hard_chart.id).map(|place| &mut charts[*place]) else {
            is_missing = true;
            continue;
        };
        if chart.version != hard_chart.version {
            return Err(ParseError::VersionsDiffer);
        }
        chart.hard_rank = Some(hard_chart.rank.to_owned());
        chart.hard_personal = hard_chart.is_personal;
    }
    if is_missing {
        return Err(ParseError::ChartsDiffer);
    }

    let source = CatalogSource::new(read_updated_on(intro)?, Some(fetched_at), charts.len(), sheet_url(NORMAL_SHEET));
    Ok(Catalog { charts, source })
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::{golden, iidx::testing::IidxServer};

    const SHEETS: [(&str, &str); 3] = [
        ("normal", include_str!("../../../tools/compare/golden/iidx/catalog-normal.html")),
        ("hard", include_str!("../../../tools/compare/golden/iidx/catalog-hard.html")),
        ("intro", include_str!("../../../tools/compare/golden/iidx/catalog-intro.html")),
    ];

    /// A case has its own sheets, or changes those that Google returned.
    fn read_sheets(input: &Value) -> [String; 3] {
        SHEETS.map(|(name, original)| {
            if let Some(sheets) = input.get("sheets") {
                return sheets[name].as_str().unwrap().to_owned();
            }
            let edits = input["edits"].get(name).and_then(Value::as_array).cloned().unwrap_or_default();
            edits.iter().fold(original.to_owned(), |html, edit| {
                html.replace(edit[0].as_str().unwrap(), edit[1].as_str().unwrap())
            })
        })
    }

    #[test]
    fn reads_the_tables_like_the_original() {
        let fetched_at: Timestamp = "2026-10-05T00:00:00.000Z".parse().unwrap();
        for (input, output) in golden::cases(include_str!("../../../tools/compare/golden/iidx/catalog.json")) {
            let [normal, hard, intro] = read_sheets(&input);
            let name = &input["name"];
            match parse(&normal, &hard, &intro, fetched_at) {
                // Texts are compared, so that the order of the names in objects counts too.
                Ok(catalog) => assert_eq!(output["catalog"].to_string(), serde_json::to_string(&catalog).unwrap(), "{name}"),
                Err(error) => assert_eq!(output["error"], error.to_string(), "{name}"),
            }
        }
    }

    #[tokio::test]
    async fn lists_the_charts_of_a_song_from_the_easiest() {
        let server = IidxServer::start("iidx_catalog_order").await;
        let catalog = server.iidx().catalog().await.unwrap();
        let ids: Vec<_> = catalog
            .charts
            .iter()
            .map(|chart| (chart.difficulty.as_str(), &chart.id[6..7]))
            .collect();
        assert_eq!(ids, [("H", "3"), ("A", "0"), ("A", "2"), ("L", "1")]);
        server.stop().await;
    }

    #[test]
    fn refuses_markup_that_parsers_read_differently() {
        let [normal, hard, intro] = SHEETS.map(|(_, html)| html);
        for markup in ["<template>x</template>", "<select><b>x</b></select>"] {
            let title = "Ancient Scapes";
            let edited = [normal, hard].map(|html| html.replace(title, &format!("{markup}{title}")));
            assert!(edited.iter().all(|html| html.contains(markup)));
            let error = parse(&edited[0], &edited[1], intro, Timestamp::now()).unwrap_err();
            assert_eq!(error, ParseError::UnreadableMarkup, "{markup}");
        }
    }

    #[test]
    fn survives_markup_that_is_nested_deeply() {
        let nested = format!("<table class='waffle'><tr><td>1譜面{}", "<i>".repeat(50_000));
        assert_eq!(parse(&nested, "", "", Timestamp::now()).unwrap_err(), ParseError::NoVersions);
    }
}
