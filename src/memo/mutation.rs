use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Acquire, MySqlConnection, types::Json};
use uuid::Uuid;

use super::{
    Memo,
    page::{NewPage, Page, PageChanges, is_place},
    source::{RelationChange, ValueChanges, ViewChanges, ViewPreference},
    space::Space,
    tree::{Destination, Editor},
};
use crate::error::{AppError, Result, is_duplicate, retry_locked};

/// A change that a client has made on its own, maybe while it was offline.
#[derive(Debug, Deserialize, Validate)]
pub struct Mutation {
    /// Names the change, so that it only happens once however often it is sent.
    #[garde(skip)]
    id: Uuid,
    #[serde(flatten)]
    #[garde(dive)]
    operation: Operation,
}

#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(tag = "type", rename_all_fields = "camelCase")]
#[garde(allow_unvalidated)]
pub enum Operation {
    #[serde(rename = "page.create")]
    Create {
        #[garde(dive)]
        page: NewPage,
    },
    #[serde(rename = "page.update")]
    Update {
        page_id: Uuid,
        #[garde(dive)]
        changes: PageChanges,
    },
    #[serde(rename = "page.move")]
    Move {
        page_id: Uuid,
        #[serde(flatten)]
        #[garde(dive)]
        destination: Destination,
    },
    /// Changes what a row has in the properties of its source.
    #[serde(rename = "value.set")]
    SetValues {
        page_id: Uuid,
        #[garde(length(max = 200))]
        values: ValueChanges,
    },
    /// Lets a relation of a row lead to more or fewer rows, and leaves those alone that others have added.
    #[serde(rename = "relation.change")]
    ChangeRelation {
        page_id: Uuid,
        property_id: Uuid,
        #[serde(flatten)]
        #[garde(dive)]
        change: RelationChange,
    },
    #[serde(rename = "view.update")]
    ChangeView {
        view_id: Uuid,
        #[garde(dive)]
        changes: ViewChanges,
    },
    /// What the user has chosen for themselves in a view. `null` goes back to what the view says.
    #[serde(rename = "preference.set")]
    Prefer {
        view_id: Uuid,
        #[garde(dive)]
        preference: Option<ViewPreference>,
    },
    /// `null` takes the page away from the favorites.
    #[serde(rename = "page.favorite")]
    Favorite {
        page_id: Uuid,
        #[garde(inner(custom(is_place)))]
        position: Option<String>,
    },
    #[serde(rename = "page.archive")]
    Archive { page_id: Uuid },
    #[serde(rename = "page.unarchive")]
    Unarchive { page_id: Uuid },
    #[serde(rename = "page.trash")]
    Trash { page_id: Uuid },
    #[serde(rename = "page.restore")]
    Restore { page_id: Uuid },
}

/// What became of a mutation. Sending it again gets the same answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Outcome {
    Applied,
    /// The others of the same request are applied nevertheless.
    Rejected {
        error: Value,
    },
}

/// What became of all mutations of a request.
#[derive(Debug, Serialize)]
pub struct Outcomes {
    /// The number of the last change in the space.
    seq: u64,
    results: Vec<NamedOutcome>,
}

#[derive(Debug, Serialize)]
struct NamedOutcome {
    id: Uuid,
    #[serde(flatten)]
    outcome: Outcome,
}

impl Mutation {
    pub fn operation(&self) -> &Operation {
        &self.operation
    }
}

impl Operation {
    /// Whether it takes something away, for which programs need another permission.
    pub fn is_deletion(&self) -> bool {
        matches!(self, Self::Trash { .. })
    }

    async fn carry_out(self, mut editor: Editor<'_>) -> Result<Page> {
        match self {
            Self::Create { page } => editor.create(page).await,
            Self::Update { page_id, changes } => editor.update(page_id, changes).await,
            Self::Move { page_id, destination } => editor.relocate(page_id, destination).await,
            Self::SetValues { page_id, values } => editor.set_values(page_id, values).await,
            Self::ChangeRelation {
                page_id,
                property_id,
                change,
            } => editor.change_relation(page_id, property_id, change).await,
            Self::ChangeView { view_id, changes } => editor.change_view(view_id, changes).await,
            Self::Prefer { view_id, preference } => editor.prefer(view_id, preference).await,
            Self::Favorite { page_id, position } => editor.set_favorite(page_id, position).await,
            Self::Archive { page_id } => editor.archive(page_id, true).await,
            Self::Unarchive { page_id } => editor.archive(page_id, false).await,
            Self::Trash { page_id } => editor.trash(page_id).await,
            Self::Restore { page_id } => editor.restore(page_id).await,
        }
    }
}

/// Tells what the database failed at, which may be worth another try, from what the hub refuses.
pub(super) fn split<T>(outcome: Result<T>) -> sqlx::Result<Result<T>> {
    match outcome {
        Err(AppError::InternalError(source)) => match source.downcast::<sqlx::Error>() {
            // Two users have made up the same name at the same time.
            Ok(error) if is_duplicate(&error) => Ok(Err(AppError::MemoIdTaken)),
            Ok(error) => Err(*error),
            Err(source) => Ok(Err(AppError::InternalError(source))),
        },
        outcome => Ok(outcome),
    }
}

impl Memo {
    /// Changes one page.
    pub async fn change(&self, user_id: &str, operation: Operation) -> Result<Page> {
        self.space(user_id).await?;
        retry_locked(|| self.try_change(user_id, operation.clone())).await?
    }

    async fn try_change(&self, user_id: &str, operation: Operation) -> sqlx::Result<Result<Page>> {
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, user_id).await?;
        let editor = Editor {
            connection: &mut transaction,
            space: &mut space,
            user_id,
        };
        match split(operation.carry_out(editor).await)? {
            Ok(page) => {
                space.save(&mut transaction).await?;
                transaction.commit().await?;
                self.live.changed(user_id, space.seq);
                Ok(Ok(page))
            }
            Err(refusal) => Ok(Err(refusal)),
        }
    }

    /// Carries out mutations one after the other. One that is refused changes nothing and does not keep the others from happening,
    /// because a client that was offline for days would lose all of them otherwise.
    pub async fn mutate(&self, user_id: &str, mutations: &[Mutation]) -> Result<Outcomes> {
        self.space(user_id).await?;
        Ok(retry_locked(|| self.try_mutate(user_id, mutations)).await?)
    }

    async fn try_mutate(&self, user_id: &str, mutations: &[Mutation]) -> sqlx::Result<Outcomes> {
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, user_id).await?;
        let mut results = Vec::with_capacity(mutations.len());
        for mutation in mutations {
            let id = mutation.id.to_string();
            let outcome = if let Some(known) = known_outcome(&mut transaction, user_id, &id).await? {
                known
            } else {
                let outcome = try_one(&mut transaction, &mut space, user_id, mutation.operation.clone()).await?;
                sqlx::query!(
                    "INSERT INTO memo_mutation (user_id, id, response) VALUES (?, ?, ?)",
                    user_id,
                    id,
                    Json(&outcome)
                )
                .execute(&mut *transaction)
                .await?;
                outcome
            };
            results.push(NamedOutcome { id: mutation.id, outcome });
        }
        space.save(&mut transaction).await?;
        transaction.commit().await?;
        self.live.changed(user_id, space.seq);
        Ok(Outcomes { seq: space.seq, results })
    }
}

async fn known_outcome(connection: &mut MySqlConnection, user_id: &str, id: &str) -> sqlx::Result<Option<Outcome>> {
    let known = sqlx::query_scalar!(
        r#"SELECT response AS "response: Json<Outcome>" FROM memo_mutation WHERE user_id = ? AND id = ?"#,
        user_id,
        id
    );
    Ok(known.fetch_optional(connection).await?.map(|Json(outcome)| outcome))
}

/// Carries out one of several mutations, and takes back what it has done if it is refused halfway.
async fn try_one(connection: &mut MySqlConnection, space: &mut Space, user_id: &str, operation: Operation) -> sqlx::Result<Outcome> {
    let mut savepoint = connection.begin().await?;
    let mut changed = space.clone();
    let editor = Editor {
        connection: &mut savepoint,
        space: &mut changed,
        user_id,
    };
    match split(operation.carry_out(editor).await)? {
        Ok(_) => {
            savepoint.commit().await?;
            *space = changed;
            Ok(Outcome::Applied)
        }
        Err(refusal) => {
            savepoint.rollback().await?;
            Ok(Outcome::Rejected { error: refusal.describe() })
        }
    }
}
