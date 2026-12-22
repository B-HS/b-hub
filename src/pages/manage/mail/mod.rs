mod accounts;
mod messages;
mod sync;

use axum::Router;
use maud::{Html, html};

use crate::{AppState, mail::MailAccount};

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(accounts::router())
        .merge(messages::router())
        .merge(sync::router())
}

/// Lets users choose one of their accounts.
fn account_choice(id: &str, accounts: &[MailAccount]) -> Html {
    html! {
        div.field {
            label for=(id) { "Account" }
            select.select id=(id) name="accountId" required {
                @for account in accounts { option value=(account.id) { (account.email) } }
            }
        }
    }
}
