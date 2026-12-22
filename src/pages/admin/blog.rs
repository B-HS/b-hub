use axum::{
    Router,
    extract::State,
    response::Response,
    routing::{get, post},
};
use maud::{Html, html};
use sqlx::{FromRow, MySqlPool};

use crate::{
    AppState,
    access::{action, resource},
    blog::{Blog, PostFlag, PostStatus, format_revision},
    error::{AppError, Result},
    extract::Id,
    pages::{
        admin::identity::user_link,
        format::{bytes, mono, or_dash, shortened, time},
        listing::Listing,
        page::{Action, AdminPage, Form, Heading, Page, Problem, Site, finish},
        widgets::{Field, NO_DATA, Tone, badge, cell, column, filter_bar, pagination, table, visibility},
    },
    storage::Storage,
    time::Timestamp,
};

const POSTS: &str = "/admin/blog/posts";
const COMMENTS: &str = "/admin/blog/comments";
const CATEGORIES: &str = "/admin/blog/categories";
const TAGS: &str = "/admin/blog/tags";
const IMAGES: &str = "/admin/blog/images";
const HIDDEN_OPTIONS: [(&str, &str); 3] = [("", "전체"), ("y", "hidden"), ("n", "visible")];

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/blog/posts", get(posts))
        .route("/blog/posts/{id}/publish", post(toggle_published))
        .route("/blog/posts/{id}/hide", post(toggle_hidden))
        .route("/blog/posts/{id}/notice", post(toggle_notice))
        .route("/blog/posts/{id}/comments", post(toggle_comments))
        .route("/blog/posts/{id}/delete", post(delete_post))
        .route("/blog/comments", get(comments))
        .route("/blog/comments/{id}/hide", post(toggle_comment))
        .route("/blog/comments/{id}/delete", post(delete_comment))
        .route("/blog/categories", get(categories).post(create_category))
        .route("/blog/categories/{id}/hide", post(toggle_category))
        .route("/blog/tags", get(tags).post(create_tag))
        .route("/blog/tags/{id}/delete", post(delete_tag))
        .route("/blog/images", get(images))
        .route("/blog/images/{id}/delete", post(delete_image))
}

#[derive(FromRow)]
struct PostRow {
    post_id: i32,
    title: String,
    category_id: Option<i32>,
    category_name: Option<String>,
    views: i32,
    published_at: Option<Timestamp>,
    revision: i32,
    draft_revision: Option<i32>,
    is_published: bool,
    is_hide: bool,
    is_notice: bool,
    is_comment: bool,
    created_at: Timestamp,
}

/// The condition that posts with a status meet.
fn status_condition(status: Option<&str>) -> Option<&'static str> {
    Some(match status? {
        "published" => "(posts.isPublished AND NOT posts.isHide AND posts.published_at <= NOW())",
        "scheduled" => "(posts.isPublished AND NOT posts.isHide AND (posts.published_at IS NULL OR posts.published_at > NOW()))",
        "draft" => "NOT posts.isPublished",
        "hidden" => "(posts.isPublished AND posts.isHide)",
        "revising" => "post_drafts.revision IS NOT NULL",
        _ => return None,
    })
}

async fn posts(AdminPage(page, ..): AdminPage<resource::Post, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(20, 100);
    let listing = Listing {
        columns: "posts.postId AS post_id, posts.title, posts.categoryId AS category_id, categories.category AS category_name, \
                  posts.views, posts.published_at, posts.revision, post_drafts.revision AS draft_revision, \
                  posts.isPublished AS is_published, posts.isHide AS is_hide, posts.isNotice AS is_notice, \
                  posts.isComment AS is_comment, posts.created_at",
        from: "posts LEFT JOIN categories ON categories.categoryId = posts.categoryId \
               LEFT JOIN post_drafts ON post_drafts.post_id = posts.postId",
        order: "posts.created_at DESC",
    };
    let (posts, total): (Vec<PostRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.contains(&["posts.title", "posts.description"], filters.text("q"));
            conditions.equals("posts.categoryId", filters.number("categoryId"));
            conditions.has_tag(filters.number("tagId"));
            if let Some(condition) = status_condition(filters.text("status")) {
                conditions.when(true, condition);
            }
            conditions.equals("posts.isHide", filters.choice("hidden"));
            conditions.equals("posts.isNotice", filters.choice("notice"));
        })
        .await?;
    let names = ["q", "categoryId", "tagId", "status", "hidden", "notice"];
    let here = filters.address(POSTS, &names, paging);
    let now = Timestamp::now();
    let content = html! {
        (filter_bar(POSTS, filters, &[
            Field::Text { name: "q", label: "검색", hint: "title or body" },
            Field::Number { name: "categoryId", label: "Category ID" },
            Field::Number { name: "tagId", label: "Tag ID" },
            Field::Choice {
                name: "status",
                label: "Status",
                options: &[
                    ("", "전체"),
                    ("published", "공개"),("scheduled", "예약"),("draft", "초안"),
                    ("hidden", "숨김"),
                    ("revising", "작업본"),
                ],
            },
            Field::Choice { name: "hidden", label: "Hidden", options: &HIDDEN_OPTIONS },
            Field::Choice { name: "notice", label: "Notice", options: &[("", "전체"), ("y", "notice"), ("n", "normal")] },
            Field::Size(paging),
        ]))
        (table(
            &[
                column("ID").class("num"),
                column("Title").class("truncate"),
                column("Category"),
                column("Views").class("num"),
                column("Status").class("nowrap"),
                column("Published").class("nowrap"),
                column("Rev").class("num"),
                column("Flags"),
                column("Created").class("nowrap"),
                column(""),
            ],
            posts.iter().map(|post| {
                let status = PostStatus::at(now, post.is_published, post.published_at);
                [
                    cell(post.post_id),
                    html! { span.truncate { (shortened(Some(&post.title), 60)) } },
                    badge(Tone::Secondary, category_label(post)),
                    cell(post.views),
                    html! {
                        div.hstack-sm.wrap {
                            (status_badge(status))
                            @if post.draft_revision.is_some() { (badge(Tone::Outline, "작업본")) }
                        }
                    },
                    cell(time(post.published_at)),
                    cell(format_revision(post.revision, post.draft_revision)),
                    html! {
                        div.hstack-sm.wrap {
                            @if post.is_hide { (badge(Tone::Destructive, "hidden")) }
                            @if post.is_notice { (badge(Tone::Outline, "notice")) }
                            @if !post.is_comment { (badge(Tone::Muted, "no-comment")) }
                        }
                    },
                    cell(time(post.created_at)),
                    post_actions(&page, post, status, &here),
                ]
            }),
            NO_DATA,
        ))
        (pagination(POSTS, filters, &names, paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Posts",
            subtitle: "블로그 글 관리",
            path: POSTS,
            ..Heading::default()
        },
        &content,
    ))
}

fn category_label(post: &PostRow) -> String {
    match (&post.category_name, post.category_id) {
        (Some(name), _) => name.clone(),
        (None, Some(id)) => format!("#{id}"),
        (None, None) => "-".to_owned(),
    }
}

fn status_badge(status: PostStatus) -> Html {
    match status {
        PostStatus::Draft => badge(Tone::Muted, "draft"),
        PostStatus::Scheduled => badge(Tone::Default, "scheduled"),
        PostStatus::Published => badge(Tone::Success, "published"),
    }
}

fn post_actions(page: &Page, post: &PostRow, status: PostStatus, here: &str) -> Html {
    let action = |name: &str, label, question| {
        page.action(&Action {
            path: format!("{POSTS}/{}/{name}", post.post_id),
            label,
            question,
            is_destructive: name == "delete",
            return_to: Some(here),
            ..Action::default()
        })
    };
    let publish = match status {
        PostStatus::Draft => "publish",
        PostStatus::Scheduled => "cancel schedule",
        PostStatus::Published => "unpublish",
    };
    let merges_draft = post.is_published && post.draft_revision.is_some();
    html! {
        div.row-actions {
            (action("publish", publish, merges_draft.then_some("작업본이 글에 합쳐진 뒤 초안으로 바뀝니다. 계속할까요?")))
            (action("hide", if post.is_hide { "show" } else { "hide" }, None))
            (action("notice", if post.is_notice { "unpin" } else { "pin" }, None))
            (action("comments", if post.is_comment { "lock" } else { "unlock" }, None))
            (action("delete", "delete", None))
        }
    }
}

async fn toggle(blog: &Blog, id: i32, flag: PostFlag, form: &Form) -> Response {
    let outcome = blog.toggle_post(id, flag).await.map(drop).map_err(Problem::from);
    finish(form.return_to(Site::Admin, POSTS), outcome)
}

async fn toggle_published(_: AdminPage<resource::Post, action::Write>, State(blog): State<Blog>, Id(id): Id, form: Form) -> Response {
    toggle(&blog, id, PostFlag::Published, &form).await
}

async fn toggle_hidden(_: AdminPage<resource::Post, action::Write>, State(blog): State<Blog>, Id(id): Id, form: Form) -> Response {
    toggle(&blog, id, PostFlag::Hidden, &form).await
}

async fn toggle_notice(_: AdminPage<resource::Post, action::Write>, State(blog): State<Blog>, Id(id): Id, form: Form) -> Response {
    toggle(&blog, id, PostFlag::Notice, &form).await
}

async fn toggle_comments(_: AdminPage<resource::Post, action::Write>, State(blog): State<Blog>, Id(id): Id, form: Form) -> Response {
    toggle(&blog, id, PostFlag::Comments, &form).await
}

async fn delete_post(_: AdminPage<resource::Post, action::Delete>, State(blog): State<Blog>, Id(id): Id, form: Form) -> Result<Response> {
    match blog.delete_post(id).await {
        Ok(_) | Err(AppError::BlogPostNotFound) => Ok(finish(form.return_to(Site::Admin, POSTS), Ok(()))),
        Err(error) => Err(error),
    }
}

#[derive(FromRow)]
struct CommentRow {
    comment_id: i32,
    post_id: i32,
    post_title: Option<String>,
    user_id: String,
    user_email: Option<String>,
    comment: String,
    is_hide: bool,
    created_at: Timestamp,
}

async fn comments(AdminPage(page, ..): AdminPage<resource::Comment, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(30, 200);
    let listing = Listing {
        columns: "comments.commentId AS comment_id, comments.postId AS post_id, posts.title AS post_title, comments.userId AS user_id, \
                  user.email AS user_email, comments.comment, comments.isHide AS is_hide, comments.created_at",
        from: "comments LEFT JOIN posts ON posts.postId = comments.postId LEFT JOIN user ON user.id = comments.userId",
        order: "comments.created_at DESC",
    };
    let (comments, total): (Vec<CommentRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.contains(&["comments.comment"], filters.text("q"));
            conditions.equals("comments.postId", filters.number("postId"));
            conditions.equals("comments.userId", filters.text("userId").map(str::to_owned));
            conditions.equals("comments.isHide", filters.choice("hidden"));
        })
        .await?;
    let names = ["q", "postId", "userId", "hidden"];
    let here = filters.address(COMMENTS, &names, paging);
    let action = |id: i32, name: &str, label| {
        page.action(&Action {
            path: format!("{COMMENTS}/{id}/{name}"),
            label,
            is_destructive: name == "delete",
            return_to: Some(&here),
            ..Action::default()
        })
    };
    let content = html! {
        (filter_bar(COMMENTS, filters, &[
            Field::Text { name: "q", label: "검색 (본문)", hint: "" },
            Field::Number { name: "postId", label: "Post ID" },
            Field::Text { name: "userId", label: "User ID", hint: "" },
            Field::Choice { name: "hidden", label: "Hidden", options: &HIDDEN_OPTIONS },
            Field::Size(paging),
        ]))
        (table(
            &[
                column("ID").class("num"),
                column("Post"),
                column("User"),
                column("Comment").class("truncate"),
                column("State"),
                column("Created").class("nowrap"),
                column(""),
            ],
            comments.iter().map(|comment| {
                let post = comment.post_title.clone().unwrap_or_else(|| format!("#{}", comment.post_id));
                [
                    cell(comment.comment_id),
                    html! { span.truncate { (shortened(Some(&post), 40)) } },
                    cell(comment.user_email.as_ref().unwrap_or(&comment.user_id)),
                    html! { span.truncate { (shortened(Some(&comment.comment), 80)) } },
                    visibility(comment.is_hide),
                    cell(time(comment.created_at)),
                    html! {
                        div.row-actions {
                            (action(comment.comment_id, "hide", if comment.is_hide { "show" } else { "hide" }))
                            (action(comment.comment_id, "delete", "delete"))
                        }
                    },
                ]
            }),
            NO_DATA,
        ))
        (pagination(COMMENTS, filters, &names, paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Comments",
            subtitle: "블로그 댓글 관리",
            path: COMMENTS,
            ..Heading::default()
        },
        &content,
    ))
}

async fn toggle_comment(
    _: AdminPage<resource::Comment, action::Write>,
    State(database): State<MySqlPool>,
    Id(id): Id,
    form: Form,
) -> Result<Response> {
    sqlx::query!(
        "UPDATE comments SET isHide = NOT isHide, updated_at = ? WHERE commentId = ?",
        Timestamp::now(),
        id
    )
    .execute(&database)
    .await?;
    Ok(finish(form.return_to(Site::Admin, COMMENTS), Ok(())))
}

async fn delete_comment(
    _: AdminPage<resource::Comment, action::Delete>,
    State(database): State<MySqlPool>,
    Id(id): Id,
    form: Form,
) -> Result<Response> {
    sqlx::query!("DELETE FROM comments WHERE commentId = ?", id)
        .execute(&database)
        .await?;
    Ok(finish(form.return_to(Site::Admin, COMMENTS), Ok(())))
}

/// A card with one field for the name of something new.
fn new_name_form(page: &Page, path: &str, title: &str, label: &str, field: &str) -> Html {
    html! {
        div.card {
            h3.card-title-sm { (title) }
            form.form-inline method="post" action=(path) {
                (page.csrf_field())
                div.field.field-grow {
                    label { (label) }
                    input.input.input-block name=(field) required;
                }
                button.btn type="submit" { "추가" }
            }
        }
    }
}

/// Names that already exist are a conflict instead of a failure of the server.
fn created(outcome: Result<sqlx::mysql::MySqlQueryResult, sqlx::Error>) -> Result<(), Problem> {
    match outcome {
        Err(sqlx::Error::Database(error)) if error.is_unique_violation() => Err(Problem::Conflict),
        outcome => outcome.map(drop).map_err(Problem::from),
    }
}

async fn categories(
    AdminPage(page, ..): AdminPage<resource::Taxonomy, action::Read>,
    State(database): State<MySqlPool>,
) -> Result<Response> {
    let categories = sqlx::query!(r#"SELECT categoryId AS id, category, isHide AS "is_hide: bool" FROM categories ORDER BY categoryId"#)
        .fetch_all(&database)
        .await?;
    let content = html! {
        (new_name_form(&page, CATEGORIES, "새 카테고리", "이름", "name"))
        (table(
            &[column("ID").class("num"), column("Name"), column("Hidden"), column("")],
            categories.iter().map(|category| [
                cell(category.id),
                cell(&category.category),
                visibility(category.is_hide),
                page.action(&Action {
                    path: format!("{CATEGORIES}/{}/hide", category.id),
                    label: if category.is_hide { "show" } else { "hide" },
                    return_to: Some(CATEGORIES),
                    ..Action::default()
                }),
            ]),
            NO_DATA,
        ))
    };
    Ok(page.show(
        &Heading {
            title: "Categories",
            subtitle: "블로그 카테고리 관리",
            path: CATEGORIES,
            ..Heading::default()
        },
        &content,
    ))
}

async fn create_category(_: AdminPage<resource::Taxonomy, action::Write>, State(database): State<MySqlPool>, form: Form) -> Response {
    let Some(name) = form.text("name") else {
        return finish(CATEGORIES, Ok(()));
    };
    let inserted = sqlx::query!("INSERT INTO categories (category) VALUES (?)", name)
        .execute(&database)
        .await;
    finish(CATEGORIES, created(inserted))
}

async fn toggle_category(
    _: AdminPage<resource::Taxonomy, action::Write>,
    State(database): State<MySqlPool>,
    Id(id): Id,
    _: Form,
) -> Result<Response> {
    sqlx::query!("UPDATE categories SET isHide = NOT isHide WHERE categoryId = ?", id)
        .execute(&database)
        .await?;
    Ok(finish(CATEGORIES, Ok(())))
}

async fn tags(AdminPage(page, ..): AdminPage<resource::Taxonomy, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let tags = sqlx::query!("SELECT tagId AS id, tag FROM tags ORDER BY tag")
        .fetch_all(&database)
        .await?;
    let content = html! {
        (new_name_form(&page, TAGS, "새 태그", "태그", "tag"))
        (table(
            &[column("ID").class("num"), column("Tag"), column("")],
            tags.iter().map(|tag| [
                cell(tag.id),
                cell(&tag.tag),
                page.action(&Action {
                    path: format!("{TAGS}/{}/delete", tag.id),
                    label: "delete",
                    is_destructive: true,
                    return_to: Some(TAGS),
                    ..Action::default()
                }),
            ]),
            NO_DATA,
        ))
    };
    Ok(page.show(
        &Heading {
            title: "Tags",
            subtitle: "블로그 태그 관리",
            path: TAGS,
            ..Heading::default()
        },
        &content,
    ))
}

async fn create_tag(_: AdminPage<resource::Taxonomy, action::Write>, State(database): State<MySqlPool>, form: Form) -> Response {
    let Some(tag) = form.text("tag") else {
        return finish(TAGS, Ok(()));
    };
    let inserted = sqlx::query!("INSERT INTO tags (tag) VALUES (?)", tag).execute(&database).await;
    finish(TAGS, created(inserted))
}

/// Deletes a tag. The database removes it from its posts.
async fn delete_tag(
    _: AdminPage<resource::Taxonomy, action::Delete>,
    State(database): State<MySqlPool>,
    Id(id): Id,
    _: Form,
) -> Result<Response> {
    sqlx::query!("DELETE FROM tags WHERE tagId = ?", id).execute(&database).await?;
    Ok(finish(TAGS, Ok(())))
}

#[derive(FromRow)]
struct ImageRow {
    id: String,
    r2_key: String,
    bucket: String,
    mime_type: String,
    size_bytes: i32,
    width: Option<i32>,
    height: Option<i32>,
    uploaded_by: Option<String>,
    uploaded_by_email: Option<String>,
    created_at: Timestamp,
}

async fn images(AdminPage(page, ..): AdminPage<resource::Image, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(20, 100);
    let listing = Listing {
        columns: "image_assets.id, image_assets.r2_key, image_assets.bucket, image_assets.mime_type, image_assets.size_bytes, \
                  image_assets.width, image_assets.height, image_assets.uploaded_by, user.email AS uploaded_by_email, \
                  image_assets.created_at",
        from: "image_assets LEFT JOIN user ON user.id = image_assets.uploaded_by",
        order: "image_assets.created_at DESC",
    };
    let (images, total): (Vec<ImageRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.contains(&["image_assets.r2_key"], filters.text("q"));
        })
        .await?;
    let here = filters.address(IMAGES, &["q"], paging);
    let content = html! {
        (filter_bar(IMAGES, filters, &[Field::Text { name: "q", label: "R2 key 검색", hint: "" }, Field::Size(paging)]))
        (table(
            &[
                column("ID"),
                column("R2 key").class("truncate"),
                column("Bucket"),
                column("MIME").class("mono"),
                column("Size").class("num"),
                column("WxH").class("nowrap"),
                column("Uploaded by"),
                column("Created").class("nowrap"),
                column(""),
            ],
            images.iter().map(|image| [
                mono(super::identity::short_id(&image.id)),
                mono(shortened(Some(&image.r2_key), 60)),
                cell(&image.bucket),
                cell(&image.mime_type),
                cell(bytes(image.size_bytes.into())),
                html! { (or_dash(image.width)) "×" (or_dash(image.height)) },
                or_dash(image.uploaded_by.as_deref().map(|id| user_link(id, image.uploaded_by_email.as_deref().unwrap_or(id)))),
                cell(time(image.created_at)),
                page.action(&Action {
                    path: format!("{IMAGES}/{}/delete", image.id),
                    label: "delete",
                    is_destructive: true,
                    return_to: Some(&here),
                    ..Action::default()
                }),
            ]),
            NO_DATA,
        ))
        (pagination(IMAGES, filters, &["q"], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Image Assets",
            subtitle: "R2 업로드된 이미지 자산",
            path: IMAGES,
            ..Heading::default()
        },
        &content,
    ))
}

async fn delete_image(
    _: AdminPage<resource::Image, action::Delete>,
    State(database): State<MySqlPool>,
    State(storage): State<Storage>,
    Id(id): Id<String>,
    form: Form,
) -> Result<Response> {
    let key = sqlx::query_scalar!("SELECT r2_key FROM image_assets WHERE id = ?", id)
        .fetch_optional(&database)
        .await?;
    if let Some(key) = key {
        storage.delete_quietly(&key).await;
        sqlx::query!("DELETE FROM image_assets WHERE id = ?", id).execute(&database).await?;
    }
    Ok(finish(form.return_to(Site::Admin, IMAGES), Ok(())))
}
