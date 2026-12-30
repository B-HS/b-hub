use serde::Serialize;
use serde_json::{Map, Value};
use sqlx::{MySqlConnection, QueryBuilder, types::Json};

use super::{Ai, ProviderName, connection::UsableConnection, provider::ModelInfo};
use crate::{
    error::{Result, retry_locked},
    time::Timestamp,
};

/// As much as the table has room for.
const MAX_ID_CHARS: usize = 100;
const MAX_NAME_CHARS: usize = 255;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    id: i32,
    provider_id: i32,
    model_id: String,
    display_name: String,
    metadata: Option<Json<Map<String, Value>>>,
    fetched_at: Timestamp,
}

impl Ai {
    /// Lists the models that a provider offered when they were fetched last.
    pub async fn models(&self, user_id: &str, provider: ProviderName) -> Result<Vec<Model>> {
        let connection = self.usable_connection(user_id, provider).await?;
        if connection.models_fetched_at.is_none() {
            // An application has stored the key, which does not ask for the models.
            return self.refresh_models(user_id, provider).await;
        }
        Ok(self.stored_models(connection.id).await?)
    }

    pub async fn refresh_models(&self, user_id: &str, provider: ProviderName) -> Result<Vec<Model>> {
        let connection = self.usable_connection(user_id, provider).await?;
        let models = async { self.open(&connection).await?.models().await };
        let models = match models.await {
            Ok(models) => models,
            Err(error) => {
                self.note_refusal(&connection, &error).await;
                return Err(error);
            }
        };
        if retry_locked(|| self.store_fetched_models(&connection, &models)).await? {
            Ok(self.stored_models(connection.id).await?)
        } else {
            Box::pin(self.models(user_id, provider)).await
        }
    }

    /// Stores the models that were fetched for a connection, unless it has got others or was deleted since then. While a provider
    /// answers, the user may connect with other credentials, which give access to other models.
    async fn store_fetched_models(&self, connection: &UsableConnection, models: &[ModelInfo]) -> sqlx::Result<bool> {
        let now = Timestamp::now();
        let mut transaction = self.database.begin().await?;
        let updated = sqlx::query!(
            "UPDATE ai_providers SET models_fetched_at = ?, updated_at = ? WHERE id = ? AND models_fetched_at <=> ? AND checked_at <=> ?",
            now,
            now,
            connection.id,
            connection.models_fetched_at,
            connection.checked_at
        )
        .execute(&mut *transaction)
        .await?;
        if updated.rows_affected() == 0 {
            return Ok(false);
        }
        replace_models(&mut transaction, connection.id, models, now).await?;
        transaction.commit().await?;
        Ok(true)
    }

    async fn stored_models(&self, connection_id: i32) -> sqlx::Result<Vec<Model>> {
        sqlx::query_as!(
            Model,
            r#"
            SELECT id, provider_id, model_id, COALESCE(display_name, model_id) AS "display_name!",
                   metadata AS "metadata: Json<Map<String, Value>>", fetched_at
            FROM ai_models
            WHERE provider_id = ?
            ORDER BY model_id
            "#,
            connection_id
        )
        .fetch_all(&self.database)
        .await
    }
}

/// Replaces the models of a connection with those that its provider offers now. The connection has to be changed before in the same
/// transaction, so that requests for the same one wait for each other.
pub(super) async fn replace_models(
    transaction: &mut MySqlConnection,
    connection_id: i32,
    models: &[ModelInfo],
    fetched_at: Timestamp,
) -> sqlx::Result<()> {
    // Deleting nothing would lock the place where other new connections put their models.
    let has_models = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM ai_models WHERE provider_id = ?) AS "has_models!: bool""#,
        connection_id
    )
    .fetch_one(&mut *transaction)
    .await?;
    if has_models {
        sqlx::query!("DELETE FROM ai_models WHERE provider_id = ?", connection_id)
            .execute(&mut *transaction)
            .await?;
    }

    // What a provider sends must not keep anybody from connecting, so models that cannot be stored or come twice are left out.
    let models: Vec<_> = models.iter().filter(|model| model.id.chars().count() <= MAX_ID_CHARS).collect();
    if models.is_empty() {
        return Ok(());
    }
    let mut query = QueryBuilder::new("INSERT INTO ai_models (provider_id, model_id, display_name, metadata, fetched_at) ");
    query.push_values(models, |mut row, model| {
        row.push_bind(connection_id)
            .push_bind(&model.id)
            .push_bind(model.name.as_ref().filter(|name| name.chars().count() <= MAX_NAME_CHARS))
            .push_bind(model.metadata.as_ref().map(Json))
            .push_bind(fetched_at);
    });
    query.push(" ON DUPLICATE KEY UPDATE provider_id = provider_id");
    query.build().execute(transaction).await?;
    Ok(())
}
