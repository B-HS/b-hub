//! What administrators see and change of the AI that users have connected. Credentials and what people have written are left out.

use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use super::{
    Ai, ProviderName,
    connection::{Connection, ConnectionStatus, NewStatus},
    prompt::Stage,
};
use crate::{
    error::{AppError, Result},
    listing::{Listing, MAX_LIMIT, Paging, default_limit, first_page},
    response::Page,
    time::Timestamp,
};

/// Shown when it is not known why a connection has to be set up again.
const UNKNOWN_REASON: &str = "re-register required";

const CONNECTIONS: Listing<'_> = Listing {
    columns: "ai_providers.id, ai_providers.user_id, user.email AS user_email, ai_providers.provider, ai_providers.auth_type, \
              ai_providers.status, ai_providers.status_detail, \
              COALESCE(ai_providers.display_name, ai_providers.provider) AS display_name, ai_providers.last_used_at, \
              ai_providers.last_refreshed_at, ai_providers.models_fetched_at, ai_providers.created_at, ai_providers.updated_at",
    from: "ai_providers JOIN user ON user.id = ai_providers.user_id",
    order: "ai_providers.created_at DESC, ai_providers.id DESC",
};
const SESSIONS: Listing<'_> = Listing {
    columns: "ai_sessions.id, ai_sessions.user_id, user.email AS user_email, ai_sessions.provider, ai_sessions.model_id, \
              ai_sessions.title, ai_sessions.feature_key, \
              (SELECT COUNT(*) FROM ai_messages WHERE ai_messages.session_id = ai_sessions.id) AS message_count, \
              ai_sessions.last_message_at, ai_sessions.created_at",
    from: "ai_sessions JOIN user ON user.id = ai_sessions.user_id",
    order: "ai_sessions.created_at DESC, ai_sessions.id DESC",
};
const PROMPTS: Listing<'_> = Listing {
    columns: "ai_prompts.id, ai_prompts.user_id, user.email AS user_email, ai_prompts.name, ai_prompts.description, ai_prompts.stage, \
              ai_prompts.feature_key, ai_prompts.sort_order, ai_prompts.is_active, ai_prompts.created_at, ai_prompts.updated_at",
    from: "ai_prompts JOIN user ON user.id = ai_prompts.user_id",
    order: "ai_prompts.created_at DESC, ai_prompts.id DESC",
};

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct ConnectionQuery {
    q: Option<String>,
    user_id: Option<String>,
    provider: Option<ProviderName>,
    status: Option<ConnectionStatus>,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct SessionQuery {
    q: Option<String>,
    user_id: Option<String>,
    provider: Option<ProviderName>,
    feature_key: Option<String>,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct PromptQuery {
    q: Option<String>,
    user_id: Option<String>,
    stage: Option<Stage>,
    feature_key: Option<String>,
    is_active: Option<bool>,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = MAX_LIMIT))]
    limit: u32,
}

/// A connection with the user it belongs to.
#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct OwnedConnection {
    user_id: String,
    user_email: String,
    #[serde(flatten)]
    #[sqlx(flatten)]
    connection: Connection,
}

/// A conversation without what was said in it.
#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct SessionOverview {
    id: String,
    user_id: String,
    user_email: String,
    provider: String,
    model_id: String,
    title: Option<String>,
    feature_key: Option<String>,
    message_count: i64,
    last_message_at: Option<Timestamp>,
    created_at: Timestamp,
}

/// A prompt without its text.
#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct PromptOverview {
    id: i32,
    user_id: String,
    user_email: String,
    name: String,
    description: Option<String>,
    stage: String,
    feature_key: Option<String>,
    sort_order: i32,
    is_active: bool,
    created_at: Timestamp,
    updated_at: Timestamp,
}

impl Ai {
    pub async fn all_connections(&self, query: &ConnectionQuery) -> sqlx::Result<Page<OwnedConnection>> {
        CONNECTIONS
            .page(&self.database, Paging::new(query.page, query.limit), |rows| {
                rows.contains(&["user.email", "ai_providers.display_name"], query.q.as_deref());
                rows.equals("ai_providers.user_id", query.user_id.clone());
                rows.equals("ai_providers.provider", query.provider.map(ProviderName::as_str));
                rows.equals("ai_providers.status", query.status.map(ConnectionStatus::name));
            })
            .await
    }

    pub async fn all_sessions(&self, query: &SessionQuery) -> sqlx::Result<Page<SessionOverview>> {
        SESSIONS
            .page(&self.database, Paging::new(query.page, query.limit), |rows| {
                rows.contains(&["user.email", "ai_sessions.title"], query.q.as_deref());
                rows.equals("ai_sessions.user_id", query.user_id.clone());
                rows.equals("ai_sessions.provider", query.provider.map(ProviderName::as_str));
                rows.equals("ai_sessions.feature_key", query.feature_key.clone());
            })
            .await
    }

    pub async fn all_prompts(&self, query: &PromptQuery) -> sqlx::Result<Page<PromptOverview>> {
        PROMPTS
            .page(&self.database, Paging::new(query.page, query.limit), |rows| {
                rows.contains(&["user.email", "ai_prompts.name"], query.q.as_deref());
                rows.equals("ai_prompts.user_id", query.user_id.clone());
                rows.equals("ai_prompts.stage", query.stage.map(Stage::name));
                rows.equals("ai_prompts.feature_key", query.feature_key.clone());
                rows.equals("ai_prompts.is_active", query.is_active);
            })
            .await
    }

    /// Switches a connection on or off, whoever it belongs to. One that has to be set up again cannot be switched on, not even after
    /// it was switched off here, which is why the reason for that stays. Its owner removes the reason by switching it off or on.
    pub async fn switch_connection(&self, id: i32, status: NewStatus) -> Result<OwnedConnection> {
        let status = ConnectionStatus::from(status).name();
        let switched = sqlx::query!(
            "
            UPDATE ai_providers
            SET status_detail = IF(status = 'reauth_required', COALESCE(status_detail, ?), status_detail), status = ?, updated_at = ?
            WHERE id = ? AND (? = 'disabled' OR status = 'active' OR (status = 'disabled' AND status_detail IS NULL))
            ",
            UNKNOWN_REASON,
            status,
            Timestamp::now(),
            id,
            status
        )
        .execute(&self.database)
        .await?;
        let found = CONNECTIONS.fetch(&self.database, Paging::new(1, 1), |rows| rows.equals("ai_providers.id", Some(id)));
        let (connections, _) = found.await?;
        let connection = connections.into_iter().next().ok_or(AppError::AiProviderNotFound)?;
        if switched.rows_affected() == 0 {
            return Err(AppError::AiProviderNeedsReauth);
        }
        Ok(connection)
    }

    /// Deletes a connection, whoever it belongs to. Its conversations stay.
    pub async fn delete_any_connection(&self, id: i32) -> Result<()> {
        let deleted = sqlx::query!("DELETE FROM ai_providers WHERE id = ?", id)
            .execute(&self.database)
            .await?;
        if deleted.rows_affected() == 0 {
            return Err(AppError::AiProviderNotFound);
        }
        Ok(())
    }
}
