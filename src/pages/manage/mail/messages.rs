use std::iter::once;

use axum::{
    Router,
    extract::State,
    response::Response,
    routing::{get, post},
};
use maud::{Html, html};
use serde_json::{Value, json};
use sqlx::types::Json;

use super::account_choice;
use crate::{
    AppState,
    error::{AppError, Result},
    extract::Id,
    mail::{EmailAddress, FlagChange, Folder, Mail, MailAccount, Message, MessageFilter, MessageSummary, Outcome},
    pages::{
        format::{or_dash, shortened, time},
        input::Input,
        page::{Action, Form, Heading, ManagePage, Page, Problem, Site, finish},
        widgets::{Field, Tone, badge, cell, column, filter_bar, pagination, table},
    },
};

const MESSAGES: &str = "/manage/mail/messages";
const NO_SUBJECT: &str = "(제목 없음)";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/mail/messages", get(list))
        .route("/mail/messages/{id}", get(show))
        .route("/mail/messages/{id}/reply", post(reply))
        .route("/mail/messages/{id}/forward", post(forward))
        .route("/mail/messages/mark-read", post(mark_read))
        .route("/mail/messages/mark-unread", post(mark_unread))
        .route("/mail/messages/star", post(star))
        .route("/mail/messages/unstar", post(unstar))
        .route("/mail/messages/delete", post(delete))
        .route("/mail/messages/mark-all-read", post(mark_all_read))
        .route("/mail/messages/move", post(move_to_folder))
        .route("/mail/messages/send", post(send))
        .route("/mail/messages/uploads/delete", post(delete_upload))
}

fn written_address(address: &EmailAddress) -> String {
    if address.name.is_empty() {
        address.address.clone()
    } else {
        format!("{} <{}>", address.name, address.address)
    }
}

fn written_addresses(addresses: Option<&Json<Vec<EmailAddress>>>) -> Option<String> {
    let addresses: Vec<_> = addresses?.iter().map(written_address).collect();
    Some(addresses.join(", ")).filter(|addresses| !addresses.is_empty())
}

fn sender(message: &MessageSummary) -> Html {
    or_dash(message.from_address.as_ref().map(|sender| written_address(sender)))
}

fn flags(message: &MessageSummary, shows_attachments: bool) -> Html {
    html! {
        div.hstack-sm {
            (if message.is_read { badge(Tone::Muted, "read") } else { badge(Tone::Success, "unread") })
            @if message.is_starred { (badge(Tone::Outline, "star")) }
            @if shows_attachments && message.has_attachments { (badge(Tone::Outline, "attach")) }
        }
    }
}

/// The buttons that change one message.
fn actions(page: &Page, message: &MessageSummary, read_label: &str, star_label: &str, here: &str) -> Html {
    let id = message.id.to_string();
    let action = |name: &str, label, return_to| {
        page.action(&Action {
            path: format!("{MESSAGES}/{name}"),
            label,
            is_destructive: name == "delete",
            is_quiet: true,
            fields: &[("messageId", &id)],
            return_to: Some(return_to),
            ..Action::default()
        })
    };
    html! {
        div.row-actions {
            (action(if message.is_read { "mark-unread" } else { "mark-read" }, read_label, here))
            (action(if message.is_starred { "unstar" } else { "star" }, star_label, here))
            (action("delete", "삭제", MESSAGES))
        }
    }
}

/// Lists the folders of an account, or none when the account is not the user's.
async fn folders_of(mail: &Mail, account_id: Option<i32>, user_id: &str) -> Result<Vec<Folder>> {
    let Some(account_id) = account_id else {
        return Ok(Vec::new());
    };
    match mail.folders(account_id, user_id).await {
        Err(AppError::MailAccountNotFound) => Ok(Vec::new()),
        folders => folders,
    }
}

async fn list(ManagePage(page): ManagePage, State(mail): State<Mail>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(20, 100);
    let account_id = filters.id("accountId");
    let text = filters.text("q").map(str::trim).filter(|text| !text.is_empty());
    let filter: Result<MessageFilter, _> = Input::default()
        .with("q", text)
        .with("accountId", account_id)
        .with("folderId", filters.id("folderId"))
        .with("isRead", filters.choice("isRead"))
        .with("isStarred", filters.choice("isStarred"))
        .with("page", paging.page)
        .with("limit", paging.size)
        .check();
    let filter = match filter {
        Ok(filter) if text.is_some() => filter.for_search(),
        Ok(filter) => filter.for_list(),
        Err(problem) => return Ok(finish(MESSAGES, Err(problem))),
    };
    let user_id = page.user.id.as_str();
    let (found, accounts, folders) = tokio::join!(
        mail.messages(user_id, &filter),
        mail.accounts(user_id),
        folders_of(&mail, account_id, user_id)
    );
    let ((messages, total), accounts, folders) = (found?, accounts?, folders?);

    let ids: Vec<_> = accounts.iter().map(|account| account.id.to_string()).collect();
    let account_options: Vec<_> = once(("", "전체"))
        .chain(
            ids.iter()
                .map(String::as_str)
                .zip(accounts.iter().map(|account| account.email.as_str())),
        )
        .collect();
    let content = html! {
        (filter_bar(MESSAGES, filters, &[
            Field::Text { name: "q", label: "검색 (제목/본문)", hint: "" },
            Field::Choice { name: "accountId", label: "Account", options: &account_options },
            Field::Number { name: "folderId", label: "Folder ID" },
            Field::Choice { name: "isRead", label: "Read", options: &[("", "전체"), ("true", "읽음"), ("false", "안읽음")] },
            Field::Choice { name: "isStarred", label: "Star", options: &[("", "전체"), ("true", "별표"), ("false", "해제")] },
            Field::Size(paging),
        ]))
        @if filters.text("accountId").is_some() { (folder_list(&folders)) }
        (table(
            &[
                column("From").class("truncate"),
                column("Subject").class("truncate"),
                column("Flags"),
                column("Received").class("nowrap"),
                column(""),
            ],
            messages.iter().map(|message| [
                sender(message),
                html! {
                    a href={ (MESSAGES) "/" (message.id) } { (shortened(message.subject.as_deref().or(Some(NO_SUBJECT)), 80)) }
                },
                flags(message, true),
                cell(time(message.received_at)),
                actions(
                    &page,
                    message,
                    if message.is_read { "안읽음" } else { "읽음" },
                    if message.is_starred { "별표해제" } else { "별표" },
                    MESSAGES,
                ),
            ]),
            "메시지가 없습니다.",
        ))
        (pagination(MESSAGES, filters, &["q", "accountId", "folderId", "isRead", "isStarred"], paging, total))
        (mark_all_read_form(&page))
        (send_form(&page, &accounts))
        (upload_form(&page))
    };
    Ok(page.show(
        &Heading {
            title: "Mail Messages",
            subtitle: "메일 조회·발송",
            path: MESSAGES,
            ..Heading::default()
        },
        &content,
    ))
}

fn folder_list(folders: &[Folder]) -> Html {
    html! {
        div.card {
            h3.card-title-sm { "폴더 (" (folders.len()) ")" }
            (table(
                &[
                    column("ID").class("num"),
                    column("Name"),
                    column("Type"),
                    column("Messages").class("num"),
                    column("Unread").class("num"),
                ],
                folders.iter().map(|folder| [
                    cell(folder.id),
                    cell(&folder.name),
                    badge(Tone::Secondary, &folder.kind),
                    cell(folder.message_count),
                    cell(folder.unread_count),
                ]),
                "폴더가 없습니다.",
            ))
        }
    }
}

fn mark_all_read_form(page: &Page) -> Html {
    let value = |name| page.filters.text(name).unwrap_or_default();
    html! {
        div.card {
            h3.card-title-sm { "전체 읽음 처리" }
            form.form-inline method="post" action={ (MESSAGES) "/mark-all-read" } {
                (page.csrf_field())
                div.field {
                    label for="mar-account" { "Account ID (선택)" }
                    input #mar-account.input type="number" name="accountId" value=(value("accountId"));
                }
                div.field {
                    label for="mar-folder" { "Folder ID (선택)" }
                    input #mar-folder.input type="number" name="folderId" value=(value("folderId"));
                }
                button.btn.outline type="submit" { "전체 읽음" }
            }
            p.text-muted.mt-sm { "Account ID 또는 Folder ID 중 하나는 필수입니다." }
        }
    }
}

fn send_form(page: &Page, accounts: &[MailAccount]) -> Html {
    html! {
        div.card {
            h2.card-title { "메일 발송" }
            form.form-stack method="post" action={ (MESSAGES) "/send" } {
                (page.csrf_field())
                div.hstack.wrap {
                    (account_choice("send-account", accounts))
                    div.field.field-grow {
                        label for="send-to" { "To (쉼표 구분)" }
                        input #send-to.input.input-block name="to" required placeholder="a@x.com, b@y.com";
                    }
                }
                div.field {
                    label for="send-cc" { "Cc (선택, 쉼표 구분)" }
                    input #send-cc.input.input-block name="cc";
                }
                div.field {
                    label for="send-subject" { "Subject" }
                    input #send-subject.input.input-block name="subject" maxlength="1000";
                }
                div.field {
                    label for="send-body" { "Body (text)" }
                    textarea #send-body.input.input-block name="bodyText" rows="6" {}
                }
                div.field {
                    label for="send-attach" { "Attachment upload IDs (선택, 쉼표 구분)" }
                    input #send-attach.input.input-block name="attachmentIds" placeholder="12, 34";
                }
                div { button.btn type="submit" { "발송" } }
            }
        }
    }
}

fn upload_form(page: &Page) -> Html {
    html! {
        div.card {
            h3.card-title-sm { "업로드 삭제" }
            form.form-inline method="post" action={ (MESSAGES) "/uploads/delete" }
                data-confirm="이 작업은 되돌릴 수 없습니다. 계속할까요?" {
                (page.csrf_field())
                div.field {
                    label for="upload-id" { "Upload ID" }
                    input #upload-id.input type="number" name="uploadId" required;
                }
                button.btn.sm.destructive type="submit" { "삭제" }
            }
        }
    }
}

fn message_card(
    Message {
        summary,
        body_html,
        body_text,
        ..
    }: &Message,
) -> Html {
    html! {
        div.card {
            dl.kv {
                dt { "ID" }
                dd.mono { (summary.id) }
                dt { "From" }
                dd { (sender(summary)) }
                dt { "To" }
                dd { (or_dash(written_addresses(summary.to_addresses.as_ref()))) }
                dt { "Cc" }
                dd { (or_dash(written_addresses(summary.cc_addresses.as_ref()))) }
                dt { "Received" }
                dd { (time(summary.received_at)) }
                dt { "Flags" }
                dd { (flags(summary, false)) }
            }
            div.mt-sm.prewrap.mono { (body_text.as_deref().unwrap_or("(텍스트 본문 없음)")) }
            @if body_html.as_ref().is_some_and(|body| !body.is_empty()) {
                p.text-muted.mt-sm { "HTML 본문은 보안을 위해 렌더링하지 않습니다." }
            }
        }
    }
}

async fn show(ManagePage(page): ManagePage, State(mail): State<Mail>, Id(id): Id) -> Result<Response> {
    let message = match mail.open_message(&page.user.id, id, true).await {
        Ok(message) => message,
        Err(error) => return Ok(finish(MESSAGES, Err(error.into()))),
    };
    let folders = folders_of(&mail, Some(message.summary.account_id), &page.user.id).await?;
    let Message { summary, attachments, .. } = &message;
    let here = format!("{MESSAGES}/{id}");
    let content = html! {
        (message_card(&message))
        div.card {
            h3.card-title-sm { "첨부파일 (" (attachments.len()) ")" }
            (table(
                &[column("Filename"), column("MIME").class("mono"), column("")],
                attachments.iter().map(|attachment| [
                    or_dash(attachment.filename.as_ref()),
                    or_dash(attachment.mime_type.as_ref()),
                    html! {
                        a.btn.sm.outline href={ "/api/mail/messages/" (id) "/attachments/" (attachment.id) } { "다운로드" }
                    },
                ]),
                "첨부파일 없음.",
            ))
        }
        div.card {
            h3.card-title-sm { "답장" }
            form.form-stack method="post" action={ (here) "/reply" } {
                (page.csrf_field())
                div.field {
                    label for="reply-body" { "Body (text)" }
                    textarea #reply-body.input.input-block name="bodyText" rows="5" {}
                }
                div { button.btn type="submit" { "답장 발송" } }
            }
        }
        div.card {
            h3.card-title-sm { "전달" }
            form.form-stack method="post" action={ (here) "/forward" } {
                (page.csrf_field())
                div.field {
                    label for="fwd-to" { "To (쉼표 구분)" }
                    input #fwd-to.input.input-block name="to" required placeholder="a@x.com";
                }
                div.field {
                    label for="fwd-body" { "Body (선택)" }
                    textarea #fwd-body.input.input-block name="bodyHtml" rows="4" {}
                }
                div { button.btn type="submit" { "전달 발송" } }
            }
        }
        div.card {
            h3.card-title-sm { "폴더 이동" }
            form.form-inline method="post" action={ (MESSAGES) "/move" } {
                (page.csrf_field())
                input type="hidden" name="messageId" value=(id);
                div.field {
                    label for="move-target" { "Target folder" }
                    select #move-target.select name="targetFolderId" required {
                        @for folder in &folders { option value=(folder.id) { (folder.name) " (#" (folder.id) ")" } }
                    }
                }
                button.btn.outline type="submit" { "이동" }
            }
        }
        div.card {
            (actions(
                &page,
                summary,
                if summary.is_read { "안읽음 표시" } else { "읽음 표시" },
                if summary.is_starred { "별표 해제" } else { "별표" },
                &here,
            ))
        }
    };
    let heading = Heading {
        title: "Message detail",
        subtitle: summary.subject.as_deref().unwrap_or(NO_SUBJECT),
        path: MESSAGES,
        ..Heading::default()
    };
    Ok(page.show(&heading, &content))
}

/// The message that a button belongs to, in the form of a selection.
fn selected(form: &Form) -> Input {
    let ids: Vec<_> = form.id("messageId").into_iter().collect();
    Input::default().with("messageIds", ids)
}

/// The page still shows a message that the mail server kept, so it does not say that all went well.
fn changed(outcome: Result<Outcome>) -> Result<(), Problem> {
    match outcome {
        Ok(outcome) if outcome.is_nothing() => Err(Problem::Unknown),
        Ok(_) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

async fn flag(page: Page, mail: &Mail, form: &Form, change: FlagChange) -> Response {
    let outcome = match selected(form).check() {
        Ok(selection) => mail
            .flag_messages(&page.user.id, selection, change)
            .await
            .map(drop)
            .map_err(Problem::from),
        Err(problem) => Err(problem),
    };
    finish(form.return_to(Site::Manage, MESSAGES), outcome)
}

async fn mark_read(ManagePage(page): ManagePage, State(mail): State<Mail>, form: Form) -> Response {
    flag(page, &mail, &form, FlagChange::READ).await
}

async fn mark_unread(ManagePage(page): ManagePage, State(mail): State<Mail>, form: Form) -> Response {
    flag(page, &mail, &form, FlagChange::UNREAD).await
}

async fn star(ManagePage(page): ManagePage, State(mail): State<Mail>, form: Form) -> Response {
    flag(page, &mail, &form, FlagChange::STARRED).await
}

async fn unstar(ManagePage(page): ManagePage, State(mail): State<Mail>, form: Form) -> Response {
    flag(page, &mail, &form, FlagChange::UNSTARRED).await
}

async fn delete(ManagePage(page): ManagePage, State(mail): State<Mail>, form: Form) -> Response {
    let outcome = match selected(&form).check() {
        Ok(selection) => changed(mail.delete_messages(page.user.id, selection).await),
        Err(problem) => Err(problem),
    };
    finish(form.return_to(Site::Manage, MESSAGES), outcome)
}

async fn mark_all_read(ManagePage(page): ManagePage, State(mail): State<Mail>, form: Form) -> Response {
    let scope = Input::default()
        .with("accountId", form.id("accountId"))
        .with("folderId", form.id("folderId"))
        .check();
    let outcome = match scope {
        Ok(scope) => mail.mark_all_read(&page.user.id, &scope).await.map(drop).map_err(Problem::from),
        Err(problem) => Err(problem),
    };
    finish(MESSAGES, outcome)
}

async fn move_to_folder(ManagePage(page): ManagePage, State(mail): State<Mail>, form: Form) -> Response {
    let outcome = match selected(&form).with("targetFolderId", form.id("targetFolderId")).check() {
        Ok(request) => changed(mail.move_messages(page.user.id, request).await),
        Err(problem) => Err(problem),
    };
    finish(form.return_to(Site::Manage, MESSAGES), outcome)
}

/// Splits a list that people have typed.
fn entries(text: Option<&str>) -> impl Iterator<Item = &str> {
    text.unwrap_or_default()
        .split(['\n', ',', ';'])
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
}

fn recipients(text: Option<&str>) -> Value {
    entries(text).map(|address| json!({ "address": address })).collect()
}

async fn send(ManagePage(page): ManagePage, State(mail): State<Mail>, form: Form) -> Response {
    let attachment_ids: Vec<i32> = entries(form.text("attachmentIds"))
        .filter_map(|id| id.parse().ok())
        .filter(|id| *id > 0)
        .collect();
    let new = Input::default()
        .with("accountId", form.id("accountId"))
        .with("to", recipients(form.text("to")))
        .with("cc", recipients(form.text("cc")))
        .with("subject", form.raw("subject").unwrap_or_default())
        .with("bodyText", form.text("bodyText"))
        .with("attachmentIds", attachment_ids)
        .check();
    let outcome = match new {
        Ok(new) => mail.send(&page.user.id, new).await.map(drop).map_err(Problem::from),
        Err(problem) => Err(problem),
    };
    finish(MESSAGES, outcome)
}

async fn reply(ManagePage(page): ManagePage, State(mail): State<Mail>, Id(id): Id, form: Form) -> Response {
    let outcome = match Input::default().with("bodyText", form.text("bodyText")).check() {
        Ok(reply) => mail.reply(&page.user.id, id, reply).await.map(drop).map_err(Problem::from),
        Err(problem) => Err(problem),
    };
    finish(&format!("{MESSAGES}/{id}"), outcome)
}

async fn forward(ManagePage(page): ManagePage, State(mail): State<Mail>, Id(id): Id, form: Form) -> Response {
    let forwarding = Input::default()
        .with("to", recipients(form.text("to")))
        .with("bodyHtml", form.text("bodyHtml"))
        .check();
    let outcome = match forwarding {
        Ok(forwarding) => mail.forward(&page.user.id, id, forwarding).await.map(drop).map_err(Problem::from),
        Err(problem) => Err(problem),
    };
    finish(&format!("{MESSAGES}/{id}"), outcome)
}

async fn delete_upload(ManagePage(page): ManagePage, State(mail): State<Mail>, form: Form) -> Response {
    let outcome = match form.id("uploadId") {
        Some(id) => mail.delete_upload(&page.user.id, id).await.map_err(Problem::from),
        None => Err(Problem::Validation),
    };
    finish(MESSAGES, outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_lists() {
        let split = |text| entries(Some(text)).collect::<Vec<_>>();
        assert_eq!(split("a@x.test, b@x.test;\nc@x.test ,"), ["a@x.test", "b@x.test", "c@x.test"]);
        assert_eq!(recipients(None), json!([]));
    }

    #[test]
    fn writes_addresses() {
        let address = |name: &str| EmailAddress {
            name: name.to_owned(),
            address: "a@x.test".to_owned(),
        };
        assert_eq!(written_address(&address("")), "a@x.test");
        assert_eq!(written_address(&address("이름")), "이름 <a@x.test>");
        assert_eq!(written_addresses(None), None);
        assert_eq!(written_addresses(Some(&Json(Vec::new()))), None);
    }
}
