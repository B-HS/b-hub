//! How the sign-in that the sites share with the hub works together with the accounts of this one.

use axum::response::{IntoResponse, Response};
use futures_util::{FutureExt, future::BoxFuture};
use serde::Serialize;
use sqlx::MySqlConnection;

use super::{
    Account, Iidx,
    account::{delete_files, release},
    answer,
    error::IidxError,
};
use crate::{
    access::Resource,
    error::{AppError, Result},
    site::{AccountApp, Refusal, Site, SiteApp},
    site_session::{SignedIn, Visitor},
    time::Timestamp,
    user_cleanup::{AfterDeletion, UserCleanup},
};

/// Where users of the hub link an account or create one.
const CONNECT_PAGE: &str = "/connect";
const FILE_CLEANUP: &str = "iidx files";

/// Whoever is signed in, as the client of better-auth on the pages expects it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUser {
    name: String,
    email: Option<String>,
    email_verified: bool,
    /// No page shows it. Pictures belong to the profile.
    image: Option<String>,
    created_at: Timestamp,
    updated_at: Timestamp,
    role: &'static str,
    /// The account, never the user of the hub. The pages and the browser extension store it.
    id: String,
}

impl SessionUser {
    pub fn new(account: Account, signed_in: Option<&SignedIn>) -> Self {
        let (email, email_verified) = match signed_in {
            Some(SignedIn::Hub(visitor)) => (Some(visitor.user.email.clone()), visitor.user.email_verified),
            Some(SignedIn::Account(_)) | None => (account.email, false),
        };
        Self {
            name: account.name,
            email,
            email_verified,
            image: None,
            created_at: account.created_at,
            updated_at: account.updated_at,
            role: signed_in.map_or("user", |signed_in| signed_in.role_for(Resource::Iidx)),
            id: account.id,
        }
    }
}

impl SiteApp for Iidx {
    const SITE: Site = Site::Iidx;
    type Shown = SessionUser;

    /// Users of the hub without an account look like nobody, because everything on the pages belongs to an account.
    async fn show(&self, signed_in: &SignedIn) -> Result<Option<SessionUser>> {
        let account = self.account_of(signed_in).await?.flatten();
        Ok(account.map(|account| SessionUser::new(account, Some(signed_in))))
    }

    async fn welcome(&self, visitor: &Visitor) -> Result<Option<&'static str>> {
        let account = self.accounts.of_user(&visitor.user.id).await?;
        Ok(account.is_none().then_some(CONNECT_PAGE))
    }

    /// Only answers for what finds out who is signed in, so a failed server means that nobody could.
    fn answer(error: AppError) -> Response {
        match error {
            AppError::InternalError(cause) => IidxError::AuthUnavailable(cause).into_response(),
            error => answer(error),
        }
    }

    fn refuse(refusal: Refusal) -> Response {
        let error = match refusal {
            Refusal::ForeignOrigin => IidxError::OriginNotAllowed,
            Refusal::SignedOut => IidxError::AuthRequired,
            Refusal::Impersonating => IidxError::Impersonating,
        };
        error.into_response()
    }
}

impl AccountApp for Iidx {
    /// Users of the hub are signed in before they have an account, so that they can link one.
    type Account = Option<Account>;

    async fn account_of(&self, signed_in: &SignedIn) -> Result<Option<Option<Account>>> {
        Ok(match signed_in {
            SignedIn::Hub(visitor) => Some(self.accounts.of_user(&visitor.user.id).await?),
            SignedIn::Account(session) => self.accounts.of_session(session).await?.map(Some),
        })
    }
}

impl UserCleanup for Iidx {
    /// An account that has a password stays without the user. Nobody could sign in to any other, so it goes along with its files.
    fn clean_up<'a>(
        &'a self,
        transaction: &'a mut MySqlConnection,
        user_id: &'a str,
    ) -> BoxFuture<'a, sqlx::Result<Option<AfterDeletion>>> {
        async move {
            let keys = release(transaction, user_id).await?;
            if keys.is_empty() {
                return Ok(None);
            }
            let app = self.clone();
            Ok(Some(Box::new(move || app.delete_files_later(keys)) as AfterDeletion))
        }
        .boxed()
    }
}

impl Iidx {
    fn delete_files_later(self, keys: Vec<String>) {
        let background = self.services.background.clone();
        background.spawn(FILE_CLEANUP, async move {
            delete_files(&self.services.database, &self.storage, "", keys).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::{
        iidx::testing::{AVATAR, FakeStorage, IidxServer, OWN_PICTURE, OWNER, PASSWORD, Request, belongings, fill},
        user_cleanup::finish,
    };

    /// Deletes the user of the hub whose account is `OWNER`, as an administrator does.
    async fn delete_user(server: &IidxServer) {
        let mut transaction = server.database().begin().await.unwrap();
        let cleanups = &server.server.state.user_cleanups;
        let left = cleanups.run(&mut transaction, "compare-user-normal").await.unwrap();
        let deleted = sqlx::query!("DELETE FROM user WHERE id = 'compare-user-normal'");
        deleted.execute(&mut *transaction).await.unwrap();
        transaction.commit().await.unwrap();
        finish(left);
        server.server.settle().await;
    }

    async fn status_of_sign_in(server: &IidxServer) -> u16 {
        let credentials = json!({ "email": "owner@example.test", "password": PASSWORD });
        let request = Request::post("/auth/sign-in/email").on_page().json(credentials);
        server.send(&request).await.status
    }

    #[tokio::test]
    async fn an_account_with_a_password_outlives_its_user() {
        let storage = FakeStorage::default();
        let server = IidxServer::start_with("iidx_cleanup_kept", Some(storage.start().await)).await;
        fill(server.database(), OWNER).await;
        let before = belongings(server.database(), OWNER).await;
        let page = server.sign_in(OWNER).await;
        delete_user(&server).await;
        assert_eq!(server.who(&page).await, None);
        assert_eq!(status_of_sign_in(&server).await, 200);
        assert_eq!(belongings(server.database(), OWNER).await, before);
        assert_eq!(storage.deleted(), Vec::<String>::new());
        let row = sqlx::query!("SELECT user_id, linked_at FROM iidx_account WHERE id = ?", OWNER);
        let row = row.fetch_one(server.database()).await.unwrap();
        assert_eq!((row.user_id, row.linked_at), (None, None));
        server.stop().await;
    }

    #[tokio::test]
    async fn deleting_a_banned_user_does_not_let_them_back_in() {
        let server = IidxServer::start("iidx_cleanup_banned").await;
        server.run("UPDATE user SET banned = 1 WHERE id = 'compare-user-normal'").await;
        assert_eq!(status_of_sign_in(&server).await, 403);
        delete_user(&server).await;
        assert_eq!(status_of_sign_in(&server).await, 401);
        server.stop().await;
    }

    #[tokio::test]
    async fn an_account_that_nobody_can_reach_goes_with_its_user() {
        let storage = FakeStorage::default();
        let server = IidxServer::start_with("iidx_cleanup_deleted", Some(storage.start().await)).await;
        server
            .run("UPDATE iidx_account SET password = NULL WHERE user_id = 'compare-user-normal'")
            .await;
        fill(server.database(), OWNER).await;
        delete_user(&server).await;
        // The post of somebody else no longer counts the comment that is gone.
        assert_eq!(belongings(server.database(), OWNER).await, (0, 2));
        assert_eq!(storage.deleted(), [AVATAR, OWN_PICTURE]);
        server.stop().await;
    }
}
