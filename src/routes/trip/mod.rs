mod capabilities;
mod community;
mod me;
mod profile;
mod report;
mod request;
#[cfg(test)]
mod tests;
mod trips;
mod upload;
mod user_state;
mod visitor;

use axum::{
    Router,
    extract::DefaultBodyLimit,
    routing::{delete, get, patch, post, put},
};

use super::site_auth;
use crate::{
    AppState,
    error::AppError,
    jobs::Job,
    trip::{Change, Trip, answer},
};

/// Whether every address is there. Until then the application cannot be switched on, because clients take a missing one for an answer.
pub const IS_COMPLETE: bool = true;

/// Work that is started at certain times.
pub const JOBS: [Job; 0] = [];

pub fn router(_state: &AppState) -> Router<AppState> {
    Router::new()
        .route("/auth/start", get(site_auth::start::<Trip>))
        .route("/auth/get-session", get(site_auth::show_session::<Trip>))
        .route("/auth/sign-out", post(site_auth::sign_out::<Trip>))
        .route("/capabilities", get(capabilities::show))
        .route("/me/welcome", post(me::welcome))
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
        .route("/comments/{id}", delete(community::delete_comment))
        .route("/reports", post(report::submit))
        .route("/admin/reports", get(report::list))
        .route("/admin/reports/{id}/hide", post(report::hide))
        .route("/admin/reports/{id}/dismiss", post(report::dismiss))
        .route("/admin/reports/{id}/ban", post(report::ban_reported))
        .route("/admin/reports/{id}/reopen", post(report::reopen))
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
        .fallback(async || answer(AppError::NotFound))
        .method_not_allowed_fallback(async || answer(AppError::MethodNotAllowed))
}
