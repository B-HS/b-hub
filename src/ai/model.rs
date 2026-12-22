use serde::Serialize;
use serde_json::{Map, Value};
use sqlx::{QueryBuilder, types::Json};

use super::{Ai, ProviderName};
use crate::{error::Result, time::Timestamp};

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
        Ok(self.stored_models(connection.id).await?)
    }

    pub async fn refresh_models(&self, user_id: &str, provider: ProviderName) -> Result<Vec<Model>> {
        let connection = self.usable_connection(user_id, provider).await?;
        let models = async { self.open(&connection).await?.models().await };
        let models = match models.await {
            Ok(models) => models,
            Err(error) => {
                self.note_refusal(connection.id, &error).await;
                return Err(error);
            }
        };

        let now = Timestamp::now();
        let mut transaction = self.database.begin().await?;
        sqlx::query!("DELETE FROM ai_models WHERE provider_id = ?", connection.id)
            .execute(&mut *transaction)
            .await?;
        if !models.is_empty() {
            let mut query = QueryBuilder::new("INSERT INTO ai_models (provider_id, model_id, display_name, metadata, fetched_at) ");
            query.push_values(models, |mut row, model| {
                row.push_bind(connection.id)
                    .push_bind(model.id)
                    .push_bind(model.name)
                    .push_bind(model.metadata.map(Json))
                    .push_bind(now);
            });
            query.build().execute(&mut *transaction).await?;
        }
        sqlx::query!(
            "UPDATE ai_providers SET models_fetched_at = ?, updated_at = ? WHERE id = ?",
            now,
            now,
            connection.id
        )
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(self.stored_models(connection.id).await?)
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
