use axum::{
    Router,
    extract::State,
    response::Response,
    routing::{get, post},
};
use maud::html;
use sqlx::{FromRow, MySqlPool};

use crate::{
    AppState,
    access::{action, resource},
    error::{AppError, Result},
    extract::Id,
    pages::{
        admin::identity::user_link,
        format::time,
        listing::Listing,
        page::{Action, AdminPage, Form, Heading, Site, finish},
        widgets::{Field, NO_DATA, Tone, badge, cell, column, filter_bar, pagination, table, yes_no},
    },
    time::Timestamp,
};

const RESUMES: &str = "/admin/resumes";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/resumes", get(resumes))
        .route("/resumes/{id}", get(resume))
        .route("/resumes/{id}/visibility", post(toggle))
        .route("/resumes/{id}/delete", post(delete))
}

#[derive(FromRow)]
struct ResumeRow {
    id: i32,
    user_id: String,
    user_email: Option<String>,
    kind: String,
    title: String,
    is_public: bool,
    created_at: Timestamp,
}

async fn resumes(AdminPage(page, ..): AdminPage<resource::Resume, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(20, 100);
    let listing = Listing {
        columns: "resumes.id, resumes.user_id, user.email AS user_email, resumes.type AS kind, resumes.title, resumes.is_public, \
                  resumes.created_at",
        from: "resumes LEFT JOIN user ON user.id = resumes.user_id",
        order: "resumes.created_at DESC",
    };
    let (resumes, total): (Vec<ResumeRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.contains(&["resumes.title"], filters.text("q"));
        })
        .await?;
    let action = |id: i32, name: &str, label| {
        page.action(&Action {
            path: format!("{RESUMES}/{id}/{name}"),
            label,
            is_destructive: name == "delete",
            return_to: Some(RESUMES),
            ..Action::default()
        })
    };
    let content = html! {
        (filter_bar(RESUMES, filters, &[Field::Text { name: "q", label: "Title 검색", hint: "" }, Field::Size(paging)]))
        (table(
            &[
                column("ID").class("num"),
                column("User"),
                column("Type"),
                column("Title").class("truncate"),
                column("Visibility"),
                column("작성일").class("nowrap"),
                column(""),
            ],
            resumes.iter().map(|resume| [
                html! { a href={ (RESUMES) "/" (resume.id) } { (resume.id) } },
                user_link(&resume.user_id, resume.user_email.as_ref().unwrap_or(&resume.user_id)),
                badge(Tone::Secondary, &resume.kind),
                cell(&resume.title),
                if resume.is_public { badge(Tone::Success, "public") } else { badge(Tone::Muted, "private") },
                cell(time(resume.created_at)),
                html! {
                    div.row-actions {
                        (action(resume.id, "visibility", if resume.is_public { "비공개로" } else { "공개로" }))
                        (action(resume.id, "delete", "delete"))
                    }
                },
            ]),
            NO_DATA,
        ))
        (pagination(RESUMES, filters, &["q"], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Resumes",
            subtitle: "이력서 데이터",
            path: RESUMES,
            ..Heading::default()
        },
        &content,
    ))
}

async fn resume(
    AdminPage(page, ..): AdminPage<resource::Resume, action::Read>,
    State(database): State<MySqlPool>,
    Id(id): Id,
) -> Result<Response> {
    let resume = sqlx::query!(
        "
        SELECT user_id, type AS kind, title, JSON_PRETTY(data) AS `data!: String`, is_public AS `is_public: bool`,
            created_at AS `created_at: Timestamp`, updated_at AS `updated_at: Timestamp`
        FROM resumes
        WHERE id = ?
        ",
        id
    )
    .fetch_optional(&database)
    .await?
    .ok_or(AppError::NotFound)?;
    let content = html! {
        div.card {
            dl.kv {
                dt { "ID" }
                dd.mono { (id) }
                dt { "User" }
                dd { (user_link(&resume.user_id, &resume.user_id)) }
                dt { "Type" }
                dd { (resume.kind) }
                dt { "Public" }
                dd { (yes_no(resume.is_public)) }
                dt { "Created" }
                dd { (time(resume.created_at)) }
                dt { "Updated" }
                dd { (time(resume.updated_at)) }
            }
        }
        div.card {
            h3.card-title-sm { "Data" }
            pre.data-pre { (resume.data) }
        }
    };
    let heading = Heading {
        title: &resume.title,
        subtitle: "Resume detail (JSON)",
        path: RESUMES,
        parents: &[("/admin", "Admin"), (RESUMES, "Resumes")],
        ..Heading::default()
    };
    Ok(page.show(&heading, &content))
}

async fn toggle(
    _: AdminPage<resource::Resume, action::Write>,
    State(database): State<MySqlPool>,
    Id(id): Id,
    form: Form,
) -> Result<Response> {
    sqlx::query!(
        "UPDATE resumes SET is_public = NOT is_public, updated_at = ? WHERE id = ?",
        Timestamp::now(),
        id
    )
    .execute(&database)
    .await?;
    Ok(finish(form.return_to(Site::Admin, RESUMES), Ok(())))
}

async fn delete(
    _: AdminPage<resource::Resume, action::Delete>,
    State(database): State<MySqlPool>,
    Id(id): Id,
    form: Form,
) -> Result<Response> {
    sqlx::query!("DELETE FROM resumes WHERE id = ?", id).execute(&database).await?;
    Ok(finish(form.return_to(Site::Admin, RESUMES), Ok(())))
}
