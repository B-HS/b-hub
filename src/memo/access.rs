//! What somebody may do with the pages of others. The owner of a space may do everything in it, and is never listed as a member.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use super::{
    MAX_DEPTH, Memo,
    notification::Notify,
    page::{Page, PageKind},
    space::Space,
};
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

/// Each of them may do what those before it may.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Role {
    /// Keeps somebody from a page who may see what is above it.
    None,
    Viewer,
    Commenter,
    /// Changes the rows of databases and what is in them, but nothing else.
    ContentEditor,
    Editor,
    /// Also decides who else may see it.
    Manager,
    Owner,
}

/// A page that somebody may see, and the space that it is in.
pub(super) struct Opened {
    pub space: Space,
    pub role: Role,
    pub kind: PageKind,
    pub parent_id: Option<String>,
    pub is_in_trash: bool,
}

/// How a page of somebody else can be used.
#[derive(Clone, Debug, Serialize)]
pub struct Share {
    pub role: Role,
    pub owner: Person,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub image: Option<String>,
}

impl Opened {
    pub fn is_own(&self) -> bool {
        self.role == Role::Owner
    }

    /// Refuses unless the user may put pages below this one and take them away from it.
    pub fn refuse_to_take_pages(&self) -> Result<()> {
        if self.is_own() {
            return Ok(());
        }
        let is_editor = self.role >= Role::Editor || (self.role == Role::ContentEditor && self.kind == PageKind::Database);
        if !is_editor {
            Err(AppError::MemoNotAllowed)
        } else if self.is_in_trash {
            // The owner would find it in their default folder, where nobody else sees it.
            Err(AppError::MemoPageInTrash)
        } else {
            Ok(())
        }
    }
}

/// What was granted on the way from a page to the top. The widest counts, until something ends the way.
fn widest(granted: impl IntoIterator<Item = Role>) -> Option<Role> {
    granted.into_iter().take_while(|role| *role != Role::None).max()
}

/// What a user may do with some pages of others. Those that the user may not see are missing.
///
/// Locked pages can only be read by the devices of their owner, and smart folders would show what else is in the space.
pub(super) async fn roles(connection: &mut MySqlConnection, user_id: &str, page_ids: &[&str]) -> sqlx::Result<HashMap<String, Role>> {
    if page_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let granted = sqlx::query!(
        r#"
        WITH RECURSIVE way (page_id, id, parent_id, goes_on, depth) AS (
            SELECT page.id, page.id, page.parent_id, page.inherits_access, 1
            FROM memo_page AS page JOIN JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS named ON named.id = page.id
            WHERE page.encryption IS NULL AND page.kind <> 'smart_folder'
            UNION ALL
            SELECT way.page_id, above.id, above.parent_id, above.inherits_access, way.depth + 1
            FROM way JOIN memo_page AS above ON above.id = way.parent_id WHERE way.goes_on AND way.depth <= ?
        )
        SELECT way.page_id AS "page_id!", memo_grant.role AS "role: Role"
        FROM way JOIN memo_grant ON memo_grant.page_id = way.id AND memo_grant.user_id = ? ORDER BY way.page_id, way.depth
        "#,
        Json(page_ids),
        MAX_DEPTH as u64,
        user_id
    )
    .fetch_all(connection)
    .await?;
    let by_page = granted.chunk_by(|one, next| one.page_id == next.page_id);
    let roles = by_page.filter_map(|granted| Some((granted[0].page_id.clone(), widest(granted.iter().map(|grant| grant.role))?)));
    Ok(roles.collect())
}

/// The pages above a page whose grants count for it, beginning with itself. Moving a page changes who may see it when these change.
pub(super) async fn sources(connection: &mut MySqlConnection, page_id: &str) -> sqlx::Result<Vec<String>> {
    let ids = sqlx::query_scalar!(
        r#"
        WITH RECURSIVE way (id, parent_id, goes_on, depth) AS (
            SELECT id, parent_id, inherits_access, 1 FROM memo_page WHERE id = ?
            UNION ALL
            SELECT above.id, above.parent_id, above.inherits_access, way.depth + 1
            FROM way JOIN memo_page AS above ON above.id = way.parent_id WHERE way.goes_on AND way.depth <= ?
        )
        SELECT id AS "id!" FROM way WHERE EXISTS (SELECT 1 FROM memo_grant WHERE memo_grant.page_id = way.id) ORDER BY depth
        "#,
        page_id,
        MAX_DEPTH as u64
    );
    ids.fetch_all(connection).await
}

/// Finds the rows of a source that a user may not see who may see the others.
pub(super) async fn hidden_rows(connection: &mut MySqlConnection, user_id: &str, source_id: &str) -> sqlx::Result<HashSet<String>> {
    let suspects = sqlx::query_scalar!(
        "SELECT page.id FROM memo_page AS page LEFT JOIN memo_grant ON memo_grant.page_id = page.id AND memo_grant.user_id = ?
         WHERE page.source_id = ? AND (page.encryption IS NOT NULL OR page.inherits_access = FALSE OR memo_grant.role = 'none')",
        user_id,
        source_id
    );
    let suspects = suspects.fetch_all(&mut *connection).await?;
    let ids: Vec<_> = suspects.iter().map(|id| &**id).collect();
    let visible = roles(connection, user_id, &ids).await?;
    Ok(suspects.into_iter().filter(|id| !visible.contains_key(id)).collect())
}

/// Lets a page look as it does to somebody else: with what they have chosen for themselves, and without the place that they cannot see.
pub(super) async fn show_to(
    connection: &mut MySqlConnection,
    user_id: &str,
    pages: impl IntoIterator<Item = &mut Page>,
) -> sqlx::Result<()> {
    let mut pages: Vec<_> = pages.into_iter().collect();
    let ids: Vec<_> = pages.iter().map(|page| &*page.id).collect();
    let states = sqlx::query!(
        r#"SELECT page_id, favorite_position, visited_at AS "visited_at: Timestamp", notify AS "notify: Notify" FROM memo_page_state
           WHERE user_id = ? AND page_id IN (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS wanted)"#,
        user_id,
        Json(ids)
    );
    let states = states.fetch_all(&mut *connection).await?;
    let mut states: HashMap<_, _> = states.into_iter().map(|state| (state.page_id.clone(), state)).collect();
    let parents: Vec<_> = pages.iter().filter_map(|page| page.parent_id.as_deref()).collect();
    let visible = roles(connection, user_id, &parents).await?;
    for page in &mut pages {
        let state = states.remove(&page.id);
        (page.favorite_position, page.visited_at, page.notify) = state.map_or((None, None, None), |state| {
            (state.favorite_position, state.visited_at, state.notify)
        });
        page.parent_id = page.parent_id.take().filter(|id| visible.contains_key(id));
    }
    Ok(())
}

impl Memo {
    /// Finds the space of a page if a user may do something with it. Pages that they may not see are missing, as if they were not there.
    pub(super) async fn open(&self, user_id: &str, page_id: &str, needed: Role) -> Result<Opened> {
        // Everybody has a space, also those who have only come for the page of somebody else.
        self.space(user_id).await?;
        let found = sqlx::query!(
            r#"SELECT space.id, space.user_id, space.seq, page.source_id, page.parent_id, page.kind AS "kind: PageKind",
                      page.trashed_at IS NOT NULL AS "is_in_trash!: bool"
               FROM memo_page AS page JOIN memo_space AS space ON space.id = page.space_id WHERE page.id = ?"#,
            page_id
        );
        let found = found.fetch_optional(&self.database).await?.ok_or(AppError::MemoPageNotFound)?;
        let space = Space {
            id: found.id,
            user_id: found.user_id,
            seq: found.seq,
            changes_access: false,
        };
        let mut opened = Opened {
            space,
            role: Role::Owner,
            kind: found.kind,
            parent_id: found.parent_id,
            is_in_trash: found.is_in_trash,
        };
        if opened.space.user_id == user_id {
            return Ok(opened);
        }
        let mut connection = self.database.acquire().await?;
        let mut roles = roles(&mut connection, user_id, &[page_id]).await?;
        opened.role = match roles.remove(page_id).ok_or(AppError::MemoPageNotFound)? {
            Role::ContentEditor if found.source_id.is_some() => Role::Editor,
            role => role,
        };
        if opened.is_in_trash && opened.role < Role::Editor {
            Err(AppError::MemoPageNotFound)
        } else if opened.role < needed {
            Err(AppError::MemoNotAllowed)
        } else {
            Ok(opened)
        }
    }

    /// Finds the page that a source, a view, a property or an option belongs to.
    pub(super) async fn home_of(&self, id: Uuid) -> sqlx::Result<Option<String>> {
        let id = id.to_string();
        let home = sqlx::query_scalar!(
            r#"SELECT database_id AS "id!" FROM memo_source WHERE id = ?
               UNION ALL SELECT page_id FROM memo_view WHERE id = ?
               UNION ALL SELECT source.database_id FROM memo_property AS property JOIN memo_source AS source ON source.id = property.source_id
                         WHERE property.id = ?
               UNION ALL SELECT source.database_id FROM memo_option AS choice JOIN memo_property AS property ON property.id = choice.property_id
                         JOIN memo_source AS source ON source.id = property.source_id WHERE choice.id = ?"#,
            id,
            id,
            id,
            id
        );
        home.fetch_optional(&self.database).await
    }

    /// Finds the space that a source, a view, a property or an option is in, if the user may do something with it. What they may not see
    /// is looked for in their own space, where it is missing.
    pub(super) async fn home(&self, user_id: &str, id: Uuid, needed: Role) -> Result<Space> {
        let Some(page_id) = self.home_of(id).await? else {
            return Ok(self.space(user_id).await?);
        };
        match self.open(user_id, &page_id, needed).await {
            Ok(opened) => Ok(opened.space),
            Err(AppError::MemoPageNotFound) => Ok(self.space(user_id).await?),
            Err(error) => Err(error),
        }
    }

    /// Reads a page that a user may see, as it looks to them.
    pub(super) async fn open_page(&self, user_id: &str, page_id: &str, needed: Role) -> Result<(Page, Opened)> {
        let opened = self.open(user_id, page_id, needed).await?;
        let mut connection = self.database.acquire().await?;
        let mut page = Page::find(&mut connection, &opened.space.id, page_id).await?;
        if !opened.is_own() {
            show_to(&mut connection, user_id, [&mut page]).await?;
        }
        Ok((page, opened))
    }

    /// Who has a space, for those who see something in it.
    pub(super) async fn owner_of(&self, space: &Space) -> sqlx::Result<Person> {
        sqlx::query_as!(Person, "SELECT id, name, image FROM user WHERE id = ?", space.user_id)
            .fetch_one(&self.database)
            .await
    }

    /// Leaves out the pages that a user may not see.
    pub(super) async fn visible_to(&self, user_id: &str, page_ids: HashSet<Uuid>) -> Result<HashSet<Uuid>> {
        if page_ids.is_empty() {
            return Ok(page_ids);
        }
        let ids: Vec<_> = page_ids.iter().map(Uuid::to_string).collect();
        let own = sqlx::query_scalar!(
            "SELECT page.id FROM memo_page AS page JOIN memo_space AS space ON space.id = page.space_id
             JOIN JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS named ON named.id = page.id WHERE space.user_id = ?",
            Json(&ids),
            user_id
        );
        let mut connection = self.database.acquire().await?;
        let mut visible: HashSet<_> = own.fetch_all(&mut *connection).await?.into_iter().collect();
        let others: Vec<_> = ids.iter().filter(|id| !visible.contains(*id)).map(|id| &**id).collect();
        visible.extend(roles(&mut connection, user_id, &others).await?.into_keys());
        Ok(page_ids.into_iter().filter(|id| visible.contains(&id.to_string())).collect())
    }

    /// The users in whose spaces somebody else has a page.
    pub(super) async fn owners_for(&self, user_id: &str) -> sqlx::Result<Vec<Space>> {
        sqlx::query_as!(
            Space,
            r#"SELECT id, user_id, seq, FALSE AS "changes_access!: bool" FROM memo_space WHERE id IN (
                 SELECT page.space_id FROM memo_grant JOIN memo_page AS page ON page.id = memo_grant.page_id
                 WHERE memo_grant.user_id = ? AND memo_grant.role <> 'none'
             ) AND user_id <> ? ORDER BY id"#,
            user_id,
            user_id
        )
        .fetch_all(&self.database)
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_widest_until_the_way_ends() {
        let cases = [
            (vec![], None),
            (vec![Role::Viewer, Role::Editor], Some(Role::Editor)),
            (vec![Role::Editor, Role::Viewer], Some(Role::Editor)),
            (vec![Role::None, Role::Manager], None),
            (vec![Role::Viewer, Role::None, Role::Manager], Some(Role::Viewer)),
        ];
        for (granted, role) in cases {
            assert_eq!(widest(granted.clone()), role, "{granted:?}");
        }
    }
}
