use axum::{
    Router,
    extract::State,
    response::Response,
    routing::{get, post},
};
use maud::{Html, html};

use super::account_choice;
use crate::{
    AppState,
    error::{AppError, Result},
    mail::Mail,
    pages::{
        input::Input,
        page::{Form, Heading, ManagePage, Problem, finish},
    },
};

const SYNC: &str = "/manage/mail/sync";
const DEFAULT_BATCH_SIZE: i32 = 100;
const MIN_BATCH_SIZE: i32 = 10;
const MAX_BATCH_SIZE: i32 = 500;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/mail/sync", get(show).post(synchronize))
        .route("/mail/sync/historical", post(synchronize_history))
}

fn folder_field(id: &str) -> Html {
    html! {
        div.field {
            label for=(id) { "Folder ID (선택)" }
            input.input id=(id) type="number" name="folderId";
        }
    }
}

async fn show(ManagePage(page): ManagePage, State(mail): State<Mail>) -> Result<Response> {
    let chosen = page.filters.id("accountId");
    let status = async {
        match chosen {
            Some(id) => match mail.sync_status(id, &page.user.id).await {
                Ok(status) => Ok(Some(status)),
                Err(AppError::MailAccountNotFound) => Ok(None),
                Err(error) => Err(error),
            },
            None => Ok(None),
        }
    };
    let accounts = async { mail.accounts(&page.user.id).await.map_err(AppError::from) };
    let (accounts, status) = tokio::try_join!(accounts, status)?;
    let status = status.map(|status| serde_json::to_string_pretty(&status)).transpose();
    let status = status.expect("everything in a status can be written as JSON");
    let content = html! {
        div.card {
            h2.card-title { "동기화 상태 조회" }
            form.form-inline method="get" action=(SYNC) {
                div.field {
                    label for="status-account" { "Account" }
                    select #status-account.select name="accountId" {
                        option value="" { "선택" }
                        @for account in &accounts {
                            option value=(account.id) selected[chosen == Some(account.id)] { (account.email) }
                        }
                    }
                }
                button.btn.outline type="submit" { "조회" }
            }
            @if let Some(status) = status { pre.mono.prewrap.mt-sm { (status) } }
        }
        div.card {
            h3.card-title-sm { "Incremental 동기화" }
            form.form-inline method="post" action=(SYNC) {
                (page.csrf_field())
                (account_choice("sync-account", &accounts))
                (folder_field("sync-folder"))
                button.btn type="submit" { "동기화" }
            }
        }
        div.card {
            h3.card-title-sm { "Historical 배치 동기화" }
            form.form-inline method="post" action={ (SYNC) "/historical" } {
                (page.csrf_field())
                (account_choice("hist-account", &accounts))
                (folder_field("hist-folder"))
                div.field {
                    label for="hist-batch" { "Batch size" }
                    input #hist-batch.input type="number" name="batchSize" value=(DEFAULT_BATCH_SIZE) min=(MIN_BATCH_SIZE) max=(MAX_BATCH_SIZE);
                }
                div.field {
                    label for="hist-cursor" { "Cursor (선택)" }
                    input #hist-cursor.input name="cursor" maxlength="500";
                }
                button.btn type="submit" { "배치 실행" }
            }
        }
    };
    Ok(page.show(
        &Heading {
            title: "Mail Sync",
            subtitle: "메일 동기화",
            path: SYNC,
            ..Heading::default()
        },
        &content,
    ))
}

/// What both kinds of synchronization need to know.
fn chosen_folder(form: &Form) -> Input {
    Input::default()
        .with_some("accountId", form.id("accountId"))
        .with_some("folderId", form.id("folderId"))
}

async fn synchronize(ManagePage(page): ManagePage, State(mail): State<Mail>, form: Form) -> Response {
    let outcome = match chosen_folder(&form).check() {
        Ok(request) => mail.synchronize(page.user.id, request).await.map(drop).map_err(Problem::from),
        Err(problem) => Err(problem),
    };
    finish(SYNC, outcome)
}

async fn synchronize_history(ManagePage(page): ManagePage, State(mail): State<Mail>, form: Form) -> Response {
    let batch_size = form
        .id("batchSize")
        .unwrap_or(DEFAULT_BATCH_SIZE)
        .clamp(MIN_BATCH_SIZE, MAX_BATCH_SIZE);
    let request = chosen_folder(&form)
        .with("batchSize", batch_size)
        .with("cursor", form.text("cursor"))
        .check();
    let outcome = match request {
        Ok(request) => mail
            .synchronize_history(page.user.id, request)
            .await
            .map(drop)
            .map_err(Problem::from),
        Err(problem) => Err(problem),
    };
    finish(SYNC, outcome)
}
