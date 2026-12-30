mod ai;
mod capabilities;
mod community;
mod developer_api;
mod me;
mod profile;
mod report;
mod request;
#[cfg(test)]
mod tests;
mod tokens;
mod trips;
mod upload;
mod user_state;
mod visitor;

use axum::{
    Router,
    extract::DefaultBodyLimit,
    routing::{delete, get, patch, post, put},
};

use futures_util::FutureExt;

use super::site_auth;
use crate::{
    AppState,
    domain::Domain,
    error::AppError,
    jobs::{DAILY, Job, to_result},
    trip::{Change, Trip, answer, count_expired_keys, remove_expired_keys},
};

/// Whether every address is there. Until then the application cannot be switched on, because clients take a missing one for an answer.
pub const IS_COMPLETE: bool = true;

/// Work that is started at certain times.
pub const JOBS: [Job; 3] = [
    Job {
        domain: Domain::Trip,
        name: "run-ai-jobs",
        // The server does this itself. The job stays until no crontab asks for it anymore, which would fill the log with failures.
        overdue_after: None,
        run: |state| async move { to_result(state.apps.trip.run_waiting_ai_jobs().await?) }.boxed(),
        preview: |state| async move { to_result(state.apps.trip.count_waiting_ai_jobs().await?) }.boxed(),
    },
    Job {
        domain: Domain::Trip,
        name: "purge-keys",
        overdue_after: DAILY,
        run: |state| async move { to_result(remove_expired_keys(&state.app_databases.jobs).await?) }.boxed(),
        preview: |state| async move { to_result(count_expired_keys(&state.app_databases.jobs).await?) }.boxed(),
    },
    Job {
        domain: Domain::Trip,
        name: "purge-pictures",
        overdue_after: DAILY,
        run: |state| async move { to_result(state.apps.trip.purge_pictures().await?) }.boxed(),
        preview: |state| async move { to_result(state.apps.trip.preview_picture_purge().await?) }.boxed(),
    },
];

pub fn router(_state: &AppState) -> Router<AppState> {
    Router::new()
        .route("/auth/start", get(site_auth::start::<Trip>))
        .route("/auth/get-session", get(site_auth::show_session::<Trip>))
        .route("/auth/sign-out", post(site_auth::sign_out::<Trip>))
        .route("/capabilities", get(capabilities::show))
        .route("/me/welcome", post(me::welcome))
        .route("/me/consent", put(me::renew_consent))
        .route("/me/invites/accept", post(me::accept_invites))
        .route("/me/invites/waiting", get(me::waiting_invites))
        .route("/me/profile", get(profile::settings).patch(profile::update))
        .route("/me/username", put(profile::change_username))
        .route("/me/blocks", get(profile::blocks))
        .route("/me/blocks/{user_id}", put(profile::block).delete(profile::unblock))
        .route("/profiles/{username}", get(profile::show))
        .route("/profiles/{username}/posts", get(profile::posts))
        .route("/profiles/{username}/trips", get(profile::trips))
        .route("/profiles/{username}/liked-trips", get(profile::liked_trips))
        .route("/home", get(community::home))
        .route("/sitemap", get(community::sitemap))
        .route("/boards", get(community::boards))
        .route("/boards/{key}", get(community::board))
        .route("/posts", get(community::posts).post(community::create_post))
        .route(
            "/posts/{id}",
            get(community::post).patch(community::update_post).delete(community::delete_post),
        )
        .route("/posts/{id}/view", post(community::view_post))
        .route("/posts/{id}/like", get(community::post_likes).put(community::set_post_like))
        .route("/posts/{id}/comments", get(community::comments).post(community::create_comment))
        .route("/posts/{id}/accepted-comment", put(community::accept_comment))
        .route("/comments/{id}", patch(community::update_comment).delete(community::delete_comment))
        .route("/reports", post(report::submit))
        .route("/admin/reports", get(report::list))
        .route("/admin/reports/{id}/hide", post(report::hide))
        .route("/admin/reports/{id}/dismiss", post(report::dismiss))
        .route("/admin/reports/{id}/ban", post(report::ban_reported))
        .route("/admin/reports/{id}/reopen", post(report::reopen))
        .route("/admin/posts/removed", get(report::removed_posts))
        .route("/admin/posts/{id}/restore", post(report::restore_post))
        .route("/admin/users/{user_id}/ban", put(report::ban).delete(report::unban))
        .route(
            "/uploads",
            post(upload::create).layer(DefaultBodyLimit::max(upload::MAX_BODY_BYTES)),
        )
        .route("/trips", get(trips::list).post(trips::create))
        .route("/trips/from-template", post(trips::create_from_template))
        .route("/trips/favorites", get(trips::favorites))
        .route("/trips/{id}", get(trips::show).delete(trips::remove))
        .route("/trips/{id}/template", get(trips::template))
        .route("/trips/{id}/content", put(trips::replace_content))
        .route("/trips/{id}/basics", put(trips::save(Change::basics)))
        .route("/trips/{id}/flights", put(trips::save(Change::flights)))
        .route("/trips/{id}/lodgings", put(trips::save(Change::lodgings)))
        .route("/trips/{id}/sidebar", put(trips::save(Change::sidebar)))
        .route("/trips/{id}/bookings", put(trips::save(Change::bookings)))
        .route("/trips/{id}/info-sections", put(trips::save(Change::info_sections)))
        .route("/trips/{id}/schedule-kinds", put(trips::save(Change::schedule_kinds)))
        .route("/trips/{id}/days", put(trips::save_day))
        .route("/trips/{id}/days/{day_id}", delete(trips::remove_day))
        .route("/trips/{id}/day-order", put(trips::reorder_days))
        .route("/trips/{id}/share", put(trips::share))
        .route("/trips/{id}/like", get(trips::likes).put(trips::set_like))
        .route("/trips/{id}/favorite", put(trips::set_favorite))
        .route("/trips/{id}/members", get(trips::members).post(trips::invite))
        .route(
            "/trips/{id}/members/{user_id}",
            patch(trips::change_role).delete(trips::remove_member),
        )
        .route("/trips/{id}/invites/{invite_id}", delete(trips::remove_invite))
        .route("/trips/{id}/user-state", get(user_state::show))
        .route("/trips/{id}/schedule-items/{item_id}/check", put(user_state::check_schedule_item))
        .route("/trips/{id}/bookings/{booking_id}/check", put(user_state::check_booking))
        .route("/trips/{id}/days/{day_id}/checks", delete(user_state::reset_day_checks))
        .route("/trips/{id}/days/{day_id}/memo", put(user_state::save_memo))
        .route("/shared/{slug}", get(trips::shared))
        .route("/explore", get(trips::explore))
        .route("/ai/keys", get(ai::keys))
        .route("/ai/keys/{provider}", put(ai::save_key).delete(ai::remove_key))
        .route("/ai/models", get(ai::models))
        .route("/ai/conversations/{id}", get(ai::conversation))
        .route("/ai/jobs", post(ai::create_job))
        .route("/ai/jobs/{id}/retry", post(ai::retry_job))
        .route("/ai/proposals/{id}/decision", post(ai::decide_proposal))
        .route("/ai/proposals/{id}/apply", post(ai::apply_proposal))
        .route("/developer-tokens", get(tokens::list).post(tokens::create))
        .route("/developer-tokens/{id}", delete(tokens::revoke))
        .fallback(async || answer(AppError::NotFound))
        .method_not_allowed_fallback(async || answer(AppError::MethodNotAllowed))
        // Programs prove who they are with a token, which no browser sends on its own.
        .nest("/v1", developer_api::router())
}
