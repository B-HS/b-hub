use axum::{
    Router,
    extract::{Path, State},
    response::Response,
    routing::{get, post},
};
use maud::{Html, html};
use sqlx::{FromRow, MySqlPool};

use crate::{
    AppState,
    access::{action, resource},
    error::{AppError, Result},
    pages::{
        admin::identity::{unnamed_user_link, user_link},
        format::{mono, or_dash, shortened, time},
        listing::Listing,
        page::{Action, AdminPage, Form, Heading, Site, finish},
        widgets::{Field, NO_DATA, Tone, badge, cell, column, filter_bar, pagination, table},
    },
    time::Timestamp,
};

const MESSAGES: &str = "/admin/messages";
const FOLLOWS: &str = "/admin/messages/follows";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/messages", get(messages))
        .route("/messages/follows", get(follows))
        .route("/messages/{id}", get(message))
        .route("/messages/{id}/delete", post(delete))
        .route("/messages/{id}/restore", post(restore))
}

#[derive(FromRow)]
struct MessageRow {
    id: String,
    user_id: String,
    user_email: Option<String>,
    body: String,
    reply_to_id: Option<String>,
    retweet_of_id: Option<String>,
    likes: i64,
    bookmarks: i64,
    created_at: Timestamp,
    deleted_at: Option<Timestamp>,
}

fn state(deleted_at: Option<Timestamp>) -> Html {
    match deleted_at {
        Some(_) => badge(Tone::Destructive, "deleted"),
        None => badge(Tone::Success, "live"),
    }
}

async fn messages(AdminPage(page, ..): AdminPage<resource::Message, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(30, 200);
    let listing = Listing {
        columns: "messages.id, messages.userId AS user_id, user.email AS user_email, messages.body, \
                  messages.replyToId AS reply_to_id, messages.retweetOfId AS retweet_of_id, messages.created_at, messages.deleted_at, \
                  (SELECT COUNT(*) FROM message_likes WHERE message_likes.messageId = messages.id) AS likes, \
                  (SELECT COUNT(*) FROM message_bookmarks WHERE message_bookmarks.messageId = messages.id) AS bookmarks",
        from: "messages LEFT JOIN user ON user.id = messages.userId",
        order: "messages.created_at DESC",
    };
    let (messages, total): (Vec<MessageRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.contains(&["messages.body"], filters.text("q"));
            conditions.equals("messages.userId", filters.text("userId").map(str::to_owned));
            conditions.when(filters.choice("includeDeleted") != Some(true), "messages.deleted_at IS NULL");
        })
        .await?;
    let names = ["q", "userId", "includeDeleted"];
    let here = filters.address(MESSAGES, &names, paging);
    let content = html! {
        (filter_bar(MESSAGES, filters, &[
            Field::Text { name: "q", label: "본문 검색", hint: "" },
            Field::Text { name: "userId", label: "User ID", hint: "" },
            Field::Choice { name: "includeDeleted", label: "Deleted", options: &[("", "제외"), ("y", "포함")] },
            Field::Size(paging),
        ]))
        (table(
            &[
                column("Time").class("nowrap"),
                column("User"),
                column("Body").class("truncate"),
                column("Kind"),
                column("Likes").class("num"),
                column("Bookmarks").class("num"),
                column("State"),
                column(""),
            ],
            messages.iter().map(|message| {
                let (name, label) = if message.deleted_at.is_some() { ("restore", "restore") } else { ("delete", "soft delete") };
                [
                    cell(time(message.created_at)),
                    cell(message.user_email.as_ref().unwrap_or(&message.user_id)),
                    html! { a href={ (MESSAGES) "/" (message.id) } { (shortened(Some(&message.body), 120)) } },
                    html! {
                        div.hstack-sm {
                            @if message.reply_to_id.is_some() { (badge(Tone::Outline, "reply")) }
                            @if message.retweet_of_id.is_some() { (badge(Tone::Outline, "retweet")) }
                            @if message.reply_to_id.is_none() && message.retweet_of_id.is_none() { (badge(Tone::Muted, "post")) }
                        }
                    },
                    cell(message.likes),
                    cell(message.bookmarks),
                    state(message.deleted_at),
                    page.action(&Action {
                        path: format!("{MESSAGES}/{}/{name}", message.id),
                        label,
                        is_destructive: name == "delete",
                        return_to: Some(&here),
                        ..Action::default()
                    }),
                ]
            }),
            NO_DATA,
        ))
        (pagination(MESSAGES, filters, &names, paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Messages",
            subtitle: "Social feed 메시지",
            path: MESSAGES,
            ..Heading::default()
        },
        &content,
    ))
}

async fn delete(
    _: AdminPage<resource::Message, action::Delete>,
    State(database): State<MySqlPool>,
    Path(id): Path<String>,
    form: Form,
) -> Result<Response> {
    sqlx::query!("UPDATE messages SET deleted_at = ? WHERE id = ?", Timestamp::now(), id)
        .execute(&database)
        .await?;
    Ok(finish(form.return_to(Site::Admin, MESSAGES), Ok(())))
}

async fn restore(
    _: AdminPage<resource::Message, action::Write>,
    State(database): State<MySqlPool>,
    Path(id): Path<String>,
    form: Form,
) -> Result<Response> {
    sqlx::query!("UPDATE messages SET deleted_at = NULL WHERE id = ?", id)
        .execute(&database)
        .await?;
    Ok(finish(form.return_to(Site::Admin, MESSAGES), Ok(())))
}

#[derive(FromRow)]
struct FollowRow {
    follower_id: String,
    following_id: String,
    created_at: Timestamp,
}

async fn follows(AdminPage(page, ..): AdminPage<resource::Message, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let paging = page.filters.paging(30, 200);
    let listing = Listing {
        columns: "followerId AS follower_id, followingId AS following_id, created_at",
        from: "follows",
        order: "created_at DESC",
    };
    let (follows, total): (Vec<FollowRow>, _) = listing.fetch(&database, paging, |_| {}).await?;
    let content = html! {
        (table(
            &[column("Follower").class("mono"), column("Following").class("mono"), column("Since").class("nowrap")],
            follows.iter().map(|follow| [
                unnamed_user_link(&follow.follower_id),
                unnamed_user_link(&follow.following_id),
                cell(time(follow.created_at)),
            ]),
            NO_DATA,
        ))
        (pagination(FOLLOWS, &page.filters, &[], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Follows",
            subtitle: "팔로우 그래프 전체",
            path: FOLLOWS,
            ..Heading::default()
        },
        &content,
    ))
}

/// Someone who has marked a message.
struct Reaction {
    user_id: String,
    user_email: Option<String>,
    created_at: Timestamp,
}

fn reactions(title: &str, nothing: &str, reactions: &[Reaction]) -> Html {
    html! {
        div.card {
            h3.card-title-sm { (title) " (" (reactions.len()) ")" }
            (table(
                &[column("User"), column("At").class("nowrap")],
                reactions.iter().map(|reaction| [
                    user_link(&reaction.user_id, reaction.user_email.as_ref().unwrap_or(&reaction.user_id)),
                    cell(time(reaction.created_at)),
                ]),
                nothing,
            ))
        }
    }
}

async fn message(
    AdminPage(page, ..): AdminPage<resource::Message, action::Read>,
    State(database): State<MySqlPool>,
    Path(id): Path<String>,
) -> Result<Response> {
    let message = sqlx::query!(
        "
        SELECT messages.userId AS user_id, user.email AS `email?`, messages.body, messages.replyToId AS reply_to_id,
            messages.retweetOfId AS retweet_of_id, messages.created_at AS `created_at: Timestamp`,
            messages.deleted_at AS `deleted_at: Timestamp`
        FROM messages
        LEFT JOIN user ON user.id = messages.userId
        WHERE messages.id = ?
        ",
        id
    )
    .fetch_optional(&database);
    let images = sqlx::query!(
        "
        SELECT message_images.`order` AS position, image_assets.r2_key AS `r2_key?`, image_assets.mime_type AS `mime_type?`
        FROM message_images
        LEFT JOIN image_assets ON image_assets.id = message_images.imageId
        WHERE message_images.messageId = ?
        ORDER BY message_images.`order`
        ",
        id
    )
    .fetch_all(&database);
    let likes = sqlx::query_as!(
        Reaction,
        "
        SELECT message_likes.userId AS user_id, user.email AS `user_email?`, message_likes.created_at AS `created_at: Timestamp`
        FROM message_likes
        LEFT JOIN user ON user.id = message_likes.userId
        WHERE message_likes.messageId = ?
        ORDER BY message_likes.created_at DESC
        ",
        id
    )
    .fetch_all(&database);
    let bookmarks = sqlx::query_as!(
        Reaction,
        "
        SELECT message_bookmarks.userId AS user_id, user.email AS `user_email?`, message_bookmarks.created_at AS `created_at: Timestamp`
        FROM message_bookmarks
        LEFT JOIN user ON user.id = message_bookmarks.userId
        WHERE message_bookmarks.messageId = ?
        ORDER BY message_bookmarks.created_at DESC
        ",
        id
    )
    .fetch_all(&database);
    let (message, images, likes, bookmarks) = tokio::try_join!(message, images, likes, bookmarks)?;
    let message = message.ok_or(AppError::NotFound)?;
    let author = message.email.as_ref().unwrap_or(&message.user_id);
    let kind = match (&message.reply_to_id, &message.retweet_of_id) {
        (Some(id), _) => format!("reply → {id}"),
        (None, Some(id)) => format!("retweet → {id}"),
        (None, None) => "post".to_owned(),
    };
    let content = html! {
        div.card {
            dl.kv {
                dt { "ID" }
                dd.mono { (id) }
                dt { "User" }
                dd { (user_link(&message.user_id, author)) }
                dt { "Kind" }
                dd { (kind) }
                dt { "State" }
                dd { (state(message.deleted_at)) }
                dt { "Created" }
                dd { (time(message.created_at)) }
            }
            div.mt-sm.prewrap { (message.body) }
        }
        div.card {
            h3.card-title-sm { "첨부 이미지 (" (images.len()) ")" }
            (table(
                &[column("Order").class("num"), column("R2 key").class("truncate"), column("MIME").class("mono")],
                images.iter().map(|image| [
                    or_dash(image.position),
                    mono(or_dash(image.r2_key.as_ref())),
                    or_dash(image.mime_type.as_ref()),
                ]),
                "첨부 이미지 없음.",
            ))
        }
        (reactions("좋아요", "좋아요 없음.", &likes))
        (reactions("북마크", "북마크 없음.", &bookmarks))
    };
    let heading = Heading {
        title: "Message detail",
        subtitle: author,
        path: MESSAGES,
        parents: &[("/admin", "Admin"), (MESSAGES, "Messages")],
        name: Some(&id),
    };
    Ok(page.show(&heading, &content))
}
