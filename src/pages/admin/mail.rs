use axum::{
    Router,
    extract::State,
    response::Response,
    routing::{get, post},
};
use maud::{Html, html};
use sqlx::{FromRow, MySqlPool, types::Json};

use crate::{
    AppState,
    access::{action, resource},
    error::Result,
    extract::Id,
    mail::{EmailAddress, Mail},
    pages::{
        admin::identity::user_link,
        format::{bytes, mono, or_dash, shortened, time},
        listing::Listing,
        page::{Action, AdminPage, Form, Heading, Problem, finish},
        widgets::{Field, NO_DATA, Tone, badge, cell, column, filter_bar, outcome, pagination, switch, table},
    },
    storage::Storage,
    time::Timestamp,
};

const ACCOUNTS: &str = "/admin/mail/accounts";
const LOGS: &str = "/admin/mail/sync-logs";
const SESSIONS: &str = "/admin/mail/sync-sessions";
const MESSAGES: &str = "/admin/mail/messages";
const UPLOADS: &str = "/admin/mail/uploads";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/mail/accounts", get(accounts))
        .route("/mail/accounts/{id}/toggle", post(toggle_account))
        .route("/mail/accounts/{id}/sync", post(synchronize))
        .route("/mail/sync-logs", get(logs))
        .route("/mail/sync-sessions", get(sessions))
        .route("/mail/messages", get(messages))
        .route("/mail/uploads", get(uploads))
        .route("/mail/uploads/{id}/delete", post(delete_upload))
}

#[derive(FromRow)]
struct AccountRow {
    id: i32,
    user_id: String,
    user_email: String,
    provider: String,
    email: String,
    is_active: bool,
    last_sync_at: Option<Timestamp>,
    last_sync_status: Option<String>,
    created_at: Timestamp,
}

async fn accounts(AdminPage(page, ..): AdminPage<resource::Mail, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(20, 100);
    let listing = Listing {
        columns: "mail_accounts.id, mail_accounts.user_id, user.email AS user_email, mail_accounts.provider, mail_accounts.email, \
                  mail_accounts.is_active, mail_accounts.last_sync_at, mail_accounts.last_sync_status, mail_accounts.created_at",
        from: "mail_accounts JOIN user ON user.id = mail_accounts.user_id",
        order: "mail_accounts.created_at DESC",
    };
    let (accounts, total): (Vec<AccountRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.contains(&["user.email", "mail_accounts.email"], filters.text("q"));
        })
        .await?;
    let action = |id: i32, name: &str, label| {
        page.action(&Action {
            path: format!("{ACCOUNTS}/{id}/{name}"),
            label,
            return_to: Some(ACCOUNTS),
            ..Action::default()
        })
    };
    let content = html! {
        (filter_bar(ACCOUNTS, filters, &[Field::Text { name: "q", label: "검색 (email)", hint: "" }, Field::Size(paging)]))
        (table(
            &[
                column("User"),
                column("Provider"),
                column("Email"),
                column("Active"),
                column("Last sync").class("nowrap"),
                column("Status"),
                column("Connected").class("nowrap"),
                column(""),
            ],
            accounts.iter().map(|account| [
                user_link(&account.user_id, &account.user_email),
                badge(Tone::Secondary, &account.provider),
                cell(&account.email),
                switch(account.is_active, "active", "off"),
                cell(time(account.last_sync_at)),
                or_dash(account.last_sync_status.as_ref()),
                cell(time(account.created_at)),
                html! {
                    div.row-actions {
                        (action(account.id, "toggle", if account.is_active { "비활성" } else { "활성" }))
                        (action(account.id, "sync", "동기화"))
                    }
                },
            ]),
            NO_DATA,
        ))
        (pagination(ACCOUNTS, filters, &["q"], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Mail Accounts",
            subtitle: "연결된 메일 계정",
            path: ACCOUNTS,
            ..Heading::default()
        },
        &content,
    ))
}

async fn toggle_account(
    _: AdminPage<resource::Mail, action::Write>,
    State(database): State<MySqlPool>,
    Id(id): Id,
    _: Form,
) -> Result<Response> {
    sqlx::query!(
        "UPDATE mail_accounts SET is_active = NOT is_active, updated_at = ? WHERE id = ?",
        Timestamp::now(),
        id
    )
    .execute(&database)
    .await?;
    Ok(finish(ACCOUNTS, Ok(())))
}

async fn synchronize(_: AdminPage<resource::Mail, action::Write>, State(mail): State<Mail>, Id(id): Id, _: Form) -> Response {
    let outcome = mail.synchronize_for_owner(id).await.map_err(|error| {
        tracing::warn!(%error, account_id = id, "an administrator could not synchronize a mailbox");
        Problem::Sync
    });
    finish(ACCOUNTS, outcome)
}

#[derive(FromRow)]
struct LogRow {
    account_id: i32,
    sync_type: String,
    status: String,
    messages_added: Option<i32>,
    messages_updated: Option<i32>,
    messages_deleted: Option<i32>,
    duration_ms: Option<i32>,
    error_message: Option<String>,
    created_at: Timestamp,
}

async fn logs(AdminPage(page, ..): AdminPage<resource::Mail, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(30, 200);
    let listing = Listing {
        columns: "account_id, sync_type, status, messages_added, messages_updated, messages_deleted, duration_ms, error_message, created_at",
        from: "mail_sync_logs",
        order: "created_at DESC",
    };
    let (logs, total): (Vec<LogRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.equals("account_id", filters.number("accountId"));
            conditions.equals("status", filters.text("status").map(str::to_owned));
        })
        .await?;
    let count = |count: Option<i32>| cell(count.unwrap_or_default());
    let content = html! {
        (filter_bar(LOGS, filters, &[
            Field::Number { name: "accountId", label: "Account ID" },
            Field::Text { name: "status", label: "Status", hint: "" },
            Field::Size(paging),
        ]))
        (table(
            &[
                column("Time").class("nowrap"),
                column("Account").class("num"),
                column("Type"),
                column("Status"),
                column("Added").class("num"),
                column("Updated").class("num"),
                column("Deleted").class("num"),
                column("ms").class("num"),
                column("Error").class("truncate"),
            ],
            logs.iter().map(|log| [
                cell(time(log.created_at)),
                cell(log.account_id),
                cell(&log.sync_type),
                outcome(&log.status),
                count(log.messages_added),
                count(log.messages_updated),
                count(log.messages_deleted),
                or_dash(log.duration_ms),
                or_dash(log.error_message.as_ref()),
            ]),
            NO_DATA,
        ))
        (pagination(LOGS, filters, &["accountId", "status"], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Mail Sync Logs",
            subtitle: "메일 동기화 결과 로그",
            path: LOGS,
            ..Heading::default()
        },
        &content,
    ))
}

#[derive(FromRow)]
struct SessionRow {
    account_id: i32,
    folder_id: Option<i32>,
    sync_type: String,
    status: String,
    total_estimate: Option<i32>,
    synced_count: Option<i32>,
    started_at: Option<Timestamp>,
    last_batch_at: Option<Timestamp>,
}

async fn sessions(AdminPage(page, ..): AdminPage<resource::Mail, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(30, 200);
    let listing = Listing {
        columns: "account_id, folder_id, sync_type, status, total_estimate, synced_count, started_at, last_batch_at",
        from: "mail_sync_sessions",
        order: "created_at DESC",
    };
    let (sessions, total): (Vec<SessionRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.equals("status", filters.text("status").map(str::to_owned));
        })
        .await?;
    let content = html! {
        (filter_bar(SESSIONS, filters, &[Field::Text { name: "status", label: "Status", hint: "" }, Field::Size(paging)]))
        (table(
            &[
                column("Started").class("nowrap"),
                column("Account").class("num"),
                column("Folder"),
                column("Type"),
                column("Status"),
                column("Progress"),
                column("Last batch").class("nowrap"),
            ],
            sessions.iter().map(|session| [
                cell(time(session.started_at)),
                cell(session.account_id),
                or_dash(session.folder_id),
                cell(&session.sync_type),
                outcome(&session.status),
                progress(session.synced_count, session.total_estimate),
                cell(time(session.last_batch_at)),
            ]),
            NO_DATA,
        ))
        (pagination(SESSIONS, filters, &["status"], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Mail Sync Sessions",
            subtitle: "진행 중인 동기화 세션",
            path: SESSIONS,
            ..Heading::default()
        },
        &content,
    ))
}

fn progress(done: Option<i32>, total: Option<i32>) -> Html {
    let total = total.map_or_else(|| "?".to_owned(), |total| total.to_string());
    html! { (done.unwrap_or_default()) " / " (total) }
}

#[derive(FromRow)]
struct MessageRow {
    account_id: i32,
    folder_id: i32,
    subject: Option<String>,
    from_address: Option<Json<EmailAddress>>,
    is_read: bool,
    has_attachments: bool,
    received_at: Option<Timestamp>,
}

async fn messages(AdminPage(page, ..): AdminPage<resource::Mail, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(30, 200);
    let listing = Listing {
        columns: "account_id, folder_id, subject, from_address, is_read, has_attachments, received_at",
        from: "mail_messages",
        order: "received_at DESC",
    };
    let (messages, total): (Vec<MessageRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.equals("account_id", filters.number("accountId"));
            conditions.contains(&["subject"], filters.text("q"));
            conditions.equals("folder_id", filters.number("folderId"));
            conditions.equals("is_read", filters.choice("isRead"));
            conditions.equals("has_attachments", filters.choice("hasAttachments"));
        })
        .await?;
    let content = html! {
        (filter_bar(MESSAGES, filters, &[
            Field::Number { name: "accountId", label: "Account ID" },
            Field::Text { name: "q", label: "Subject 검색", hint: "" },
            Field::Number { name: "folderId", label: "Folder ID" },
            Field::Choice { name: "isRead", label: "Read", options: &[("", "전체"), ("y", "read"), ("n", "unread")] },
            Field::Choice { name: "hasAttachments", label: "Attachments", options: &[("", "전체"), ("y", "with"), ("n", "without")] },
            Field::Size(paging),
        ]))
        (table(
            &[
                column("Received").class("nowrap"),
                column("Account").class("num"),
                column("Folder").class("num"),
                column("Subject").class("truncate"),
                column("From").class("truncate"),
                column("Flags"),
            ],
            messages.iter().map(|message| [
                cell(time(message.received_at)),
                cell(message.account_id),
                cell(message.folder_id),
                cell(shortened(message.subject.as_deref(), 60)),
                or_dash(message.from_address.as_ref().map(|Json(sender)| {
                    format!("{} <{}>", sender.name, sender.address)
                })),
                html! {
                    div.hstack-sm {
                        (if message.is_read { badge(Tone::Muted, "read") } else { badge(Tone::Success, "unread") })
                        @if message.has_attachments { (badge(Tone::Outline, "attach")) }
                    }
                },
            ]),
            NO_DATA,
        ))
        (pagination(MESSAGES, filters, &["accountId", "q", "folderId", "isRead", "hasAttachments"], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Mail Messages",
            subtitle: "수신된 메일",
            path: MESSAGES,
            ..Heading::default()
        },
        &content,
    ))
}

#[derive(FromRow)]
struct UploadRow {
    id: i32,
    user_id: String,
    user_email: Option<String>,
    filename: String,
    mime_type: String,
    size_bytes: i32,
    r2_key: String,
    is_inline: bool,
    created_at: Timestamp,
}

async fn uploads(AdminPage(page, ..): AdminPage<resource::Mail, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(20, 100);
    let listing = Listing {
        columns: "mail_uploads.id, mail_uploads.user_id, user.email AS user_email, mail_uploads.filename, mail_uploads.mime_type, \
                  mail_uploads.size_bytes, mail_uploads.r2_key, mail_uploads.is_inline, mail_uploads.created_at",
        from: "mail_uploads LEFT JOIN user ON user.id = mail_uploads.user_id",
        order: "mail_uploads.created_at DESC",
    };
    let (uploads, total): (Vec<UploadRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.contains(&["mail_uploads.filename"], filters.text("q"));
        })
        .await?;
    let content = html! {
        (filter_bar(UPLOADS, filters, &[Field::Text { name: "q", label: "Filename 검색", hint: "" }, Field::Size(paging)]))
        (table(
            &[
                column("User"),
                column("Filename").class("truncate"),
                column("MIME").class("mono"),
                column("Size").class("num"),
                column("R2 key").class("truncate"),
                column("Inline"),
                column("Created").class("nowrap"),
                column(""),
            ],
            uploads.iter().map(|upload| [
                user_link(&upload.user_id, upload.user_email.as_ref().unwrap_or(&upload.user_id)),
                cell(&upload.filename),
                cell(&upload.mime_type),
                cell(bytes(upload.size_bytes.into())),
                mono(&upload.r2_key),
                cell(if upload.is_inline { "yes" } else { "no" }),
                cell(time(upload.created_at)),
                page.action(&Action {
                    path: format!("{UPLOADS}/{}/delete", upload.id),
                    label: "delete",
                    is_destructive: true,
                    return_to: Some(UPLOADS),
                    ..Action::default()
                }),
            ]),
            NO_DATA,
        ))
        (pagination(UPLOADS, filters, &["q"], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Mail Uploads",
            subtitle: "메일 첨부용 업로드",
            path: UPLOADS,
            ..Heading::default()
        },
        &content,
    ))
}

async fn delete_upload(
    _: AdminPage<resource::Mail, action::Delete>,
    State(database): State<MySqlPool>,
    State(storage): State<Storage>,
    Id(id): Id,
    _: Form,
) -> Result<Response> {
    let key = sqlx::query_scalar!("SELECT r2_key FROM mail_uploads WHERE id = ?", id)
        .fetch_optional(&database)
        .await?;
    if let Some(key) = key {
        storage.delete_quietly(&key).await;
        sqlx::query!("DELETE FROM mail_uploads WHERE id = ?", id).execute(&database).await?;
    }
    Ok(finish(UPLOADS, Ok(())))
}
