use percent_encoding::utf8_percent_encode;
use serde::Serialize;
use serde_json::Value;
use sqlx::{AssertSqlSafe, FromRow, MySqlConnection, query, query_as, query_scalar};
use uuid::Uuid;

use super::{
    Result, Trip, TripError,
    board::enum_column,
    comment::{remove_comment, restore_comment},
    error::retry,
    input::{Checked, Fields, INVALID, Input, Issue},
    page::{PAGE_SIZE, Paged, Place},
    profile::Author,
};
use crate::{error::is_duplicate, time::Timestamp, uri::COMPONENT};

const REASONS: [&str; 7] = ["spam", "harassment", "obscenity", "defamation", "illegal", "privacy", "other"];
/// Users have identifiers of another form than everything else.
const MAX_TARGET_ID_LENGTH: usize = 36;
const MAX_MEMO_LENGTH: usize = 500;
/// What better-auth writes when nobody says why.
const UNKNOWN_REASON: &str = "No reason";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Encode, sqlx::Decode)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum ReportKind {
    Post,
    Comment,
    User,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Encode, sqlx::Decode)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum ReportStatus {
    Open,
    Hidden,
    Dismissed,
    Banned,
}

enum_column!(ReportKind, ReportStatus);

/// Which reports a list shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportState {
    Open,
    /// Somebody has decided about them already.
    Handled,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewReport {
    kind: ReportKind,
    target_id: String,
    reason: String,
    memo: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ReportId {
    id: String,
}

#[derive(Debug, Serialize)]
pub struct HandledReport {
    id: String,
    status: ReportStatus,
}

/// A report that may have changed whether a post or a comment is shown.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedReport {
    #[serde(flatten)]
    report: HandledReport,
    /// The post whose pages the site has to make again.
    post_id: Option<String>,
}

/// A report as administrators see it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    id: String,
    kind: ReportKind,
    target_id: String,
    reason: String,
    memo: Option<String>,
    status: ReportStatus,
    reporter: Author,
    #[serde(flatten)]
    target: Target,
    created_at: Timestamp,
    /// Missing while it is open.
    #[serde(skip_serializing_if = "Option::is_none")]
    handled_at: Option<Timestamp>,
}

/// What a report is about.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Target {
    target_state: TargetState,
    target_label: Option<String>,
    /// The page of the site that shows it.
    target_href: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
enum TargetState {
    Visible,
    Deleted,
    /// The user does not have a profile anymore.
    Withdrawn,
    Missing,
}

#[derive(FromRow)]
struct ReportRow {
    id: String,
    kind: ReportKind,
    target_id: String,
    reason: String,
    memo: Option<String>,
    status: ReportStatus,
    created_at: Timestamp,
    handled_at: Option<Timestamp>,
    #[sqlx(flatten)]
    reporter: Author,
    comment_body: Option<String>,
    comment_deleted_at: Option<Timestamp>,
    post_id: Option<String>,
    post_title: Option<String>,
    post_deleted_at: Option<Timestamp>,
    board_key: Option<String>,
    target_name: Option<String>,
    target_username: Option<String>,
}

struct StoredReport {
    kind: ReportKind,
    target_id: String,
    reason: String,
    status: ReportStatus,
    handled_at: Option<Timestamp>,
}

fn report_not_found() -> TripError {
    TripError::not_found("error.reportNotFound")
}

impl Input for NewReport {
    fn read(value: &Value) -> Checked<Self> {
        let fields = Fields::of(value)?;
        let kind = match fields.get("kind").and_then(Value::as_str) {
            Some("post") => ReportKind::Post,
            Some("comment") => ReportKind::Comment,
            Some("user") => ReportKind::User,
            _ => return Err(Issue("validation.reportKindRequired")),
        };
        let target_id = fields.get("targetId").and_then(Value::as_str).ok_or(INVALID)?;
        if !(1..=MAX_TARGET_ID_LENGTH).contains(&target_id.chars().count()) {
            return Err(Issue("validation.reportTargetNotFound"));
        }
        let too_long = Issue("validation.memoTooLong");
        Ok(Self {
            kind,
            target_id: target_id.to_owned(),
            reason: fields
                .choice("reason", &REASONS)
                .map_err(|_| Issue("validation.reportReasonRequired"))?,
            memo: fields.optional_text_or("memo", MAX_MEMO_LENGTH, too_long)?,
        })
    }
}

impl Target {
    fn hidden(target_state: TargetState) -> Self {
        Self {
            target_state,
            target_label: None,
            target_href: None,
        }
    }

    fn visible(label: String, href: Option<String>) -> Self {
        Self {
            target_state: TargetState::Visible,
            target_label: Some(label),
            target_href: href,
        }
    }
}

impl ReportRow {
    fn target(&mut self) -> Target {
        if self.kind == ReportKind::User {
            let Some(name) = self.target_name.take() else {
                return Target::hidden(TargetState::Withdrawn);
            };
            let href = self.target_username.as_ref();
            let href = href.map(|username| format!("/u/{}", utf8_percent_encode(username, COMPONENT)));
            return Target::visible(self.target_username.take().unwrap_or(name), href);
        }
        let (label, deleted_at) = match self.kind {
            ReportKind::Post => (self.post_title.take(), self.post_deleted_at),
            _ => (self.comment_body.take(), self.comment_deleted_at),
        };
        let Some(label) = label else {
            return Target::hidden(TargetState::Missing);
        };
        if deleted_at.is_some() {
            // Whoever may undo a report has to know what comes back. What somebody else has deleted stays out of sight.
            let is_hidden_by_this = self.status == ReportStatus::Hidden && deleted_at == self.handled_at;
            return Target {
                target_label: is_hidden_by_this.then_some(label),
                ..Target::hidden(TargetState::Deleted)
            };
        }
        let place = self.board_key.as_ref().zip(self.post_id.as_ref());
        let place = place.filter(|_| self.post_deleted_at.is_none());
        Target::visible(label, place.map(|(board, post)| format!("/boards/{board}/{post}")))
    }
}

impl From<ReportRow> for Report {
    fn from(mut row: ReportRow) -> Self {
        Self {
            target: row.target(),
            id: row.id,
            kind: row.kind,
            target_id: row.target_id,
            reason: row.reason,
            memo: row.memo,
            status: row.status,
            reporter: row.reporter,
            created_at: row.created_at,
            handled_at: row.handled_at,
        }
    }
}

impl ReportState {
    fn condition(self) -> &'static str {
        match self {
            Self::Open => "report.status = 'open' ORDER BY report.created_at DESC, report.id",
            Self::Handled => "report.status <> 'open' ORDER BY report.handled_at DESC, report.id",
        }
    }
}

impl Trip {
    /// Saves a report. Nobody can report the same thing twice. Whether it exists only matters to whoever handles the report.
    pub async fn submit_report(&self, reporter_id: &str, new: &NewReport) -> Result<ReportId> {
        let id = Uuid::new_v4().to_string();
        let added = query!(
            "INSERT INTO trip_report (id, reporter_id, kind, target_id, reason, memo, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
            id,
            reporter_id,
            new.kind,
            new.target_id,
            new.reason,
            new.memo,
            Timestamp::now()
        );
        match added.execute(self.database()).await {
            Err(error) if is_duplicate(&error) => Err(TripError::invalid("error.reportDuplicate")),
            added => Ok(added.map(|_| ReportId { id })?),
        }
    }

    /// Lists reports from the latest, or those that were handled from the one that was handled last.
    pub async fn reports(&self, state: ReportState, page: u32) -> Result<Paged<Report>> {
        let total = query_scalar!(
            "SELECT COUNT(*) FROM trip_report WHERE (status = 'open') = ?",
            state == ReportState::Open
        );
        let place = Place::new(page, total.fetch_one(self.database()).await?);
        let sql = format!(
            "SELECT report.id, report.kind, report.target_id, report.reason, report.memo, report.status, report.created_at, report.handled_at,
                    reporter.user_id AS author_id, reporter.name AS author_name, reporter.username AS author_username,
                    reporter.image AS author_image, comment.body AS comment_body, comment.deleted_at AS comment_deleted_at,
                    post.id AS post_id, post.title AS post_title, post.deleted_at AS post_deleted_at, board.`key` AS board_key,
                    target.name AS target_name, target.username AS target_username
             FROM trip_report AS report JOIN trip_profile AS reporter ON reporter.user_id = report.reporter_id
             LEFT JOIN trip_comment AS comment ON report.kind = 'comment' AND comment.id = report.target_id
             LEFT JOIN trip_post AS post ON post.id = COALESCE(comment.post_id, report.target_id)
             LEFT JOIN trip_board AS board ON board.id = post.board_id
             LEFT JOIN trip_profile AS target ON report.kind = 'user' AND target.user_id = report.target_id
             WHERE {} LIMIT ? OFFSET ?",
            state.condition()
        );
        let rows = query_as(AssertSqlSafe(sql)).bind(PAGE_SIZE).bind(place.offset());
        let rows: Vec<ReportRow> = rows.fetch_all(self.database()).await?;
        Ok(place.show(rows.into_iter().map(Report::from).collect()))
    }

    /// Hides what a report is about and closes the report. Both get the same time, by which [`Self::reopen_report`] knows that this report
    /// has hidden it. If it is gone already, only the report changes.
    pub async fn hide_target(&self, report_id: &str, admin_id: &str) -> Result<AppliedReport> {
        let post_id = retry(async || {
            let mut transaction = self.database().begin().await?;
            let report = lock_report(&mut transaction, report_id).await?;
            let hidden_at = report.handled_at.filter(|_| report.status == ReportStatus::Hidden);
            let hidden_at = hidden_at.unwrap_or_else(Timestamp::now);
            let post_id = match report.kind {
                ReportKind::User => return Err(TripError::invalid("error.cannotHideUserReport")),
                ReportKind::Post => {
                    query!(
                        "UPDATE trip_post SET deleted_at = ? WHERE id = ? AND deleted_at IS NULL",
                        hidden_at,
                        report.target_id
                    )
                    .execute(&mut *transaction)
                    .await?;
                    Some(report.target_id)
                }
                ReportKind::Comment => {
                    let removal = remove_comment(&mut transaction, &report.target_id, hidden_at).await?;
                    removal.map(|removal| removal.post_id)
                }
            };
            handle(&mut transaction, report_id, ReportStatus::Hidden, admin_id, hidden_at).await?;
            transaction.commit().await?;
            Ok(post_id)
        })
        .await?;
        Ok(applied(report_id, ReportStatus::Hidden, post_id))
    }

    /// Closes a report without doing anything about it.
    pub async fn dismiss_report(&self, report_id: &str, admin_id: &str) -> Result<HandledReport> {
        retry(async || {
            let mut transaction = self.database().begin().await?;
            lock_report(&mut transaction, report_id).await?;
            handle(&mut transaction, report_id, ReportStatus::Dismissed, admin_id, Timestamp::now()).await?;
            Ok(transaction.commit().await?)
        })
        .await?;
        Ok(handled(report_id, ReportStatus::Dismissed))
    }

    /// Bans whoever a report is about, or whoever wrote what it is about, and closes the report.
    pub async fn ban_reported(&self, report_id: &str, admin_id: &str) -> Result<HandledReport> {
        retry(async || {
            let mut transaction = self.database().begin().await?;
            let report = lock_report(&mut transaction, report_id).await?;
            let user_id = find_reported(&mut transaction, &report).await?;
            ban(&mut transaction, &user_id, admin_id, &report.reason).await?;
            handle(&mut transaction, report_id, ReportStatus::Banned, admin_id, Timestamp::now()).await?;
            Ok(transaction.commit().await?)
        })
        .await?;
        Ok(handled(report_id, ReportStatus::Banned))
    }

    /// Opens a report again and undoes what it has led to. A target only comes back if this report has hidden it, and not if its author or
    /// another report has deleted it.
    pub async fn reopen_report(&self, report_id: &str) -> Result<AppliedReport> {
        let post_id = retry(async || {
            let mut transaction = self.database().begin().await?;
            let report = lock_report(&mut transaction, report_id).await?;
            if report.status == ReportStatus::Banned {
                let user_id = find_reported(&mut transaction, &report).await?;
                lift_ban(&mut transaction, &user_id).await?;
            }
            let hidden_at = report.handled_at.filter(|_| report.status == ReportStatus::Hidden);
            let post_id = match hidden_at {
                None => None,
                Some(hidden_at) if report.kind == ReportKind::Post => {
                    query!(
                        "UPDATE trip_post SET deleted_at = NULL WHERE id = ? AND deleted_at = ?",
                        report.target_id,
                        hidden_at
                    )
                    .execute(&mut *transaction)
                    .await?;
                    Some(report.target_id)
                }
                Some(hidden_at) => restore_comment(&mut transaction, &report.target_id, hidden_at).await?,
            };
            query!(
                "UPDATE trip_report SET status = 'open', handled_by = NULL, handled_at = NULL WHERE id = ?",
                report_id
            )
            .execute(&mut *transaction)
            .await?;
            transaction.commit().await?;
            Ok(post_id)
        })
        .await?;
        Ok(applied(report_id, ReportStatus::Open, post_id))
    }

    /// Bans somebody from this application. The rest of the hub stays open to them.
    pub async fn ban_user(&self, user_id: &str, admin_id: &str) -> Result<()> {
        let mut connection = self.database().acquire().await?;
        ban(&mut connection, user_id, admin_id, UNKNOWN_REASON).await
    }

    pub async fn unban_user(&self, user_id: &str) -> Result<()> {
        let mut connection = self.database().acquire().await?;
        lift_ban(&mut connection, user_id).await
    }
}

fn handled(report_id: &str, status: ReportStatus) -> HandledReport {
    HandledReport {
        id: report_id.to_owned(),
        status,
    }
}

fn applied(report_id: &str, status: ReportStatus, post_id: Option<String>) -> AppliedReport {
    AppliedReport {
        report: handled(report_id, status),
        post_id,
    }
}

/// Makes others who handle the same report wait. This comes before the lock on a post.
async fn lock_report(connection: &mut MySqlConnection, report_id: &str) -> Result<StoredReport> {
    let report = query_as!(
        StoredReport,
        r#"SELECT kind AS "kind: ReportKind", target_id, reason, status AS "status: ReportStatus", handled_at
           FROM trip_report WHERE id = ? FOR UPDATE"#,
        report_id
    );
    report.fetch_optional(connection).await?.ok_or_else(report_not_found)
}

async fn handle(
    connection: &mut MySqlConnection,
    report_id: &str,
    status: ReportStatus,
    admin_id: &str,
    handled_at: Timestamp,
) -> sqlx::Result<()> {
    query!(
        "UPDATE trip_report SET status = ?, handled_by = ?, handled_at = ? WHERE id = ?",
        status,
        admin_id,
        handled_at,
        report_id
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// Finds the user whom a report is about. Posts and comments stay in the database when they are deleted, so they still say who wrote them.
async fn find_reported(connection: &mut MySqlConnection, report: &StoredReport) -> Result<String> {
    let author_id = match report.kind {
        ReportKind::User => return Ok(report.target_id.clone()),
        ReportKind::Post => {
            let author_id = query_scalar!("SELECT author_id FROM trip_post WHERE id = ?", report.target_id);
            author_id.fetch_optional(connection).await?
        }
        ReportKind::Comment => {
            let author_id = query_scalar!("SELECT author_id FROM trip_comment WHERE id = ?", report.target_id);
            author_id.fetch_optional(connection).await?
        }
    };
    author_id.ok_or_else(report_not_found)
}

async fn ban(connection: &mut MySqlConnection, user_id: &str, admin_id: &str, reason: &str) -> Result<()> {
    if user_id.eq_ignore_ascii_case(admin_id) {
        return Err(INVALID.into());
    }
    let banned = query!(
        "UPDATE trip_profile SET banned = TRUE, ban_reason = ?, ban_expires = NULL, updated_at = ? WHERE user_id = ?",
        reason,
        Timestamp::now(),
        user_id
    );
    expect_profile(banned.execute(connection).await?.rows_affected())
}

async fn lift_ban(connection: &mut MySqlConnection, user_id: &str) -> Result<()> {
    let lifted = query!(
        "UPDATE trip_profile SET banned = FALSE, ban_reason = NULL, ban_expires = NULL, updated_at = ? WHERE user_id = ?",
        Timestamp::now(),
        user_id
    );
    expect_profile(lifted.execute(connection).await?.rows_affected())
}

fn expect_profile(count: u64) -> Result<()> {
    if count == 0 {
        Err(TripError::not_found("error.profileNotFound"))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::assert_agreed;

    #[test]
    fn keeps_to_the_limits_that_the_sites_know() {
        assert_agreed("trip.reportReasons", REASONS);
        assert_agreed("trip.reportMemoLength", MAX_MEMO_LENGTH);
    }
}
