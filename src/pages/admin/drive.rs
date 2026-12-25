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
    drive::Drive,
    error::{AppError, Result},
    extract::Id,
    pages::{
        admin::identity::{short_id, user_link},
        format::{bytes, mono, or_dash, shortened, time},
        listing::Listing,
        page::{Action, AdminPage, Form, Heading, finish},
        widgets::{Field, NO_DATA, Tone, badge, cell, column, filter_bar, outcome, pagination, table},
    },
    time::Timestamp,
};

const ASSETS: &str = "/admin/drive/assets";
const FOLDERS: &str = "/admin/drive/folders";
const LOGS: &str = "/admin/drive/lifecycle-logs";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/drive/assets", get(assets))
        .route("/drive/assets/{id}/delete", post(delete))
        .route("/drive/folders", get(folders))
        .route("/drive/lifecycle-logs", get(logs))
}

#[derive(FromRow)]
struct AssetRow {
    id: i32,
    user_id: String,
    user_email: Option<String>,
    original_name: String,
    mime_type: String,
    size_bytes: i64,
    storage_tiers: String,
    upload_status: String,
    access_count: i32,
    last_viewed_at: Option<Timestamp>,
    created_at: Timestamp,
}

async fn assets(AdminPage(page, ..): AdminPage<resource::Drive, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(20, 100);
    let listing = Listing {
        columns: "cloud_assets.id, cloud_assets.user_id, user.email AS user_email, cloud_assets.original_name, cloud_assets.mime_type, \
                  cloud_assets.size_bytes, cloud_assets.storage_tiers, cloud_assets.upload_status, cloud_assets.access_count, \
                  cloud_assets.last_viewed_at, cloud_assets.created_at",
        from: "cloud_assets LEFT JOIN user ON user.id = cloud_assets.user_id",
        order: "cloud_assets.created_at DESC",
    };
    let (assets, total): (Vec<AssetRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.contains(&["cloud_assets.original_name"], filters.text("q"));
            conditions.equals("cloud_assets.storage_tiers", filters.text("tier").map(str::to_owned));
            conditions.equals("cloud_assets.upload_status", filters.text("status").map(str::to_owned));
            conditions.equals("cloud_assets.user_id", filters.text("userId").map(str::to_owned));
        })
        .await?;
    let content = html! {
        (filter_bar(ASSETS, filters, &[
            Field::Text { name: "q", label: "Filename 검색", hint: "" },
            Field::Text { name: "userId", label: "User ID", hint: "" },
            Field::Choice { name: "tier", label: "Tier", options: &[("", "전체"), ("L1", "L1"), ("L2", "L2"), ("L3", "L3")] },
            Field::Choice {
                name: "status",
                label: "Upload status",
                options: &[("", "전체"), ("ready", "ready"), ("uploading", "uploading"), ("failed", "failed")],
            },
            Field::Size(paging),
        ]))
        (table(
            &[
                column("ID").class("num"),
                column("User"),
                column("Original name").class("truncate"),
                column("MIME").class("mono"),
                column("Size").class("num"),
                column("Tier"),
                column("Status"),
                column("Access").class("num"),
                column("Last viewed").class("nowrap"),
                column("Created").class("nowrap"),
                column(""),
            ],
            assets.iter().map(|asset| [
                cell(asset.id),
                user_link(&asset.user_id, asset.user_email.as_ref().unwrap_or(&asset.user_id)),
                cell(shortened(Some(&asset.original_name), 60)),
                cell(&asset.mime_type),
                cell(bytes(asset.size_bytes)),
                badge(Tone::Outline, &asset.storage_tiers),
                outcome(&asset.upload_status),
                cell(asset.access_count),
                cell(time(asset.last_viewed_at)),
                cell(time(asset.created_at)),
                page.action(&Action {
                    path: format!("{ASSETS}/{}/delete", asset.id),
                    label: "delete",
                    is_destructive: true,
                    return_to: Some(ASSETS),
                    ..Action::default()
                }),
            ]),
            NO_DATA,
        ))
        (pagination(ASSETS, filters, &["q", "tier", "status", "userId"], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Drive Assets",
            subtitle: "드라이브에 업로드된 자산",
            path: ASSETS,
            ..Heading::default()
        },
        &content,
    ))
}

async fn delete(_: AdminPage<resource::Drive, action::Delete>, State(drive): State<Drive>, Id(id): Id, _: Form) -> Result<Response> {
    match drive.delete_asset_of_anyone(id).await {
        Ok(()) | Err(AppError::DriveAssetNotFound) => Ok(finish(ASSETS, Ok(()))),
        Err(error) => Err(error),
    }
}

#[derive(FromRow)]
struct FolderRow {
    id: String,
    user_id: String,
    user_email: Option<String>,
    parent_id: Option<String>,
    name: String,
    created_at: Timestamp,
}

async fn folders(AdminPage(page, ..): AdminPage<resource::Drive, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let paging = page.filters.paging(30, 200);
    let listing = Listing {
        columns: "drive_folders.id, drive_folders.user_id, user.email AS user_email, drive_folders.parent_id, drive_folders.name, \
                  drive_folders.created_at",
        from: "drive_folders LEFT JOIN user ON user.id = drive_folders.user_id",
        order: "drive_folders.created_at DESC",
    };
    let (folders, total): (Vec<FolderRow>, _) = listing.fetch(&database, paging, |_| {}).await?;
    let content = html! {
        (table(
            &[column("ID"), column("User"), column("Parent"), column("Name"), column("Created").class("nowrap")],
            folders.iter().map(|folder| [
                mono(short_id(&folder.id)),
                user_link(&folder.user_id, folder.user_email.as_ref().unwrap_or(&folder.user_id)),
                or_dash(folder.parent_id.as_deref().map(|id| mono(short_id(id)))),
                cell(&folder.name),
                cell(time(folder.created_at)),
            ]),
            NO_DATA,
        ))
        (pagination(FOLDERS, &page.filters, &[], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Drive Folders",
            subtitle: "드라이브 폴더 트리",
            path: FOLDERS,
            ..Heading::default()
        },
        &content,
    ))
}

#[derive(FromRow)]
struct LogRow {
    asset_id: i32,
    action: String,
    from_tier: String,
    to_tier: String,
    reason: String,
    created_at: Timestamp,
}

async fn logs(AdminPage(page, ..): AdminPage<resource::Drive, action::Read>, State(database): State<MySqlPool>) -> Result<Response> {
    let filters = &page.filters;
    let paging = filters.paging(30, 200);
    let listing = Listing {
        columns: "asset_id, action, from_tier, to_tier, reason, created_at",
        from: "storage_lifecycle_logs",
        order: "created_at DESC",
    };
    let (logs, total): (Vec<LogRow>, _) = listing
        .fetch(&database, paging, |conditions| {
            conditions.equals("asset_id", filters.number("assetId"));
        })
        .await?;
    let content = html! {
        (filter_bar(LOGS, filters, &[Field::Number { name: "assetId", label: "Asset ID" }, Field::Size(paging)]))
        (table(
            &[
                column("Time").class("nowrap"),
                column("Asset").class("num"),
                column("Action"),
                column("Tier").class("mono"),
                column("Reason").class("truncate"),
            ],
            logs.iter().map(|log| [
                cell(time(log.created_at)),
                cell(log.asset_id),
                badge(Tone::Secondary, &log.action),
                html! { (log.from_tier) " → " (log.to_tier) },
                cell(&log.reason),
            ]),
            NO_DATA,
        ))
        (pagination(LOGS, filters, &["assetId"], paging, total))
    };
    Ok(page.show(
        &Heading {
            title: "Drive Lifecycle Logs",
            subtitle: "스토리지 티어 이동 이력",
            path: LOGS,
            ..Heading::default()
        },
        &content,
    ))
}
