//! How the sign-in that the sites share with the hub works together with the accounts of the game.

use axum::response::Response;
use futures_util::{FutureExt, future::BoxFuture};
use serde::Serialize;
use sqlx::MySqlConnection;

use super::{Account, Rbms, account::end_sessions, answer};
use crate::{
    access::Resource,
    error::{AppError, Result},
    site::{AccountApp, Site, SiteApp},
    site_session::{SignedIn, Visitor},
    user_cleanup::{AfterDeletion, UserCleanup},
};

/// Where users of the hub link a game account or create one.
const CONNECT_PAGE: &str = "/connect";

/// Whoever is signed in, with the names that better-auth gave everything.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUser {
    /// The user of the hub, or the game account of somebody who signed in with its password.
    id: String,
    name: String,
    email: Option<String>,
    image: Option<String>,
    role: &'static str,
    /// Missing as long as a user of the hub has no game account.
    login_id: Option<String>,
}

impl SiteApp for Rbms {
    const SITE: Site = Site::Rbms;
    type Shown = SessionUser;

    async fn show(&self, signed_in: &SignedIn) -> Result<Option<SessionUser>> {
        let Some(account) = self.account_of(signed_in).await? else {
            return Ok(None);
        };
        let role = signed_in.role_for(Resource::Rbms);
        Ok(match (signed_in, account) {
            (SignedIn::Hub(visitor), account) => Some(SessionUser {
                id: visitor.user.id.clone(),
                name: visitor.user.name.clone(),
                email: Some(visitor.user.email.clone()),
                image: visitor.user.image.clone(),
                role,
                login_id: account.map(|account| account.login_id),
            }),
            (SignedIn::Account(_), Some(account)) => Some(SessionUser {
                email: self.accounts.email(&account.id).await?,
                id: account.id,
                name: account.name,
                image: None,
                role,
                login_id: Some(account.login_id),
            }),
            (SignedIn::Account(_), None) => None,
        })
    }

    async fn welcome(&self, visitor: &Visitor) -> Result<Option<&'static str>> {
        let account = self.accounts.of_user(&visitor.user.id).await?;
        Ok(account.is_none().then_some(CONNECT_PAGE))
    }

    fn answer(error: AppError) -> Response {
        answer(error)
    }
}

impl AccountApp for Rbms {
    /// Users of the hub are signed in before they have a game account, so that they can link one.
    type Account = Option<Account>;

    async fn account_of(&self, signed_in: &SignedIn) -> Result<Option<Option<Account>>> {
        Ok(match signed_in {
            SignedIn::Hub(visitor) => Some(self.accounts.of_user(&visitor.user.id).await?),
            SignedIn::Account(session) => self.accounts.of_session(session).await?.map(Some),
        })
    }
}

impl UserCleanup for Rbms {
    /// The game goes on without the user, but whoever signed in to the pages with the password has to do it again.
    fn clean_up<'a>(
        &'a self,
        transaction: &'a mut MySqlConnection,
        user_id: &'a str,
    ) -> BoxFuture<'a, sqlx::Result<Option<AfterDeletion>>> {
        async move {
            let account_id = sqlx::query_scalar!("SELECT id FROM rbms_account WHERE user_id = ? FOR UPDATE", user_id);
            if let Some(account_id) = account_id.fetch_optional(&mut *transaction).await? {
                end_sessions(transaction, &account_id).await?;
            }
            Ok(None)
        }
        .boxed()
    }
}
