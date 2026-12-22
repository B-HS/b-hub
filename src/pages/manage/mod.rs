mod ai;
mod calendar;
mod credentials;
mod drive;
mod mail;
mod overview;
mod resumes;
mod spotify;

use axum::Router;
use maud::{Html, html};

use super::page::{Action, Page};
use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .merge(overview::router())
        .merge(ai::router())
        .merge(credentials::router())
        .merge(mail::router())
        .merge(calendar::router())
        .merge(drive::router())
        .merge(resumes::router())
        .merge(spotify::router())
}

/// A button that deletes something after asking.
fn delete_button(page: &Page, path: &str, id: impl std::fmt::Display, label: &str) -> Html {
    page.action(&Action {
        path: format!("{path}/{id}/delete"),
        label,
        is_destructive: true,
        return_to: Some(path),
        ..Action::default()
    })
}

/// A checkbox that is sent as `true`.
fn checkbox(name: &str, label: &str, is_checked: bool) -> Html {
    html! {
        label.checkbox-row {
            input type="checkbox" name=(name) value="true" checked[is_checked];
            (label)
        }
    }
}

/// Changes how an account is called and whether it is in use.
fn account_form(page: &Page, path: &str, id: i32, display_name: Option<&str>, is_active: bool) -> Html {
    html! {
        form.form-inline method="post" action={ (path) "/" (id) "/update" } {
            (page.csrf_field())
            input.input name="displayName" value=(display_name.unwrap_or_default()) placeholder="이름";
            (checkbox("isActive", "활성", is_active))
            button.btn.sm.outline type="submit" { "저장" }
        }
    }
}
