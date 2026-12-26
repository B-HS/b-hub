mod ai;
mod developer_api;
mod request;
#[cfg(test)]
mod tests;
mod tokens;
mod trips;
mod user_state;
mod visitor;

use axum::{
    Router,
    middleware::from_fn_with_state,
    routing::{delete, get, patch, post, put},
};

use crate::{
    AppState,
    error::AppError,
    trip::{Change, answer},
};

pub fn router(state: &AppState) -> Router<AppState> {
    Router::new()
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
        .layer(from_fn_with_state(state.clone(), visitor::refuse_foreign_sites))
        // Programs prove who they are with a token, which no browser sends on its own.
        .nest("/v1", developer_api::router())
}
