use std::collections::HashSet;

use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Acquire, MySql, MySqlConnection, Transaction, types::Json};
use uuid::Uuid;

use super::{
    Memo,
    access::{Opened, Role},
    page::{NewPage, Page, PageChanges, PageKind, is_place},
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
        changes: Box<ViewChanges>,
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

    /// Everything that it names: pages, sources and views.
    fn names(&self) -> Vec<Uuid> {
        match self {
            Self::Create { page } => page.parent_id.value().copied().into_iter().chain(page.source_id).collect(),
            Self::Move { page_id, destination } => [*page_id]
                .into_iter()
                .chain(destination.parent_id())
                .chain(destination.source_id())
                .collect(),
            Self::Update { page_id, .. }
            | Self::SetValues { page_id, .. }
            | Self::ChangeRelation { page_id, .. }
            | Self::Favorite { page_id, .. }
            | Self::Archive { page_id }
            | Self::Unarchive { page_id }
            | Self::Trash { page_id }
            | Self::Restore { page_id } => vec![*page_id],
            Self::ChangeView { view_id, .. } | Self::Prefer { view_id, .. } => vec![*view_id],
        }
    }

    async fn carry_out(self, editor: &mut Editor<'_>) -> Result<Page> {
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
            Self::ChangeView { view_id, changes } => editor.change_view(view_id, *changes).await,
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

/// A change in one space that has begun. Without [`Self::finish`] nothing has happened.
pub(super) struct Edit<'a> {
    memo: &'a Memo,
    user_id: &'a str,
    transaction: Transaction<'static, MySql>,
    space: Space,
}

impl Edit<'_> {
    pub fn editor(&mut self) -> Editor<'_> {
        Editor {
            connection: &mut self.transaction,
            space: &mut self.space,
            user_id: self.user_id,
        }
    }

    /// Keeps what was done and tells the devices, unless it was refused.
    pub async fn finish<T>(mut self, outcome: Result<T>) -> sqlx::Result<Result<T>> {
        let outcome = split(outcome)?;
        if outcome.is_ok() {
            self.space.save(&mut self.transaction).await?;
            self.transaction.commit().await?;
            self.memo.tell(&self.space);
        }
        Ok(outcome)
    }
}

impl Memo {
    /// Changes one page.
    pub async fn change(&self, user_id: &str, operation: Operation) -> Result<Page> {
        self.space(user_id).await?;
        let owner_id = self.owner_for(user_id, &operation).await?;
        let page = retry_locked(async || {
            let mut edit = self.begin_edit(user_id, &owner_id).await?;
            let page = operation.clone().carry_out(&mut edit.editor()).await;
            edit.finish(page).await
        })
        .await??;
        if owner_id == user_id {
            return Ok(page);
        }
        // Whoever makes up the name of a page that is there already gets to see it only if they may.
        let (page, _) = self.open_page(user_id, &page.id, Role::Viewer).await?;
        Ok(page)
    }

    /// Finds the user in whose space something happens, if whoever asks for it may do that there.
    pub(super) async fn owner_for(&self, user_id: &str, operation: &Operation) -> Result<String> {
        let own = || Ok(user_id.to_owned());
        let (page_id, needed) = match operation {
            Operation::Create { page } => {
                let database_id = match page.source_id {
                    Some(source_id) => self.home_of(source_id).await?,
                    None => None,
                };
                let Some(parent_id) = database_id.or_else(|| page.parent_id.value().map(Uuid::to_string)) else {
                    return own();
                };
                let parent = self.open(user_id, &parent_id, Role::Viewer).await?;
                parent.refuse_to_take_pages()?;
                // It would show more of the space than its owner has shared.
                if page.kind == PageKind::SmartFolder && !parent.is_own() {
                    return Err(AppError::MemoNotAllowed);
                }
                return Ok(parent.space.user_id);
            }
            Operation::Update { page_id, .. }
            | Operation::Move { page_id, .. }
            | Operation::SetValues { page_id, .. }
            | Operation::ChangeRelation { page_id, .. }
            | Operation::Archive { page_id }
            | Operation::Unarchive { page_id }
            | Operation::Trash { page_id }
            | Operation::Restore { page_id } => (page_id.to_string(), Role::Editor),
            Operation::Favorite { page_id, .. } => (page_id.to_string(), Role::Viewer),
            Operation::ChangeView { view_id, .. } => return Ok(self.home(user_id, *view_id, Role::Editor).await?.user_id),
            Operation::Prefer { view_id, .. } => return Ok(self.home(user_id, *view_id, Role::Viewer).await?.user_id),
        };
        let opened = self.open(user_id, &page_id, needed).await?;
        if let Operation::Move { destination, .. } = operation {
            self.check_destination(user_id, &opened, destination).await?;
        }
        let leaves_place = matches!(
            operation,
            Operation::Move { .. }
                | Operation::Archive { .. }
                | Operation::Unarchive { .. }
                | Operation::Trash { .. }
                | Operation::Restore { .. }
        );
        if leaves_place && !opened.is_own() {
            // Whoever was only let into this page takes it away from themselves instead.
            let parent_id = opened.parent_id.as_deref().ok_or(AppError::MemoNotAllowed)?;
            let parent = self.open(user_id, parent_id, Role::Viewer).await.map_err(|error| match error {
                AppError::MemoPageNotFound => AppError::MemoNotAllowed,
                error => error,
            })?;
            parent.refuse_to_take_pages()?;
        }
        Ok(opened.space.user_id)
    }

    /// Pages stay in the space that they are in.
    async fn check_destination(&self, user_id: &str, page: &Opened, destination: &Destination) -> Result<()> {
        let database_id = match destination.source_id() {
            Some(source_id) => self.home_of(source_id).await?,
            None => None,
        };
        let Some(parent_id) = database_id.or_else(|| destination.parent_id().map(|id| id.to_string())) else {
            return if page.is_own() || !destination.is_to_top() {
                Ok(())
            } else {
                Err(AppError::MemoNotAllowed)
            };
        };
        let parent = self.open(user_id, &parent_id, Role::Viewer).await?;
        if parent.space.id == page.space.id {
            parent.refuse_to_take_pages()
        } else {
            Err(AppError::MemoOtherSpace)
        }
    }

    /// Begins a change in the space of its owner. [`retry_locked`] has to be around all of it, because another one may be in its way.
    pub(super) async fn begin_edit<'a>(&'a self, user_id: &'a str, owner_id: &str) -> sqlx::Result<Edit<'a>> {
        let mut transaction = self.database.begin().await?;
        let space = Space::lock(&mut transaction, owner_id).await?;
        Ok(Edit {
            memo: self,
            user_id,
            transaction,
            space,
        })
    }

    /// Carries out mutations one after the other. One that is refused changes nothing and does not keep the others from happening,
    /// because a client that was offline for days would lose all of them otherwise.
    pub async fn mutate(&self, user_id: &str, mutations: &[Mutation]) -> Result<Outcomes> {
        self.space(user_id).await?;
        let foreign = self.foreign_among(user_id, mutations).await?;
        let is_foreign = |mutation: &Mutation| mutation.operation.names().iter().any(|id| foreign.contains(id));
        let mut results = Vec::with_capacity(mutations.len());
        // What happens in the space of the user itself stays together. Mostly that is everything.
        for run in mutations.chunk_by(|one, next| !is_foreign(one) && !is_foreign(next)) {
            let owner_id = if is_foreign(&run[0]) {
                match self.owner_for(user_id, &run[0].operation).await {
                    Ok(owner_id) => owner_id,
                    Err(refusal) if refusal.is_lasting() => {
                        results.push(NamedOutcome {
                            id: run[0].id,
                            outcome: Outcome::Rejected { error: refusal.describe() },
                        });
                        continue;
                    }
                    Err(error) => return Err(error),
                }
            } else {
                user_id.to_owned()
            };
            results.extend(retry_locked(|| self.try_mutate(user_id, &owner_id, run)).await?);
        }
        Ok(Outcomes {
            seq: self.space(user_id).await?.seq,
            results,
        })
    }

    /// Finds what the mutations name that is in the space of somebody else, or gets there through one of them.
    async fn foreign_among(&self, user_id: &str, mutations: &[Mutation]) -> sqlx::Result<HashSet<Uuid>> {
        let named: HashSet<_> = mutations.iter().flat_map(|mutation| mutation.operation.names()).collect();
        let foreign = sqlx::query_scalar!(
            r#"WITH named AS (SELECT id FROM JSON_TABLE(?, '$[*]' COLUMNS (id varchar(36) PATH '$')) AS named)
               SELECT home.id AS "id!" FROM (
                   SELECT page.id, page.id AS page_id FROM named JOIN memo_page AS page ON page.id = named.id
                   UNION ALL SELECT source.id, source.database_id FROM named JOIN memo_source AS source ON source.id = named.id
                   UNION ALL SELECT view.id, view.page_id FROM named JOIN memo_view AS view ON view.id = named.id
               ) AS home JOIN memo_page ON memo_page.id = home.page_id JOIN memo_space ON memo_space.id = memo_page.space_id
               WHERE memo_space.user_id <> ?"#,
            Json(&named),
            user_id
        );
        let foreign = foreign.fetch_all(&self.database).await?;
        let mut foreign: HashSet<_> = foreign.iter().filter_map(|id| Uuid::parse_str(id).ok()).collect();
        for mutation in mutations {
            if let Operation::Create { page } = &mutation.operation
                && mutation.operation.names().iter().any(|id| foreign.contains(id))
            {
                foreign.insert(page.id);
            }
        }
        Ok(foreign)
    }

    async fn try_mutate(&self, user_id: &str, owner_id: &str, mutations: &[Mutation]) -> sqlx::Result<Vec<NamedOutcome>> {
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, owner_id).await?;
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
        self.tell(&space);
        Ok(results)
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
    let mut editor = Editor {
        connection: &mut savepoint,
        space: &mut changed,
        user_id,
    };
    match split(operation.carry_out(&mut editor).await)? {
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
