use chrono::NaiveDate;
use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use super::{Lang, Trender, Vendor};
use crate::{
    error::{AppError, Result},
    extract::optional,
    listing::{DEFAULT_LIMIT, Listing, Paging, first_page},
    response::Page,
};

/// How much time a report covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Encode, sqlx::Decode, strum::EnumString)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum ReportKind {
    Daily,
    Weekly,
}

/// Whether to list the reports on the news or those on companies.
#[derive(Clone, Copy, Debug, Default, strum::EnumString)]
#[strum(serialize_all = "lowercase")]
enum Scope {
    #[default]
    General,
    Vendor,
}

/// Which reports to list, and which page of them.
#[derive(Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct ReportFilter {
    #[serde(default, deserialize_with = "optional")]
    scope: Option<Scope>,
    #[serde(default, deserialize_with = "optional")]
    kind: Option<ReportKind>,
    #[serde(default, deserialize_with = "optional")]
    lang: Option<Lang>,
    #[serde(default, deserialize_with = "optional")]
    #[garde(inner(range(min = 1)))]
    page: Option<u32>,
    #[serde(default, deserialize_with = "optional")]
    #[garde(inner(range(min = 1, max = 100)))]
    limit: Option<u32>,
}

/// A report in a list.
#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ReportItem {
    id: i64,
    kind: ReportKind,
    vendor: Option<Vendor>,
    title: String,
    period_start: NaiveDate,
    period_end: NaiveDate,
}

#[derive(Serialize)]
pub struct ReportDetail {
    #[serde(flatten)]
    item: ReportItem,
    markdown: String,
    citations: Vec<Citation>,
}

/// The article that `[#1]` in the text of a report stands for.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Citation {
    number: i32,
    article_id: i64,
}

impl Trender {
    /// Lists reports, starting with the latest.
    pub async fn reports(&self, filter: &ReportFilter) -> sqlx::Result<Page<ReportItem>> {
        let paging = Paging::new(filter.page.unwrap_or(first_page()), filter.limit.unwrap_or(DEFAULT_LIMIT));
        let list = Listing {
            columns: "id, kind, vendor, title, period_start, period_end",
            from: "trender_reports",
            order: "created_at DESC, id DESC",
        };
        let page = list.page(&self.database, paging, |rows| {
            let scope = match filter.scope.unwrap_or_default() {
                Scope::General => "vendor IS NULL",
                Scope::Vendor => "vendor IS NOT NULL",
            };
            rows.when(true, scope);
            rows.equals("kind", filter.kind);
            rows.equals("lang", filter.lang);
        });
        page.await
    }

    pub async fn report(&self, id: i64) -> Result<ReportDetail> {
        let report = sqlx::query!(
            r#"SELECT kind AS "kind: ReportKind", vendor AS "vendor: Vendor", title, period_start, period_end, markdown
               FROM trender_reports
               WHERE id = ?"#,
            id
        );
        let citations = sqlx::query_as!(
            Citation,
            "SELECT citation_number AS number, article_id FROM trender_report_items WHERE report_id = ? ORDER BY citation_number",
            id
        );
        let (report, citations) = tokio::try_join!(report.fetch_optional(&self.database), citations.fetch_all(&self.database))?;
        let report = report.ok_or(AppError::TrenderReportNotFound)?;
        Ok(ReportDetail {
            item: ReportItem {
                id,
                kind: report.kind,
                vendor: report.vendor,
                title: report.title,
                period_start: report.period_start,
                period_end: report.period_end,
            },
            markdown: report.markdown,
            citations,
        })
    }
}
