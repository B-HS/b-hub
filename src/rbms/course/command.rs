//! What an administrator does on the server with courses and dans. The log of a deployment can be public, so only numbers are shown.

use std::{error::Error, io::Write};

use sqlx::MySqlPool;

use super::{
    catalog::{self, GroupPlan},
    definition,
};
use crate::rbms::{dan, error::RbmsError};

/// Errors of the application are made for answers, so what the log would be told is said here.
pub fn describe(error: &RbmsError) -> Box<dyn Error> {
    format!("{error:?}").into()
}

/// Connects without showing where to or as whom if that fails.
pub async fn connect(database_url: &str) -> Result<MySqlPool, Box<dyn Error>> {
    MySqlPool::connect(database_url).await.map_err(|error| describe(&error.into()))
}

fn show(output: &mut impl Write, title: &str, plans: &[GroupPlan]) -> Result<(), Box<dyn Error>> {
    for plan in plans {
        writeln!(
            output,
            "{title} {}: 추가 {}, 변경 {}, 그대로 {}, 내림 {}, 단위 코스 {}, 새 단위 코스 {}",
            plan.id,
            plan.inserted,
            plan.changed,
            plan.unchanged,
            plan.deactivated,
            plan.dan_courses,
            plan.new_dan_hashes.len()
        )?;
    }
    Ok(())
}

/// Stores the courses that come with the server, or tells what that would change.
pub async fn store_bundled_courses(database_url: &str, is_check: bool, mut output: impl Write) -> Result<(), Box<dyn Error>> {
    let database = connect(database_url).await?;
    let courses = definition::bundled().map_err(|error| describe(&error))?;
    if is_check {
        show(
            &mut output,
            "예정",
            &catalog::plan(&database, &courses).await.map_err(|error| describe(&error))?,
        )?;
        writeln!(output, "확인만 했습니다. 아무것도 바꾸지 않았습니다.")?;
        return Ok(());
    }
    show(
        &mut output,
        "저장",
        &catalog::store(&database, &courses).await.map_err(|error| describe(&error))?,
    )?;
    let left = catalog::plan(&database, &courses).await.map_err(|error| describe(&error))?;
    if left.iter().any(GroupPlan::has_changes) {
        show(&mut output, "남음", &left)?;
        return Err("저장한 뒤에도 바뀔 것이 남았습니다.".into());
    }
    Ok(())
}

/// Judges every stored run on every course that earns a dan again, or tells how many dans that would lead to. Somebody who has a dan
/// keeps the one of the first run.
pub async fn award_dans_again(database_url: &str, is_check: bool, mut output: impl Write) -> Result<(), Box<dyn Error>> {
    let database = connect(database_url).await?;
    let courses = dan::all_dan_courses(&database).await.map_err(|error| describe(&error))?;
    let totals = dan::award_for_courses(&database, &courses, is_check)
        .await
        .map_err(|error| describe(&error))?;
    writeln!(
        output,
        "단위 코스 {}, 읽은 판 {}, 정식 자격 {}, 새 정식 {}, A 자격 {}, 새 A {}, 사실 없이 추정한 A {}",
        courses.len(),
        totals.scanned,
        totals.eligible,
        totals.awarded,
        totals.eligible_assisted,
        totals.awarded_assisted,
        totals.assisted_legacy
    )?;
    if is_check {
        writeln!(output, "확인만 했습니다. 아무것도 바꾸지 않았습니다.")?;
    }
    Ok(())
}
