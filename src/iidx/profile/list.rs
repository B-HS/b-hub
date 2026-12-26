use serde::Serialize;

use crate::{
    iidx::{
        Iidx,
        error::Result,
        file::file_url,
        page::{Pagination, offset},
    },
    time::Timestamp,
};

const PAGE_SIZE: u32 = 20;

/// The people who show what they achieved.
#[derive(Debug, Serialize)]
pub struct UserList {
    users: Vec<ListedUser>,
    pagination: Pagination,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ListedUser {
    handle: String,
    name: String,
    avatar_url: Option<String>,
    /// When they last recorded something.
    updated_at: Timestamp,
}

/// A profile that search engines may find.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedProfile {
    handle: String,
    updated_at: Timestamp,
}

impl Iidx {
    /// Lists everybody with a public profile who has ever recorded something, the last one first.
    pub async fn users(&self, page: u64) -> Result<UserList> {
        let rows = sqlx::query!(
            r#"SELECT profile.handle, account.name, profile.avatar_key, revision.updated_at AS "updated_at!: Timestamp"
               FROM iidx_record_revision revision
               JOIN iidx_profile profile ON profile.account_id = revision.account_id
               JOIN iidx_account account ON account.id = revision.account_id
               WHERE profile.is_public AND revision.updated_at IS NOT NULL
               ORDER BY revision.updated_at DESC, profile.handle LIMIT ? OFFSET ?"#,
            PAGE_SIZE,
            offset(page, PAGE_SIZE)
        );
        let rows = rows.fetch_all(&self.services.database).await?;
        let total = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM iidx_record_revision revision JOIN iidx_profile profile ON profile.account_id = revision.account_id
             WHERE profile.is_public AND revision.updated_at IS NOT NULL"
        );
        let users = rows.into_iter().map(|row| ListedUser {
            handle: row.handle,
            name: row.name,
            avatar_url: row.avatar_key.as_deref().map(file_url),
            updated_at: row.updated_at,
        });
        Ok(UserList {
            users: users.collect(),
            pagination: Pagination::new(page, PAGE_SIZE, total.fetch_one(&self.services.database).await?),
        })
    }

    /// Lists public profiles, the one that was edited last first. Their time is that of the last change to the profile or to a record.
    pub(in crate::iidx) async fn listed_profiles(&self, limit: u32) -> sqlx::Result<Vec<ListedProfile>> {
        sqlx::query_as!(
            ListedProfile,
            r#"SELECT profile.handle,
                   GREATEST(profile.updated_at, COALESCE(revision.updated_at, profile.updated_at)) AS "updated_at!: Timestamp"
               FROM iidx_profile profile LEFT JOIN iidx_record_revision revision ON revision.account_id = profile.account_id
               WHERE profile.is_public ORDER BY profile.updated_at DESC, profile.handle LIMIT ?"#,
            limit
        )
        .fetch_all(&self.services.database)
        .await
    }
}
