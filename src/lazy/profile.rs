use std::collections::HashSet;

use axum::body::Bytes;
use serde::Serialize;
use serde_json::{Map, Value};
use sqlx::{MySqlConnection, QueryBuilder};

use super::{Lazy, LazyUser};
use crate::{
    domain::Domain,
    error::{AppError, Result, retry_locked},
    heavy::{self, Lane},
    javascript::json,
    time::Timestamp,
};

/// The columns hold no more than this.
const MAX_ID_CHARACTERS: usize = 255;
const MAX_TEXT_BYTES: usize = 65_535;
/// There are about twenty recipes. MySQL takes no statement with more than 65,535 values.
const MAX_ENTRIES: usize = 1000;
/// Reading this much JSON takes less than a millisecond.
const MAX_QUICK_BYTES: usize = 32 * 1024;

/// What a user has set up, on all of their computers together.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    user_id: String,
    updated_at: Option<Timestamp>,
    environments: Vec<Environment>,
    custom_recipes: Vec<CustomRecipe>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Environment {
    recipe_id: String,
    pinned_version: Option<String>,
    custom_path: Option<String>,
    enabled: bool,
    updated_at: Timestamp,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CustomRecipe {
    recipe_id: String,
    recipe: Value,
    updated_at: Timestamp,
}

/// Everything that is to be there instead.
#[derive(Debug)]
pub struct Replacement {
    environments: Vec<NewEnvironment>,
    custom_recipes: Vec<NewRecipe>,
}

#[derive(Debug)]
struct NewEnvironment {
    recipe_id: String,
    pinned_version: Option<String>,
    custom_path: Option<String>,
    enabled: bool,
}

#[derive(Debug)]
struct NewRecipe {
    recipe_id: String,
    /// JSON with sorted names. Applications send them in any order.
    recipe_json: String,
}

/// What is stored of a user.
struct Rows {
    environments: Vec<Environment>,
    custom_recipes: Vec<RecipeRow>,
}

struct RecipeRow {
    recipe_id: String,
    recipe_json: String,
    updated_at: Timestamp,
}

/// Works with JSON of a certain length, in the background if that takes long. Do not call this with a connection to the database.
async fn work_on<T: Send + 'static>(bytes: usize, work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    if bytes <= MAX_QUICK_BYTES {
        return work();
    }
    heavy::run(Domain::Lazy, Lane::Shared, work).await?
}

impl Replacement {
    pub async fn read(body: Bytes) -> Result<Self> {
        work_on(body.len(), move || Self::parse(&body)).await
    }

    fn parse(body: &[u8]) -> Result<Self> {
        let body: Value = serde_json::from_slice(body).map_err(|error| AppError::invalid(error.to_string()))?;
        let environments = read_entries(&body, "environments", NewEnvironment::read)?;
        let custom_recipes = read_entries(&body, "customRecipes", NewRecipe::read)?;
        check_unique(environments.iter().map(|environment| environment.recipe_id.as_str()))?;
        check_unique(custom_recipes.iter().map(|recipe| recipe.recipe_id.as_str()))?;
        Ok(Self {
            environments,
            custom_recipes,
        })
    }
}

impl NewEnvironment {
    fn read(fields: &Map<String, Value>) -> Result<Self> {
        let enabled = match fields.get("enabled") {
            None => true,
            Some(Value::Bool(enabled)) => *enabled,
            Some(_) => return Err(AppError::invalid("enabled must be a boolean")),
        };
        Ok(Self {
            recipe_id: read_id(fields)?,
            pinned_version: read_text(fields, "pinnedVersion")?,
            custom_path: read_text(fields, "customPath")?,
            enabled,
        })
    }

    fn is_same(&self, row: &Environment) -> bool {
        self.pinned_version == row.pinned_version && self.custom_path == row.custom_path && self.enabled == row.enabled
    }
}

impl NewRecipe {
    fn read(fields: &Map<String, Value>) -> Result<Self> {
        let recipe = fields.get("recipe").filter(|recipe| recipe.is_object());
        let recipe = recipe.ok_or_else(|| AppError::invalid("recipe must be an object"))?;
        Ok(Self {
            recipe_id: read_id(fields)?,
            recipe_json: json::to_sorted_string(recipe),
        })
    }
}

fn read_entries<T>(body: &Value, name: &str, read: impl Fn(&Map<String, Value>) -> Result<T>) -> Result<Vec<T>> {
    let entries = body.get(name).and_then(Value::as_array);
    let entries = entries.ok_or_else(|| AppError::invalid(format!("{name} must be a list")))?;
    if entries.len() > MAX_ENTRIES {
        return Err(AppError::invalid(format!("{name} is too long")));
    }
    let read_entry = |entry: &Value| {
        let fields = entry.as_object();
        read(fields.ok_or_else(|| AppError::invalid(format!("{name} must hold objects")))?)
    };
    entries.iter().map(read_entry).collect()
}

fn read_id(fields: &Map<String, Value>) -> Result<String> {
    let id = fields.get("recipeId").and_then(Value::as_str);
    id.filter(|id| !id.is_empty() && id.chars().count() <= MAX_ID_CHARACTERS)
        .map(str::to_owned)
        .ok_or_else(|| AppError::invalid("recipeId must be a text of a usual length"))
}

fn read_text(fields: &Map<String, Value>, name: &str) -> Result<Option<String>> {
    match fields.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.len() <= MAX_TEXT_BYTES => Ok(Some(text.clone())),
        Some(_) => Err(AppError::invalid(format!("{name} must be a text of a usual length"))),
    }
}

fn check_unique<'a>(ids: impl Iterator<Item = &'a str>) -> Result<()> {
    let mut seen = HashSet::new();
    for id in ids {
        if !seen.insert(id) {
            return Err(AppError::invalid("every recipeId may only be there once"));
        }
    }
    Ok(())
}

impl Rows {
    /// Sorts nearly like `localeCompare`, which the former server used. Applications look entries up and do not mind.
    async fn read(connection: &mut MySqlConnection, user_id: &str) -> sqlx::Result<Self> {
        let environments = sqlx::query_as!(
            Environment,
            r#"
            SELECT recipe_id, pinned_version, custom_path, enabled AS "enabled: bool", updated_at
            FROM lazy_environments WHERE user_id = ?
            ORDER BY recipe_id COLLATE utf8mb4_0900_as_cs, recipe_id
            "#,
            user_id
        )
        .fetch_all(&mut *connection)
        .await?;
        let custom_recipes = sqlx::query_as!(
            RecipeRow,
            "SELECT recipe_id, recipe_json, updated_at FROM lazy_custom_recipes WHERE user_id = ?
             ORDER BY recipe_id COLLATE utf8mb4_0900_as_cs, recipe_id",
            user_id
        )
        .fetch_all(connection)
        .await?;
        Ok(Self {
            environments,
            custom_recipes,
        })
    }

    async fn into_profile(self, user_id: String) -> Result<Profile> {
        let bytes = self.custom_recipes.iter().map(|row| row.recipe_json.len()).sum();
        work_on(bytes, move || self.build_profile(user_id)).await
    }

    fn build_profile(self, user_id: String) -> Result<Profile> {
        let environment_times = self.environments.iter().map(|row| row.updated_at);
        let recipe_times = self.custom_recipes.iter().map(|row| row.updated_at);
        let updated_at = environment_times.chain(recipe_times).max();
        let custom_recipes = self.custom_recipes.into_iter().map(|row| {
            Ok(CustomRecipe {
                recipe: serde_json::from_str(&row.recipe_json)?,
                recipe_id: row.recipe_id,
                updated_at: row.updated_at,
            })
        });
        Ok(Profile {
            user_id,
            updated_at,
            custom_recipes: custom_recipes.collect::<Result<_>>()?,
            environments: self.environments,
        })
    }
}

impl Lazy {
    pub async fn profile(&self, user: &LazyUser) -> Result<Profile> {
        // Both lists come from the same moment.
        let mut transaction = self.services.database.begin().await?;
        let rows = Rows::read(&mut transaction, &user.id).await?;
        transaction.commit().await?;
        rows.into_profile(user.github_id.clone()).await
    }

    /// Stores what a computer has set up instead of everything before. What did not change keeps its time.
    pub async fn replace_profile(&self, user: &LazyUser, new: &Replacement) -> Result<Profile> {
        let rows = retry_locked(|| self.try_to_replace(&user.id, new)).await?;
        let rows = rows.ok_or(AppError::Unauthorized)?;
        rows.into_profile(user.github_id.clone()).await
    }

    /// Finds nothing if the user has just been deleted. Other requests of the same user wait until this one is done.
    async fn try_to_replace(&self, user_id: &str, new: &Replacement) -> sqlx::Result<Option<Rows>> {
        let mut transaction = self.services.database.begin().await?;
        let user = sqlx::query!("SELECT id FROM user WHERE id = ? FOR UPDATE", user_id)
            .fetch_optional(&mut *transaction)
            .await?;
        if user.is_none() {
            return Ok(None);
        }
        let stored = Rows::read(&mut transaction, user_id).await?;
        let now = Timestamp::now();
        sqlx::query!("DELETE FROM lazy_environments WHERE user_id = ?", user_id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query!("DELETE FROM lazy_custom_recipes WHERE user_id = ?", user_id)
            .execute(&mut *transaction)
            .await?;
        if !new.environments.is_empty() {
            let mut query =
                QueryBuilder::new("INSERT INTO lazy_environments (user_id, recipe_id, pinned_version, custom_path, enabled, updated_at) ");
            query.push_values(&new.environments, |mut row, environment| {
                let is_same = |stored: &&Environment| stored.recipe_id == environment.recipe_id && environment.is_same(stored);
                let unchanged = stored.environments.iter().find(is_same);
                row.push_bind(user_id)
                    .push_bind(&environment.recipe_id)
                    .push_bind(&environment.pinned_version)
                    .push_bind(&environment.custom_path)
                    .push_bind(environment.enabled)
                    .push_bind(unchanged.map_or(now, |stored| stored.updated_at));
            });
            query.build().execute(&mut *transaction).await?;
        }
        if !new.custom_recipes.is_empty() {
            let mut query = QueryBuilder::new("INSERT INTO lazy_custom_recipes (user_id, recipe_id, recipe_json, updated_at) ");
            query.push_values(&new.custom_recipes, |mut row, recipe| {
                let is_same = |stored: &&RecipeRow| stored.recipe_id == recipe.recipe_id && stored.recipe_json == recipe.recipe_json;
                let unchanged = stored.custom_recipes.iter().find(is_same);
                row.push_bind(user_id)
                    .push_bind(&recipe.recipe_id)
                    .push_bind(&recipe.recipe_json)
                    .push_bind(unchanged.map_or(now, |stored| stored.updated_at));
            });
            query.build().execute(&mut *transaction).await?;
        }
        let rows = Rows::read(&mut transaction, user_id).await?;
        transaction.commit().await?;
        Ok(Some(rows))
    }
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt;
    use serde_json::json;

    use super::*;
    use crate::golden;

    #[test]
    fn accepts_the_same_profiles_as_the_original() {
        for (input, output) in golden::cases(include_str!("../../tools/compare/golden/lazy/profile-input.json")) {
            let found = Replacement::parse(input.to_string().as_bytes()).ok().map(|new| {
                let environments = new.environments.into_iter().map(|new| {
                    json!({
                        "recipeId": new.recipe_id,
                        "pinnedVersion": new.pinned_version,
                        "customPath": new.custom_path,
                        "enabled": new.enabled,
                    })
                });
                let recipes = new.custom_recipes.into_iter();
                let read = |json: String| serde_json::from_str::<Value>(&json).unwrap();
                let recipes = recipes.map(|new| json!({ "recipeId": new.recipe_id, "recipe": read(new.recipe_json) }));
                json!({ "environments": environments.collect::<Vec<_>>(), "customRecipes": recipes.collect::<Vec<_>>() })
            });
            assert_eq!(output, json!(found), "{input}");
        }
    }

    #[tokio::test]
    async fn only_large_profiles_are_read_in_the_background() {
        let recipe = |bytes: usize| json!({ "text": "a".repeat(bytes) });
        for (bytes, is_quick) in [(100, true), (1024 * 1024, false)] {
            let body = json!({ "environments": [], "customRecipes": [{ "recipeId": "a", "recipe": recipe(bytes) }] });
            let read = Replacement::read(body.to_string().into());
            assert_eq!(read.now_or_never().is_some(), is_quick, "{bytes}");
            let rows = Rows {
                environments: Vec::new(),
                custom_recipes: vec![RecipeRow {
                    recipe_id: "a".to_owned(),
                    recipe_json: recipe(bytes).to_string(),
                    updated_at: Timestamp::now(),
                }],
            };
            let profile = rows.into_profile("1".to_owned());
            assert_eq!(profile.now_or_never().is_some(), is_quick, "{bytes}");
        }
        assert!(Replacement::read("{".repeat(MAX_QUICK_BYTES + 1).into()).await.is_err());
    }

    #[test]
    fn refuses_what_does_not_fit() {
        let environment =
            |id: String, version: String| json!({ "environments": [{ "recipeId": id, "pinnedVersion": version }], "customRecipes": [] });
        let is_accepted = |body: Value| Replacement::parse(body.to_string().as_bytes()).is_ok();
        assert!(is_accepted(environment("가".repeat(255), "a".repeat(65_535))));
        assert!(!is_accepted(environment("가".repeat(256), String::new())));
        assert!(!is_accepted(environment("a".to_owned(), "a".repeat(65_536))));
        let recipes = |count: usize| {
            let recipes: Vec<_> = (0..count).map(|id| json!({ "recipeId": id.to_string(), "recipe": {} })).collect();
            json!({ "environments": [], "customRecipes": recipes })
        };
        assert!(is_accepted(recipes(1000)));
        assert!(!is_accepted(recipes(1001)));
        assert!(Replacement::parse(b"").is_err());
        assert!(Replacement::parse(b"{bad").is_err());
    }
}
