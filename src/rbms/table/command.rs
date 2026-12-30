//! What an administrator does on the server with the tables of other sites. The log of a deployment can be public, so only numbers and
//! fixed words are shown.

use std::{error::Error, io::Write};

use super::{RefreshOptions, TableRefreshReport, refresh::Outcome};
use crate::{
    ai::Keys,
    background::Background,
    logs::Logs,
    outbound::Outbound,
    rbms::{
        Rbms, RbmsConfig,
        course::{connect, describe},
    },
    services::Services,
};

/// Copies the tables although they lost many charts or changed a lot, after somebody has looked at them, or tells what the daily copy
/// would do.
pub async fn copy_large_changes(database_url: &str, is_check: bool, output: impl Write) -> Result<(), Box<dyn Error>> {
    let database = connect(database_url).await?;
    let (background, outbound) = (Background::default(), Outbound::new(None));
    let services = Services {
        logs: Logs::new(database.clone(), background.clone(), outbound.clone(), None),
        ai_keys: Keys::new(database.clone(), None),
        database,
        background,
        outbound,
    };
    refresh(&Rbms::new(services, RbmsConfig::default()), is_check, output).await
}

pub(super) async fn refresh(rbms: &Rbms, is_check: bool, mut output: impl Write) -> Result<(), Box<dyn Error>> {
    let options = RefreshOptions {
        allows_large_changes: !is_check,
        is_preview: is_check,
    };
    let reports = rbms.refresh_tables(options).await.map_err(|error| describe(&error))?;
    for report in &reports {
        writeln!(output, "{}", line(report))?;
    }
    if is_check {
        writeln!(output, "확인만 했습니다. 아무것도 바꾸지 않았습니다.")?;
    }
    // A table that would be refused is what somebody wants to find out with a check.
    let is_failure = |report: &TableRefreshReport| match report.outcome {
        Outcome::Failed => true,
        Outcome::Rejected => !is_check,
        Outcome::Saved | Outcome::Unchanged => false,
    };
    if reports.iter().any(is_failure) {
        return Err("받지 못한 표가 있습니다. 그 표는 전의 사본을 그대로 씁니다.".into());
    }
    Ok(())
}

fn line(report: &TableRefreshReport) -> String {
    let count = |count: Option<usize>| count.map_or_else(|| "-".to_owned(), |count| count.to_string());
    let courses = report.courses.as_ref();
    format!(
        "{} {} {}: 곡 {}, 추가 {}, 빠짐 {}, 레벨 변경 {}, 코스 추가 {}, 변경 {}, 내림 {}",
        report.table_id,
        <&str>::from(report.outcome),
        report.reason.map_or("-", <&str>::from),
        count(report.entries),
        count(report.added),
        count(report.removed),
        count(report.releveled),
        count(courses.map(|plan| plan.inserted)),
        count(courses.map(|plan| plan.changed)),
        count(courses.map(|plan| plan.deactivated))
    )
}
