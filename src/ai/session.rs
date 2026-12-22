use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::types::Json;
use uuid::Uuid;

use super::{
    Ai, ProviderName,
    provider::{ChatMessage, Role},
};
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

const DEFAULT_LIMIT: u32 = 20;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub provider: String,
    pub model_id: String,
    title: Option<String>,
    pub feature_key: Option<String>,
    pub prompt_ids: Option<Json<Vec<i32>>>,
    last_message_at: Option<Timestamp>,
    created_at: Timestamp,
    updated_at: Timestamp,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    id: i64,
    session_id: String,
    role: String,
    content: String,
    model_id: Option<String>,
    input_tokens: Option<i32>,
    output_tokens: Option<i32>,
    duration_ms: Option<i32>,
    created_at: Timestamp,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct SessionFilter {
    #[garde(inner(length(chars, max = 50)))]
    feature_key: Option<String>,
    #[serde(default = "first_page")]
    #[garde(range(min = 1))]
    pub page: u32,
    #[serde(default = "default_limit")]
    #[garde(range(min = 1, max = 100))]
    pub limit: u32,
}

fn first_page() -> u32 {
    1
}

fn default_limit() -> u32 {
    DEFAULT_LIMIT
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewSession {
    provider: ProviderName,
    #[garde(length(chars, min = 1, max = 100))]
    model_id: String,
    #[garde(inner(length(chars, max = 255)))]
    title: Option<String>,
    #[garde(inner(length(chars, max = 50)))]
    feature_key: Option<String>,
    #[garde(inner(length(max = 50)))]
    prompt_ids: Option<Vec<i32>>,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
pub struct SessionChanges {
    #[garde(inner(length(chars, max = 255)))]
    title: Option<String>,
    #[garde(inner(length(chars, min = 1, max = 100)))]
    model_id: Option<String>,
    #[garde(inner(length(max = 50)))]
    prompt_ids: Option<Vec<i32>>,
}

macro_rules! select_sessions {
    ($condition:literal, $($argument:expr),+ $(,)?) => {
        sqlx::query_as!(
            Session,
            r#"SELECT id, provider, model_id, title, feature_key, prompt_ids AS "prompt_ids: Json<Vec<i32>>", last_message_at,
                      created_at, updated_at
               FROM ai_sessions WHERE "# + $condition,
            $($argument),+
        )
    };
}

impl Ai {
    pub async fn sessions(&self, user_id: &str, filter: &SessionFilter) -> sqlx::Result<(Vec<Session>, i64)> {
        let feature_key = filter.feature_key.as_deref().filter(|key| !key.is_empty());
        let rows = select_sessions!(
            "user_id = ? AND (? IS NULL OR feature_key = ?) ORDER BY last_message_at DESC, created_at DESC LIMIT ? OFFSET ?",
            user_id,
            feature_key,
            feature_key,
            filter.limit,
            u64::from(filter.page - 1) * u64::from(filter.limit)
        );
        let total = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM ai_sessions WHERE user_id = ? AND (? IS NULL OR feature_key = ?)",
            user_id,
            feature_key,
            feature_key
        );
        tokio::try_join!(rows.fetch_all(&self.database), total.fetch_one(&self.database))
    }

    pub(super) async fn session(&self, user_id: &str, id: &str) -> Result<Session> {
        select_sessions!("id = ? AND user_id = ?", id, user_id)
            .fetch_optional(&self.database)
            .await?
            .ok_or(AppError::AiSessionNotFound)
    }

    pub async fn create_session(&self, user_id: &str, new: NewSession) -> Result<Session> {
        let prompt_ids = new.prompt_ids.as_deref().unwrap_or_default();
        let (connection, _) = tokio::try_join!(self.usable_connection(user_id, new.provider), self.preamble(user_id, prompt_ids))?;
        let id = Uuid::new_v4().to_string();
        sqlx::query!(
            "
            INSERT INTO ai_sessions (id, user_id, provider_id, provider, model_id, title, feature_key, prompt_ids)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?)
            ",
            id,
            user_id,
            connection.id,
            new.provider.as_str(),
            new.model_id,
            new.title,
            new.feature_key,
            new.prompt_ids.map(Json)
        )
        .execute(&self.database)
        .await?;
        self.session(user_id, &id).await
    }

    pub async fn change_session(&self, user_id: &str, id: &str, changes: SessionChanges) -> Result<Session> {
        sqlx::query!(
            "
            UPDATE ai_sessions
            SET title = COALESCE(?, title), model_id = COALESCE(?, model_id), prompt_ids = COALESCE(?, prompt_ids), updated_at = ?
            WHERE id = ? AND user_id = ?
            ",
            changes.title,
            changes.model_id,
            changes.prompt_ids.map(Json),
            Timestamp::now(),
            id,
            user_id
        )
        .execute(&self.database)
        .await?;
        self.session(user_id, id).await
    }

    pub async fn delete_session(&self, user_id: &str, id: &str) -> Result<()> {
        let deleted = sqlx::query!("DELETE FROM ai_sessions WHERE id = ? AND user_id = ?", id, user_id)
            .execute(&self.database)
            .await?;
        if deleted.rows_affected() == 0 {
            return Err(AppError::AiSessionNotFound);
        }
        Ok(())
    }

    pub async fn messages(&self, user_id: &str, session_id: &str, page: u32, limit: u32) -> Result<(Vec<Message>, i64)> {
        let total = sqlx::query_scalar!(
            r#"
            SELECT (SELECT COUNT(*) FROM ai_messages WHERE session_id = ai_sessions.id) AS "total!"
            FROM ai_sessions
            WHERE id = ? AND user_id = ?
            "#,
            session_id,
            user_id
        );
        let rows = sqlx::query_as!(
            Message,
            "
            SELECT ai_messages.id, session_id, role, content, ai_messages.model_id, input_tokens, output_tokens, duration_ms,
                   ai_messages.created_at
            FROM ai_messages
            JOIN ai_sessions ON ai_sessions.id = ai_messages.session_id
            WHERE session_id = ? AND ai_sessions.user_id = ?
            ORDER BY ai_messages.created_at, ai_messages.id
            LIMIT ? OFFSET ?
            ",
            session_id,
            user_id,
            limit,
            u64::from(page - 1) * u64::from(limit)
        );
        let (total, rows) = tokio::try_join!(total.fetch_optional(&self.database), rows.fetch_all(&self.database))?;
        Ok((rows, total.ok_or(AppError::AiSessionNotFound)?))
    }

    /// Loads the end of a conversation, oldest message first.
    pub(super) async fn recent_messages(&self, session_id: &str, limit: u32) -> sqlx::Result<Vec<ChatMessage>> {
        let rows = sqlx::query!(
            "SELECT role, content FROM ai_messages WHERE session_id = ? ORDER BY created_at DESC, id DESC LIMIT ?",
            session_id,
            limit
        )
        .fetch_all(&self.database)
        .await?;
        let messages = rows.into_iter().rev().map(|row| ChatMessage {
            role: if row.role == "assistant" { Role::Assistant } else { Role::User },
            content: row.content,
            images: Vec::new(),
        });
        Ok(messages.collect())
    }
}
