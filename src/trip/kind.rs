use std::collections::{HashMap, HashSet};

use sqlx::{MySqlConnection, query};

use super::{
    Result, TripError,
    content::ScheduleKind,
    record::{Edited, insert, left_out, remove, store, stored_ids},
};

/// Which kind takes over the entries of one that is removed.
pub type Replacements = HashMap<String, String>;

/// Adds the kinds of a new trip. Returns their identifiers by key.
pub async fn insert_kinds(
    connection: &mut MySqlConnection,
    trip_id: &str,
    kinds: &[ScheduleKind],
) -> sqlx::Result<HashMap<String, String>> {
    let mut ids = HashMap::new();
    for (position, kind) in (0..).zip(kinds) {
        ids.insert(kind.key.clone(), insert(connection, trip_id, kind, position).await?);
    }
    Ok(ids)
}

pub async fn save_kinds(
    connection: &mut MySqlConnection,
    trip_id: &str,
    kinds: &[Edited<ScheduleKind>],
    replacements: &Replacements,
) -> Result<Vec<String>> {
    let stored = stored_ids::<ScheduleKind>(connection, trip_id).await?;
    let ids = store(connection, trip_id, &stored, kinds).await?;
    let removed = left_out(&stored, kinds);
    let kept = ids.iter().map(String::as_str).collect();
    for id in &removed {
        replace(connection, id, find_kept(id, replacements, &kept)).await?;
    }
    remove::<ScheduleKind>(connection, &removed).await?;
    Ok(ids)
}

/// Follows the replacements to a kind that stays. A replacement may be removed too, then its own replacement counts.
fn find_kept<'a>(removed: &str, replacements: &'a Replacements, kept: &HashSet<&str>) -> Option<&'a str> {
    let mut visited = HashSet::from([removed]);
    let mut next = replacements.get(removed)?.as_str();
    while !kept.contains(next) {
        if !visited.insert(next) {
            return None;
        }
        next = replacements.get(next)?;
    }
    Some(next)
}

async fn replace(connection: &mut MySqlConnection, removed: &str, kept: Option<&str>) -> Result<()> {
    let used = query!("SELECT id FROM trip_schedule_item WHERE kind_id = ? LIMIT 1", removed)
        .fetch_optional(&mut *connection)
        .await?;
    if used.is_none() {
        return Ok(());
    }
    let kept = kept.ok_or_else(|| TripError::invalid("error.replacementKindRequired"))?;
    query!("UPDATE trip_schedule_item SET kind_id = ? WHERE kind_id = ?", kept, removed)
        .execute(connection)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_replacements_to_a_kind_that_stays() {
        let find = |pairs: &[(&str, &str)]| {
            let replacements = pairs.iter().map(|(from, to)| ((*from).to_owned(), (*to).to_owned())).collect();
            find_kept("a", &replacements, &HashSet::from(["c"])).map(str::to_owned)
        };
        assert_eq!(find(&[("a", "c")]).as_deref(), Some("c"));
        assert_eq!(find(&[("a", "b"), ("b", "c")]).as_deref(), Some("c"));
        for pairs in [&[][..], &[("b", "c")], &[("a", "b")], &[("a", "b"), ("b", "a")], &[("a", "a")]] {
            assert_eq!(find(pairs), None, "{pairs:?}");
        }
    }
}
