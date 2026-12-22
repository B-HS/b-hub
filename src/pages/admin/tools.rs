use axum::{
    Router,
    extract::State,
    response::Response,
    routing::{get, post},
};
use maud::{Html, html};

use crate::{
    AppState,
    access::{action, resource},
    blog::{Blog, Direction, ToolContent, ToolRow},
    error::Result,
    extract::Id,
    pages::{
        format::{mono, shortened},
        page::{Action, AdminPage, Form, Heading, Page, Problem, finish},
        widgets::{NO_DATA, cell, column, table, visibility},
    },
};

const TOOLS: &str = "/admin/blog/tools";
const DEFAULT_SECTION: &str = "tools";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/blog/tools", get(tools).post(create))
        .route("/blog/tools/{id}/edit", get(edit))
        .route("/blog/tools/{id}/update", post(update))
        .route("/blog/tools/{id}/up", post(move_up))
        .route("/blog/tools/{id}/down", post(move_down))
        .route("/blog/tools/{id}/hide", post(toggle))
        .route("/blog/tools/{id}/delete", post(delete))
}

fn fields(tool: Option<&ToolRow>) -> Html {
    let value = |read: fn(&ToolRow) -> &str| tool.map(read).unwrap_or_default();
    let options = |names: &[&str], chosen: Option<&str>| {
        html! {
            @for name in names { option value=(name) selected[chosen == Some(name)] { (name) } }
        }
    };
    let section = tool.map_or(DEFAULT_SECTION, |tool| &tool.section);
    html! {
        div.field {
            label for="tool-slug" { "Slug" }
            input #tool-slug.input name="slug" value=(value(|tool| &tool.slug)) pattern="[a-z0-9-]{1,50}" maxlength="50" required;
        }
        div.field {
            label for="tool-section" { "Section" }
            select #tool-section.select name="section" { (options(&ToolContent::SECTIONS, Some(section))) }
        }
        div.field.field-grow {
            label for="tool-label" { "Label" }
            input #tool-label.input.input-block name="label" value=(value(|tool| &tool.label)) maxlength="100" required;
        }
        div.field.field-grow {
            label for="tool-href" { "URL (https, about 은 mailto 가능)" }
            input #tool-href.input.input-block name="href" type="url" value=(value(|tool| &tool.href))
                placeholder="https://example.com" maxlength="500" required;
        }
        div.field {
            label for="tool-icon" { "Icon" }
            select #tool-icon.select name="icon" { (options(ToolContent::ICONS, tool.map(|tool| tool.icon.as_str()))) }
        }
    }
}

async fn tools(AdminPage(page, ..): AdminPage<resource::Site, action::Read>, State(blog): State<Blog>) -> Result<Response> {
    let tools = blog.tool_rows().await?;
    let is_neighbor = |index: Option<usize>, section: &str| {
        index
            .and_then(|index| tools.get(index))
            .is_some_and(|neighbor| neighbor.section == section)
    };
    let content = html! {
        div.card {
            h3.card-title-sm { "새 툴" }
            form.form-inline method="post" action=(TOOLS) {
                (page.csrf_field())
                (fields(None))
                button.btn type="submit" { "추가" }
            }
        }
        (table(
            &[
                column("ID").class("num"),
                column("Section"),
                column("Order").class("num"),
                column("Slug"),
                column("Label"),
                column("URL").class("truncate"),
                column("Icon"),
                column("Hidden"),
                column(""),
            ],
            tools.iter().enumerate().map(|(index, tool)| [
                cell(tool.id),
                mono(&tool.section),
                cell(tool.sort_order),
                mono(&tool.slug),
                cell(&tool.label),
                mono(shortened(Some(&tool.href), 60)),
                mono(&tool.icon),
                visibility(tool.is_hide),
                actions(
                    &page,
                    tool,
                    is_neighbor(index.checked_sub(1), &tool.section),
                    is_neighbor(Some(index + 1), &tool.section),
                ),
            ]),
            NO_DATA,
        ))
    };
    Ok(page.show(
        &Heading {
            title: "Tools",
            subtitle: "블로그 소개(about) · TOOLS 링크 관리",
            path: TOOLS,
            ..Heading::default()
        },
        &content,
    ))
}

fn actions(page: &Page, tool: &ToolRow, can_go_up: bool, can_go_down: bool) -> Html {
    let action = |name: &str, label| {
        page.action(&Action {
            path: format!("{TOOLS}/{}/{name}", tool.id),
            label,
            is_destructive: name == "delete",
            ..Action::default()
        })
    };
    html! {
        div.row-actions {
            @if can_go_up { (action("up", "up")) }
            @if can_go_down { (action("down", "down")) }
            a.btn.sm.outline href={ (TOOLS) "/" (tool.id) "/edit" } { "edit" }
            (action("hide", if tool.is_hide { "show" } else { "hide" }))
            (action("delete", "delete"))
        }
    }
}

fn entered(form: &Form) -> Option<ToolContent> {
    let field = |name| form.text(name).unwrap_or_default();
    ToolContent::new(field("slug"), field("section"), field("label"), field("href"), field("icon"))
}

async fn create(_: AdminPage<resource::Site, action::Write>, State(blog): State<Blog>, form: Form) -> Response {
    let Some(tool) = entered(&form) else {
        return finish(TOOLS, Err(Problem::Validation));
    };
    finish(TOOLS, blog.create_tool(&tool).await.map_err(Problem::from))
}

async fn edit(AdminPage(page, ..): AdminPage<resource::Site, action::Read>, State(blog): State<Blog>, Id(id): Id) -> Response {
    let tool = match blog.tool_row(id).await {
        Ok(tool) => tool,
        Err(error) => return finish(TOOLS, Err(error.into())),
    };
    let content = html! {
        div.card {
            h3.card-title-sm { "툴 수정" }
            form.form-inline method="post" action={ (TOOLS) "/" (tool.id) "/update" } {
                (page.csrf_field())
                (fields(Some(&tool)))
                button.btn type="submit" { "저장" }
                a.btn.outline href=(TOOLS) { "취소" }
            }
        }
    };
    let heading = Heading {
        title: &format!("Tool #{}", tool.id),
        subtitle: &tool.label,
        path: TOOLS,
        parents: &[(TOOLS, "Tools")],
        name: Some(&tool.slug),
    };
    page.show(&heading, &content)
}

async fn update(_: AdminPage<resource::Site, action::Write>, State(blog): State<Blog>, Id(id): Id, form: Form) -> Response {
    let edit_path = format!("{TOOLS}/{id}/edit");
    let Some(tool) = entered(&form) else {
        return finish(&edit_path, Err(Problem::Validation));
    };
    match blog.update_tool(id, &tool).await.map_err(Problem::from) {
        Err(Problem::Conflict) => finish(&edit_path, Err(Problem::Conflict)),
        outcome => finish(TOOLS, outcome),
    }
}

async fn move_up(_: AdminPage<resource::Site, action::Write>, State(blog): State<Blog>, Id(id): Id, _: Form) -> Result<Response> {
    blog.move_tool(id, Direction::Up).await?;
    Ok(finish(TOOLS, Ok(())))
}

async fn move_down(_: AdminPage<resource::Site, action::Write>, State(blog): State<Blog>, Id(id): Id, _: Form) -> Result<Response> {
    blog.move_tool(id, Direction::Down).await?;
    Ok(finish(TOOLS, Ok(())))
}

async fn toggle(_: AdminPage<resource::Site, action::Write>, State(blog): State<Blog>, Id(id): Id, _: Form) -> Result<Response> {
    blog.toggle_tool(id).await?;
    Ok(finish(TOOLS, Ok(())))
}

async fn delete(_: AdminPage<resource::Site, action::Delete>, State(blog): State<Blog>, Id(id): Id, _: Form) -> Result<Response> {
    blog.delete_tool(id).await?;
    Ok(finish(TOOLS, Ok(())))
}
