use garde::Validate;
use serde::{Deserialize, Serialize};
use sqlx::QueryBuilder;

use super::{
    Ai,
    provider::{ChatMessage, Role},
};
use crate::{
    error::{AppError, Result},
    time::Timestamp,
};

/// Where a prompt is placed in a conversation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, strum::IntoStaticStr)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum Stage {
    #[default]
    System,
    Context,
    User,
    Assistant,
}

impl Stage {
    pub(super) fn name(self) -> &'static str {
        self.into()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prompt {
    id: i32,
    name: String,
    description: Option<String>,
    stage: String,
    content: String,
    feature_key: Option<String>,
    sort_order: i32,
    is_active: bool,
    created_at: Timestamp,
    updated_at: Timestamp,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct PromptFilter {
    #[garde(inner(length(max = 50)))]
    feature_key: Option<String>,
    stage: Option<Stage>,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewPrompt {
    #[garde(length(chars, min = 1, max = 100))]
    name: String,
    #[garde(inner(length(chars, max = 255)))]
    description: Option<String>,
    #[serde(default)]
    stage: Stage,
    #[garde(length(chars, min = 1, max = 20_000))]
    content: String,
    #[garde(inner(length(chars, max = 50)))]
    feature_key: Option<String>,
    #[serde(default)]
    #[garde(range(min = 0))]
    sort_order: i32,
    #[serde(default = "yes")]
    is_active: bool,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct PromptChanges {
    #[garde(inner(length(chars, min = 1, max = 100)))]
    name: Option<String>,
    #[garde(inner(length(chars, max = 255)))]
    description: Option<String>,
    stage: Option<Stage>,
    #[garde(inner(length(chars, min = 1, max = 20_000)))]
    content: Option<String>,
    #[garde(inner(length(chars, max = 50)))]
    feature_key: Option<String>,
    #[garde(inner(range(min = 0)))]
    sort_order: Option<i32>,
    is_active: Option<bool>,
}

/// What the prompts of a user add to a conversation.
#[derive(Default)]
pub struct Preamble {
    pub system: Vec<String>,
    pub messages: Vec<ChatMessage>,
}

impl Ai {
    pub async fn prompts(&self, user_id: &str, filter: &PromptFilter) -> sqlx::Result<Vec<Prompt>> {
        let feature_key = filter.feature_key.as_deref().filter(|key| !key.is_empty());
        let stage = filter.stage.map(Stage::name);
        sqlx::query_as!(
            Prompt,
            r#"
            SELECT id, name, description, stage, content, feature_key, sort_order, is_active AS "is_active: bool", created_at, updated_at
            FROM ai_prompts
            WHERE user_id = ? AND (? IS NULL OR feature_key = ?) AND (? IS NULL OR stage = ?)
            ORDER BY sort_order, id
            "#,
            user_id,
            feature_key,
            feature_key,
            stage,
            stage
        )
        .fetch_all(&self.database)
        .await
    }

    async fn prompt(&self, user_id: &str, id: i32) -> Result<Prompt> {
        sqlx::query_as!(
            Prompt,
            r#"
            SELECT id, name, description, stage, content, feature_key, sort_order, is_active AS "is_active: bool", created_at, updated_at
            FROM ai_prompts
            WHERE id = ? AND user_id = ?
            "#,
            id,
            user_id
        )
        .fetch_optional(&self.database)
        .await?
        .ok_or(AppError::AiPromptNotFound)
    }

    pub async fn create_prompt(&self, user_id: &str, new: NewPrompt) -> Result<Prompt> {
        let inserted = sqlx::query!(
            "
            INSERT INTO ai_prompts (user_id, name, description, stage, content, feature_key, sort_order, is_active)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?)
            ",
            user_id,
            new.name,
            new.description,
            new.stage.name(),
            new.content,
            new.feature_key,
            new.sort_order,
            new.is_active
        )
        .execute(&self.database)
        .await?;
        let id = i32::try_from(inserted.last_insert_id()).expect("id is an INT column");
        self.prompt(user_id, id).await
    }

    pub async fn change_prompt(&self, user_id: &str, id: i32, changes: PromptChanges) -> Result<Prompt> {
        sqlx::query!(
            "
            UPDATE ai_prompts
            SET name = COALESCE(?, name), description = COALESCE(?, description), stage = COALESCE(?, stage),
                content = COALESCE(?, content), feature_key = COALESCE(?, feature_key), sort_order = COALESCE(?, sort_order),
                is_active = COALESCE(?, is_active), updated_at = ?
            WHERE id = ? AND user_id = ?
            ",
            changes.name,
            changes.description,
            changes.stage.map(Stage::name),
            changes.content,
            changes.feature_key,
            changes.sort_order,
            changes.is_active,
            Timestamp::now(),
            id,
            user_id
        )
        .execute(&self.database)
        .await?;
        self.prompt(user_id, id).await
    }

    pub async fn delete_prompt(&self, user_id: &str, id: i32) -> Result<()> {
        let deleted = sqlx::query!("DELETE FROM ai_prompts WHERE id = ? AND user_id = ?", id, user_id)
            .execute(&self.database)
            .await?;
        if deleted.rows_affected() == 0 {
            return Err(AppError::AiPromptNotFound);
        }
        Ok(())
    }

    /// Loads the active prompts among those given. All of them must belong to the user.
    pub(super) async fn preamble(&self, user_id: &str, ids: &[i32]) -> Result<Preamble> {
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            return Ok(Preamble::default());
        }
        let mut query = QueryBuilder::new("SELECT stage, content, is_active FROM ai_prompts WHERE user_id = ");
        query.push_bind(user_id).push(" AND id IN (");
        let mut list = query.separated(", ");
        for id in &ids {
            list.push_bind(id);
        }
        query.push(") ORDER BY sort_order, id");
        let prompts: Vec<(String, String, bool)> = query.build_query_as().fetch_all(&self.database).await?;
        if prompts.len() != ids.len() {
            return Err(AppError::AiPromptNotFound);
        }

        let mut preamble = Preamble::default();
        for (stage, content, _) in prompts.into_iter().filter(|(_, _, is_active)| *is_active) {
            let role = match stage.as_str() {
                "user" => Role::User,
                "assistant" => Role::Assistant,
                _ => {
                    preamble.system.push(content);
                    continue;
                }
            };
            preamble.messages.push(ChatMessage {
                role,
                content,
                images: Vec::new(),
            });
        }
        Ok(preamble)
    }
}
