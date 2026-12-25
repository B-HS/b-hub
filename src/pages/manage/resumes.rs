use axum::{
    Router,
    extract::State,
    response::Response,
    routing::{get, post},
};
use maud::html;
use serde_json::Value;

use super::delete_button;
use crate::{
    AppState,
    error::Result,
    extract::Id,
    pages::{
        format::time,
        input::Input,
        page::{Form, Heading, ManagePage, Problem, finish},
        widgets::{Field, Tone, badge, cell, column, filter_bar, pagination, switch, table},
    },
    resume::{BasedOn, Resumes},
};

const RESUMES: &str = "/manage/resume";
const TYPES: [&str; 3] = ["resume", "cv", "web"];
const TYPE_FILTER: [(&str, &str); 4] = [("", "전체"), ("resume", "resume"), ("cv", "cv"), ("web", "web")];

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/resume", get(list).post(create))
        .route("/resume/{id}", get(show))
        .route("/resume/{id}/update", post(update))
        .route("/resume/{id}/delete", post(delete))
}

async fn list(ManagePage(page): ManagePage, State(resumes): State<Resumes>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(20, 50);
    let filter = Input::default()
        .with_some("type", filters.text("type").filter(|kind| TYPES.contains(kind)))
        .with("page", paging.page)
        .with("limit", paging.size)
        .check();
    let (resumes, total) = match filter {
        Ok(filter) => resumes.list(&page.user.id, &filter).await?,
        Err(problem) => return Ok(finish(RESUMES, Err(problem))),
    };
    let content = html! {
        div.card {
            h3.card-title-sm { "새 이력서" }
            form.form-stack method="post" action=(RESUMES) {
                (page.csrf_field())
                div.hstack.wrap {
                    div.field {
                        label for="resume-type" { "Type" }
                        select #resume-type.select name="type" {
                            @for kind in TYPES { option value=(kind) { (kind) } }
                        }
                    }
                    div.field.field-grow {
                        label for="resume-title" { "Title" }
                        input #resume-title.input.input-block name="title" required maxlength="255";
                    }
                    div.field {
                        label.checkbox-row for="resume-public" {
                            input #resume-public type="checkbox" name="isPublic" value="true";
                            "공개"
                        }
                    }
                }
                div.field {
                    label for="resume-data" { "Data (JSON)" }
                    textarea #resume-data.input.input-block.mono name="data" rows="8" placeholder="{ ... }" {}
                }
                div { button.btn type="submit" { "생성" } }
            }
            p.text-muted.mt-sm { "Data 는 선택한 type 의 스키마에 맞는 JSON 이어야 합니다." }
        }
        (filter_bar(RESUMES, filters, &[Field::Choice { name: "type", label: "Type", options: &TYPE_FILTER }, Field::Size(paging)]))
        (table(
            &[column("Title"), column("Type"), column("Public"), column("Updated").class("nowrap"), column("")],
            resumes.iter().map(|resume| [
                html! { a href={ (RESUMES) "/" (resume.id) } { (resume.title) } },
                badge(Tone::Secondary, &resume.r#type),
                switch(resume.is_public, "Y", "N"),
                cell(time(resume.updated_at)),
                delete_button(&page, RESUMES, resume.id, "삭제"),
            ]),
            "이력서가 없습니다.",
        ))
        (pagination(RESUMES, filters, &["type"], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Resumes",
            subtitle: "이력서 관리",
            path: RESUMES,
            ..Heading::default()
        },
        &content,
    ))
}

/// Reads the content of a resume, which people enter as JSON.
fn entered_data(form: &Form) -> Result<Option<Value>, Problem> {
    form.text("data")
        .map(serde_json::from_str)
        .transpose()
        .map_err(|_| Problem::Validation)
}

async fn create(ManagePage(page): ManagePage, State(resumes): State<Resumes>, form: Form) -> Response {
    let new = entered_data(&form).and_then(|data| {
        Input::default()
            .with("type", form.text("type"))
            .with("title", form.text("title"))
            .with("isPublic", form.is_checked("isPublic"))
            .with_some("data", data)
            .check()
    });
    let outcome = match new {
        Ok(new) => resumes.create(&page.user.id, new).await.map(drop).map_err(Problem::from),
        Err(problem) => Err(problem),
    };
    finish(RESUMES, outcome)
}

async fn show(ManagePage(page): ManagePage, State(resumes): State<Resumes>, Id(id): Id) -> Response {
    let resume = match resumes.find(id, &page.user.id).await {
        Ok(resume) => resume,
        Err(error) => return finish(RESUMES, Err(error.into())),
    };
    let content = html! {
        div.card {
            h3.card-title-sm { "수정" }
            form.form-stack method="post" action={ (RESUMES) "/" (id) "/update" } {
                (page.csrf_field())
                div.hstack.wrap {
                    div.field.field-grow {
                        label for="resume-edit-title" { "Title" }
                        input #resume-edit-title.input.input-block name="title" value=(resume.title) maxlength="255";
                    }
                    div.field {
                        label.checkbox-row for="resume-edit-public" {
                            input #resume-edit-public type="checkbox" name="isPublic" value="true" checked[resume.is_public];
                            "공개"
                        }
                    }
                }
                div.field {
                    label for="resume-edit-data" { "Data (JSON, 비우면 유지)" }
                    textarea #resume-edit-data.input.input-block.mono name="data" rows="10" { (format!("{:#}", resume.data)) }
                }
                div { button.btn type="submit" { "저장" } }
            }
        }
        div.card { (delete_button(&page, RESUMES, id, "이력서 삭제")) }
    };
    let heading = Heading {
        title: "Resume detail",
        subtitle: &resume.title,
        path: RESUMES,
        ..Heading::default()
    };
    page.show(&heading, &content)
}

async fn update(ManagePage(page): ManagePage, State(resumes): State<Resumes>, Id(id): Id, form: Form) -> Response {
    let changes = entered_data(&form).and_then(|data| {
        Input::default()
            .with_some("title", form.text("title"))
            .with("isPublic", form.is_checked("isPublic"))
            .with_some("data", data)
            .check()
    });
    let outcome = match changes {
        Ok(changes) => {
            let updated = resumes.update(id, &page.user.id, changes, &BasedOn::default()).await;
            updated.map(drop).map_err(Problem::from)
        }
        Err(problem) => Err(problem),
    };
    finish(&format!("{RESUMES}/{id}"), outcome)
}

async fn delete(ManagePage(page): ManagePage, State(resumes): State<Resumes>, Id(id): Id, _: Form) -> Response {
    finish(RESUMES, resumes.delete(id, &page.user.id).await.map_err(Problem::from))
}
