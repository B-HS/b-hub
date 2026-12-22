use axum::{
    Router,
    extract::State,
    response::Response,
    routing::{get, post},
};
use maud::{Html, html};
use serde_json::json;

use crate::{
    AppState,
    error::Result,
    extract::Id,
    mail::Mail,
    pages::{
        format::{or_dash, time},
        input::Input,
        manage::{account_form, delete_button},
        page::{Action, Form, Heading, ManagePage, Problem, finish},
        widgets::{Tone, badge, cell, column, switch, table},
    },
};

const ACCOUNTS: &str = "/manage/mail/accounts";
const PROVIDERS: [&str; 4] = ["gmail", "naver", "daum", "imap"];

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/mail/accounts", get(accounts).post(create))
        .route("/mail/accounts/{id}/update", post(update))
        .route("/mail/accounts/{id}/test", post(test))
        .route("/mail/accounts/{id}/delete", post(delete))
}

/// The fields for one of the two servers of an account.
fn server_fields(protocol: &str, host_hint: &str, port_hint: &str) -> Html {
    let name = protocol.to_lowercase();
    html! {
        div.hstack.wrap {
            div.field.field-grow {
                label for={ "mail-" (name) "-host" } { (protocol) " host" }
                input.input.input-block id={ "mail-" (name) "-host" } name={ (name) "Host" } placeholder=(host_hint);
            }
            div.field {
                label for={ "mail-" (name) "-port" } { (protocol) " port" }
                input.input id={ "mail-" (name) "-port" } type="number" name={ (name) "Port" } placeholder=(port_hint);
            }
            div.field {
                label.checkbox-row for={ "mail-" (name) "-tls" } {
                    input id={ "mail-" (name) "-tls" } type="checkbox" name={ (name) "Tls" } value="true" checked;
                    (protocol) " TLS"
                }
            }
        }
    }
}

async fn accounts(ManagePage(page): ManagePage, State(mail): State<Mail>) -> Result<Response> {
    let accounts = mail.accounts(&page.user.id).await?;
    let content = html! {
        div.card {
            h2.card-title { "Gmail 연결 (OAuth)" }
            p.text-muted { "Google 계정으로 로그인해 메일 권한을 연결합니다." }
            a.btn href="/api/mail/accounts/connect/google" { "Gmail 연결" }
        }
        div.card {
            h3.card-title-sm { "직접 연결 (IMAP/SMTP)" }
            form.form-stack method="post" action=(ACCOUNTS) {
                (page.csrf_field())
                div.hstack.wrap {
                    div.field {
                        label for="mail-provider" { "Provider" }
                        select #mail-provider.select name="provider" {
                            @for provider in PROVIDERS { option value=(provider) { (provider) } }
                        }
                    }
                    div.field.field-grow {
                        label for="mail-email" { "Email" }
                        input #mail-email.input.input-block type="email" name="email" required placeholder="user@example.com";
                    }
                    div.field.field-grow {
                        label for="mail-display" { "Display name (선택)" }
                        input #mail-display.input.input-block name="displayName" maxlength="100";
                    }
                }
                div.hstack.wrap {
                    div.field.field-grow {
                        label for="mail-username" { "Username (선택)" }
                        input #mail-username.input.input-block name="username" autocomplete="off";
                    }
                    div.field.field-grow {
                        label for="mail-password" { "Password / App password" }
                        input #mail-password.input.input-block type="password" name="password" autocomplete="off";
                    }
                }
                (server_fields("IMAP", "imap.example.com", "993"))
                (server_fields("SMTP", "smtp.example.com", "465"))
                div { button.btn type="submit" { "연결" } }
            }
        }
        (table(
            &[
                column("Provider"),
                column("Email"),
                column("Name"),
                column("Active"),
                column("Last sync").class("nowrap"),
                column("Status"),
                column("수정"),
                column(""),
            ],
            accounts.iter().map(|account| [
                badge(Tone::Secondary, &account.provider),
                cell(&account.email),
                or_dash(account.display_name.as_ref()),
                switch(account.is_active, "ON", "OFF"),
                cell(time(account.last_sync_at)),
                or_dash(account.last_sync_status.as_ref()),
                account_form(&page, ACCOUNTS, account.id, account.display_name.as_deref(), account.is_active),
                html! {
                    div.row-actions {
                        (page.action(&Action {
                            path: format!("{ACCOUNTS}/{}/test", account.id),
                            label: "연결 테스트",
                            is_quiet: true,
                            return_to: Some(ACCOUNTS),
                            ..Action::default()
                        }))
                        (delete_button(&page, ACCOUNTS, account.id, "삭제"))
                    }
                },
            ]),
            "연결된 계정이 없습니다.",
        ))
    };
    Ok(page.show(
        &Heading {
            title: "Mail Accounts",
            subtitle: "메일 계정 연결·관리",
            path: ACCOUNTS,
            ..Heading::default()
        },
        &content,
    ))
}

async fn create(ManagePage(page): ManagePage, State(mail): State<Mail>, form: Form) -> Response {
    let credentials = form
        .raw("password")
        .filter(|password| !password.trim().is_empty())
        .map(|password| json!({ "username": form.text("username"), "password": password }));
    let account = Input::default()
        .with("provider", form.text("provider"))
        .with("email", form.text("email"))
        .with("displayName", form.text("displayName"))
        .with("credentials", credentials)
        .with("imapHost", form.text("imapHost"))
        .with_number("imapPort", form.text("imapPort"))
        .with("imapTls", form.is_checked("imapTls"))
        .with("smtpHost", form.text("smtpHost"))
        .with_number("smtpPort", form.text("smtpPort"))
        .with("smtpTls", form.is_checked("smtpTls"))
        .check();
    let outcome = match account {
        Ok(account) => mail.create_account(&page.user.id, account).await.map(drop).map_err(Problem::from),
        Err(problem) => Err(problem),
    };
    finish(ACCOUNTS, outcome)
}

async fn update(ManagePage(page): ManagePage, State(mail): State<Mail>, Id(id): Id, form: Form) -> Response {
    let changes = Input::default()
        .with_some("displayName", form.text("displayName"))
        .with("isActive", form.is_checked("isActive"))
        .check();
    let outcome = match changes {
        Ok(changes) => mail.change_account(id, &page.user.id, changes).await.map_err(Problem::from),
        Err(problem) => Err(problem),
    };
    finish(ACCOUNTS, outcome)
}

async fn test(ManagePage(page): ManagePage, State(mail): State<Mail>, Id(id): Id, _: Form) -> Response {
    let outcome = match mail.test_account(id, &page.user.id).await {
        Ok(result) if result.success => Ok(()),
        Ok(_) => Err(Problem::ConnectionFailed),
        Err(error) => Err(error.into()),
    };
    finish(ACCOUNTS, outcome)
}

async fn delete(ManagePage(page): ManagePage, State(mail): State<Mail>, Id(id): Id, _: Form) -> Response {
    finish(ACCOUNTS, mail.delete_account(id, &page.user.id).await.map_err(Problem::from))
}
