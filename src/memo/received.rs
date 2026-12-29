//! What has changed in the spaces of others, as far as they have let the user in.

use std::collections::HashMap;

use serde::Serialize;
use sqlx::types::Json;

use super::{
    MAX_DEPTH, Memo,
    access::{Person, Role, roles, show_to},
    page::{Page, select_pages},
    source::{Source, Values, View, changed_sources, changed_views, values_of},
    space::Space,
    sync::{Place, SyncCursor},
};
use crate::error::Result;

/// The changes in one space.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Received {
    space_id: String,
    owner: Person,
    /// The client forgets everything that it has of this space before it takes this. The user may see something else now.
    is_reset: bool,
    pages: Vec<Page>,
    /// What the user may do with each of the pages.
    roles: HashMap<String, Role>,
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    values: HashMap<String, Values>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    sources: Vec<Source>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    views: Vec<View>,
    /// Pages that are in the trash of their owner now.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    removed: Vec<String>,
}

/// What there is of all of them, and what the client drops.
#[derive(Debug, Default)]
pub(super) struct AllReceived {
    pub spaces: Vec<Received>,
    /// Spaces where the user may not see anything anymore.
    pub left: Vec<String>,
    pub has_more: bool,
}

struct Host {
    space: Space,
    /// What the user may see there has last changed with this number.
    access: u64,
}

impl Memo {
    /// Reads what has changed since a client last asked, and notes in the cursor how far that goes.
    pub(super) async fn received(&self, user_id: &str, cursor: &mut SyncCursor, limit: u32) -> Result<AllReceived> {
        let hosts = self.hosts(user_id).await?;
        let mut all = AllReceived::default();
        cursor.spaces.retain(|id, _| {
            let is_there = hosts.iter().any(|host| host.space.id == *id);
            if !is_there {
                all.left.push(id.clone());
            }
            is_there
        });
        let mut left = limit;
        for host in hosts {
            let known = cursor.spaces.get(&host.space.id);
            // Numbers from the future come from a database that was put back to an earlier state.
            let known = known.filter(|place| place.access == host.access && place.seq <= host.space.seq);
            if known.is_some_and(|place| place.seq == host.space.seq) {
                continue;
            }
            if left == 0 {
                all.has_more = true;
                break;
            }
            let (received, seq, count) = self.received_from(user_id, &host.space, known.map(|place| place.seq), left).await?;
            all.has_more |= seq < host.space.seq;
            left -= count.min(left);
            cursor.spaces.insert(host.space.id, Place { seq, access: host.access });
            all.spaces.push(received);
        }
        Ok(all)
    }

    async fn hosts(&self, user_id: &str) -> sqlx::Result<Vec<Host>> {
        let hosts = sqlx::query!(
            "SELECT id, user_id, seq, forgotten_seq FROM memo_space WHERE id IN (
                 SELECT page.space_id FROM memo_grant JOIN memo_page AS page ON page.id = memo_grant.page_id
                 WHERE memo_grant.user_id = ? AND memo_grant.role <> 'none'
             ) AND user_id <> ? ORDER BY id",
            user_id,
            user_id
        );
        let hosts = hosts.fetch_all(&self.database).await?.into_iter().map(|host| Host {
            space: Space {
                id: host.id,
                user_id: host.user_id,
                seq: host.seq,
                changes_access: false,
            },
            access: host.forgotten_seq,
        });
        Ok(hosts.collect())
    }

    /// Returns the changes, how far they go, and how many there were.
    async fn received_from(&self, user_id: &str, space: &Space, after: Option<u64>, limit: u32) -> Result<(Received, u64, u32)> {
        let first = after.unwrap_or(0);
        let mut connection = self.database.acquire().await?;
        // Nobody hears of anything else, not even that it is there.
        let changes = sqlx::query!(
            r#"
            WITH RECURSIVE below (id, depth) AS (
                SELECT page.id, 1 FROM memo_grant JOIN memo_page AS page ON page.id = memo_grant.page_id
                WHERE memo_grant.user_id = ? AND memo_grant.role <> 'none' AND page.space_id = ?
                UNION DISTINCT
                SELECT child.id, below.depth + 1 FROM below JOIN memo_page AS child ON child.parent_id = below.id WHERE below.depth <= ?
            )
            SELECT memo_change.page_id AS "page_id!", memo_change.seq FROM memo_change
            WHERE memo_change.space_id = ? AND memo_change.seq > ? AND memo_change.entity IN ('page', 'source', 'view')
              AND memo_change.is_deleted = FALSE AND memo_change.page_id IN (SELECT id FROM below)
            ORDER BY memo_change.seq LIMIT ?
            "#,
            user_id,
            space.id,
            MAX_DEPTH as u64,
            space.id,
            first,
            limit + 1
        );
        let mut changes = changes.fetch_all(&mut *connection).await?;
        let has_more = changes.len() > limit as usize;
        changes.truncate(limit as usize);
        let last = changes.last().map_or(first, |change| change.seq);
        let last = if has_more { last } else { last.max(space.seq) };
        let ids: Vec<_> = changes.iter().map(|change| &*change.page_id).collect();
        let roles = roles(&mut connection, user_id, &ids).await?;
        let pages = select_pages!(
            "memo_change.seq > ? AND memo_change.seq <= ?
             AND page.id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted) ORDER BY memo_change.seq",
            space.id,
            first,
            last,
            Json(roles.keys().collect::<Vec<_>>())
        );
        let pages = pages.fetch_all(&mut *connection).await?;
        let (removed, mut pages): (Vec<_>, Vec<_>) = pages.into_iter().partition(Page::is_in_trash);
        show_to(&mut connection, user_id, &mut pages).await?;
        let rows: Vec<_> = pages.iter().filter(|page| page.source_id.is_some()).map(|page| &*page.id).collect();
        let values = values_of(&mut connection, &rows).await?;
        let mut sources = changed_sources(&mut connection, &space.id, first, last).await?;
        sources.retain(|source| roles.contains_key(&source.database_id));
        let mut views = changed_views(&mut connection, user_id, &space.id, first, last).await?;
        views.retain(|view| roles.contains_key(&view.page_id));
        drop(connection);
        let received = Received {
            space_id: space.id.clone(),
            owner: self.owner_of(space).await?,
            is_reset: after.is_none(),
            roles,
            pages,
            values,
            sources,
            views,
            removed: removed.into_iter().map(|page| page.id).collect(),
        };
        Ok((received, last, u32::try_from(changes.len()).unwrap_or(limit)))
    }
}
