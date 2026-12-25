use axum::{
    Router,
    extract::{Path, State},
    response::Response,
    routing::{get, post},
};
use maud::html;
use percent_encoding::utf8_percent_encode;

use super::delete_button;
use crate::{
    AppState,
    drive::Drive,
    error::Result,
    extract::Id,
    pages::{
        format::{bytes, mono, or_dash, time},
        input::Input,
        page::{Action, Form, Heading, ManagePage, Problem, Site, finish},
        widgets::{Field, cell, column, filter_bar, pagination, stat, switch, table},
    },
    uri::COMPONENT,
};

const ASSETS: &str = "/manage/drive/assets";
const FOLDERS: &str = "/manage/drive/folders";
const SORT_KEYS: [&str; 3] = ["created", "name", "size"];
const SORT_ORDERS: [&str; 2] = ["desc", "asc"];

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/drive/assets", get(assets))
        .route("/drive/assets/{id}", get(asset))
        .route("/drive/assets/{id}/update", post(update_asset))
        .route("/drive/assets/{id}/delete", post(delete_asset))
        .route("/drive/folders", get(folders).post(create_folder))
        .route("/drive/folders/{id}/update", post(update_folder))
        .route("/drive/folders/{id}/delete", post(delete_folder))
}

async fn assets(ManagePage(mut page): ManagePage, State(drive): State<Drive>) -> Result<Response> {
    page.filters.restrict("sort", &SORT_KEYS);
    page.filters.restrict("order", &SORT_ORDERS);
    let filters = &page.filters;
    let paging = filters.paging(20, 100);
    let filter = Input::default()
        .with("page", paging.page)
        .with("limit", paging.size)
        .with("mimeType", filters.text("mimeType"))
        .with("folderId", filters.text("folderId"))
        .with("sort", filters.text("sort"))
        .with("order", filters.text("order"))
        .check();
    let filter = match filter {
        Ok(filter) => filter,
        Err(problem) => return Ok(finish(ASSETS, Err(problem))),
    };
    let ((assets, total), quota) = tokio::try_join!(drive.assets(&page.user.id, &filter), drive.quota(&page.user.id))?;
    let content = html! {
        div.cards-grid {
            (stat("Used", bytes(quota.used), None))
            (stat("Total", bytes(quota.total), None))
            (stat("Remaining", bytes(quota.remaining), None))
        }
        (filter_bar(ASSETS, filters, &[
            Field::Text { name: "mimeType", label: "MIME", hint: "" },
            Field::Text { name: "folderId", label: "Folder ID", hint: "" },
            Field::Choice { name: "sort", label: "Sort", options: &SORT_KEYS.map(|key| (key, key)) },
            Field::Choice { name: "order", label: "Order", options: &SORT_ORDERS.map(|order| (order, order)) },
            Field::Size(paging),
        ]))
        (table(
            &[
                column("Name").class("truncate"),
                column("MIME").class("mono"),
                column("Size").class("nowrap"),
                column("Tiers"),
                column("Public"),
                column("Created").class("nowrap"),
                column("공개토글"),
                column(""),
            ],
            assets.iter().map(|asset| [
                html! { a href={ (ASSETS) "/" (asset.id) } { (asset.original_name) } },
                cell(&asset.mime_type),
                cell(bytes(asset.size_bytes)),
                mono(or_dash(Some(&asset.storage_tiers).filter(|tiers| !tiers.is_empty()))),
                switch(asset.is_public, "Y", "N"),
                cell(time(asset.created_at)),
                page.action(&Action {
                    path: format!("{ASSETS}/{}/update", asset.id),
                    label: if asset.is_public { "비공개로" } else { "공개로" },
                    is_quiet: true,
                    fields: &[("isPublic", if asset.is_public { "false" } else { "true" })],
                    return_to: Some(ASSETS),
                    ..Action::default()
                }),
                delete_button(&page, ASSETS, asset.id, "삭제"),
            ]),
            "자산이 없습니다.",
        ))
        (pagination(ASSETS, filters, &["mimeType", "folderId", "sort", "order"], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Drive Assets",
            subtitle: "드라이브 자산",
            path: ASSETS,
            ..Heading::default()
        },
        &content,
    ))
}

async fn asset(ManagePage(page): ManagePage, State(drive): State<Drive>, Id(id): Id) -> Response {
    let asset = match drive.asset(id, &page.user.id, true).await {
        Ok(detail) => detail.asset,
        Err(error) => return finish(ASSETS, Err(error.into())),
    };
    let content = html! {
        div.card {
            dl.kv {
                dt { "ID" }
                dd.mono { (id) }
                dt { "MIME" }
                dd.mono { (asset.mime_type) }
                dt { "Size" }
                dd { (bytes(asset.size_bytes)) }
                dt { "Tiers" }
                dd.mono { (or_dash(Some(&asset.storage_tiers).filter(|tiers| !tiers.is_empty()))) }
                dt { "Public" }
                dd { (if asset.is_public { "Y" } else { "N" }) }
                dt { "Folder" }
                dd.mono { (or_dash(asset.folder_id.as_ref())) }
                dt { "Download" }
                dd { a.btn.sm.outline href={ "/api/drive/assets/" (id) "/download" } { "다운로드" } }
            }
        }
        div.card {
            h3.card-title-sm { "수정" }
            form.form-stack method="post" action={ (ASSETS) "/" (id) "/update" } {
                (page.csrf_field())
                input type="hidden" name="returnTo" value={ (ASSETS) "/" (id) };
                div.hstack.wrap {
                    div.field.field-grow {
                        label for="asset-name" { "Name" }
                        input #asset-name.input.input-block name="originalName" value=(asset.original_name) maxlength="255";
                    }
                    div.field.field-grow {
                        label for="asset-folder" { "Folder ID (비우면 루트)" }
                        input #asset-folder.input.input-block name="folderId" value=(asset.folder_id.as_deref().unwrap_or_default());
                    }
                    div.field {
                        label.checkbox-row for="asset-public" {
                            input #asset-public type="checkbox" name="isPublic" value="true" checked[asset.is_public];
                            "공개"
                        }
                    }
                }
                div { button.btn type="submit" { "저장" } }
            }
        }
        div.card { (delete_button(&page, ASSETS, id, "자산 삭제")) }
    };
    let heading = Heading {
        title: "Asset detail",
        subtitle: &asset.original_name,
        path: ASSETS,
        ..Heading::default()
    };
    page.show(&heading, &content)
}

/// Changes a file. The list only sends whether the file is public, so the folder is only changed when it was sent.
async fn update_asset(ManagePage(page): ManagePage, State(drive): State<Drive>, Id(id): Id, form: Form) -> Response {
    let changes = Input::default()
        .with("originalName", form.text("originalName"))
        .with("isPublic", form.is_checked("isPublic"))
        .with_some("folderId", form.raw("folderId").map(|_| form.text("folderId")))
        .check();
    let outcome = match changes {
        Ok(changes) => drive
            .change_asset(id, &page.user.id, changes)
            .await
            .map(drop)
            .map_err(Problem::from),
        Err(problem) => Err(problem),
    };
    finish(form.return_to(Site::Manage, ASSETS), outcome)
}

async fn delete_asset(ManagePage(page): ManagePage, State(drive): State<Drive>, Id(id): Id, form: Form) -> Response {
    let deleted = drive.delete_asset(id, &page.user.id).await;
    finish(form.return_to(Site::Manage, ASSETS), deleted.map_err(Problem::from))
}

/// The page with the folders inside another one.
fn folder_path(parent_id: Option<&str>) -> String {
    match parent_id {
        Some(id) => format!("{FOLDERS}?parentId={}", utf8_percent_encode(id, COMPONENT)),
        None => FOLDERS.to_owned(),
    }
}

async fn folders(ManagePage(page): ManagePage, State(drive): State<Drive>) -> Response {
    let parent_id = page.filters.text("parentId");
    let folders = match drive.folders(&page.user.id, parent_id).await {
        Ok(folders) => folders,
        Err(error) => return finish(FOLDERS, Err(error.into())),
    };
    let here = folder_path(parent_id);
    let shown_parent = parent_id.unwrap_or_default();
    let content = html! {
        div.card {
            h3.card-title-sm { "새 폴더" }
            form.form-inline method="post" action=(FOLDERS) {
                (page.csrf_field())
                input type="hidden" name="returnParentId" value=(shown_parent);
                div.field.field-grow {
                    label for="folder-name" { "Name" }
                    input #folder-name.input.input-block name="name" required maxlength="255";
                }
                div.field.field-grow {
                    label for="folder-parent" { "Parent ID (선택)" }
                    input #folder-parent.input.input-block name="parentId" value=(shown_parent);
                }
                button.btn type="submit" { "생성" }
            }
            @if let Some(id) = parent_id {
                p.text-muted.mt-sm {
                    "현재 상위: " (mono(id)) " · " a href=(FOLDERS) { "루트로" }
                }
            }
        }
        (table(
            &[column("Name"), column("ID").class("truncate"), column("Created").class("nowrap"), column("수정"), column("")],
            folders.iter().map(|folder| [
                html! { a href=(folder_path(Some(&folder.id))) { (folder.name) } },
                mono(&folder.id),
                cell(time(folder.created_at)),
                html! {
                    form.form-inline method="post" action={ (FOLDERS) "/" (folder.id) "/update" } {
                        (page.csrf_field())
                        input type="hidden" name="returnParentId" value=(shown_parent);
                        input.input name="name" value=(folder.name) placeholder="이름";
                        input.input name="parentId" value=(folder.parent_id.as_deref().unwrap_or_default()) placeholder="상위 ID";
                        button.btn.sm.outline type="submit" { "저장" }
                    }
                },
                page.action(&Action {
                    path: format!("{FOLDERS}/{}/delete", folder.id),
                    label: "삭제",
                    is_destructive: true,
                    fields: &[("returnParentId", shown_parent)],
                    return_to: Some(&here),
                    ..Action::default()
                }),
            ]),
            "폴더가 없습니다.",
        ))
    };
    page.show(
        &Heading {
            title: "Drive Folders",
            subtitle: "드라이브 폴더",
            path: FOLDERS,
            ..Heading::default()
        },
        &content,
    )
}

async fn create_folder(ManagePage(page): ManagePage, State(drive): State<Drive>, form: Form) -> Response {
    let new = Input::default()
        .with("name", form.text("name"))
        .with("parentId", form.text("parentId"))
        .check();
    let outcome = match new {
        Ok(new) => drive.create_folder(page.user.id, new).await.map(drop).map_err(Problem::from),
        Err(problem) => Err(problem),
    };
    finish(&folder_path(form.text("returnParentId")), outcome)
}

async fn update_folder(ManagePage(page): ManagePage, State(drive): State<Drive>, Path(id): Path<String>, form: Form) -> Response {
    let changes = Input::default()
        .with("name", form.text("name"))
        .with("parentId", form.text("parentId"))
        .check();
    let outcome = match changes {
        Ok(changes) => drive
            .change_folder(&id, &page.user.id, changes)
            .await
            .map(drop)
            .map_err(Problem::from),
        Err(problem) => Err(problem),
    };
    finish(&folder_path(form.text("returnParentId")), outcome)
}

async fn delete_folder(ManagePage(page): ManagePage, State(drive): State<Drive>, Path(id): Path<String>, form: Form) -> Response {
    let deleted = drive.delete_folder(&id, &page.user.id).await;
    finish(&folder_path(form.text("returnParentId")), deleted.map(drop).map_err(Problem::from))
}
