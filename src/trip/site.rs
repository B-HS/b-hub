//! How the sign-in that the site shares with the hub works together with the profiles.

use axum::response::{IntoResponse, Response};
use serde::Serialize;

use super::{Trip, TripError, answer};
use crate::{
    access::Resource,
    error::{AppError, Result},
    site::{Refusal, Site, SiteApp},
    site_session::{SignedIn, Visitor},
    time::Timestamp,
};

/// Whoever is signed in, with the names that better-auth gave everything.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUser {
    id: String,
    name: String,
    email: String,
    email_verified: bool,
    image: Option<String>,
    created_at: Timestamp,
    updated_at: Timestamp,
    username: Option<String>,
    display_username: Option<String>,
    role: &'static str,
    /// Missing as long as somebody has not agreed to the terms. Until then they can only look.
    has_profile: bool,
    /// Whether they have agreed to the terms and the policy as they are now. Those who have not can only look as well.
    has_agreed: bool,
}

impl SiteApp for Trip {
    const SITE: Site = Site::Trip;
    /// The server of the site passes on what its visitors do.
    const ALLOWS_MISSING_ORIGIN: bool = true;
    type Shown = SessionUser;

    async fn show(&self, signed_in: &SignedIn) -> Result<Option<SessionUser>> {
        let SignedIn::Hub(visitor) = signed_in else {
            return Ok(None);
        };
        let profile = self.profile(&visitor.user.id).await?;
        if profile.as_ref().is_some_and(|profile| profile.is_banned) {
            return Ok(None);
        }
        let user = &visitor.user;
        let shown = SessionUser {
            id: user.id.clone(),
            name: user.name.clone(),
            email: user.email.clone(),
            email_verified: user.email_verified,
            image: user.image.clone(),
            created_at: user.created_at,
            updated_at: user.updated_at,
            username: None,
            display_username: None,
            role: signed_in.role_for(Resource::Trip),
            has_profile: false,
            has_agreed: false,
        };
        Ok(Some(match profile {
            Some(profile) => SessionUser {
                name: profile.name,
                image: profile.image,
                created_at: profile.created_at,
                updated_at: profile.updated_at,
                username: profile.username,
                display_username: profile.display_username,
                has_profile: true,
                has_agreed: profile.has_agreed,
                ..shown
            },
            None => shown,
        }))
    }

    /// Nothing has to be seen first. The pages ask for the consent when somebody wants to store something.
    async fn welcome(&self, _: &Visitor) -> Result<Option<&'static str>> {
        Ok(None)
    }

    fn answer(error: AppError) -> Response {
        answer(error)
    }

    fn refuse(refusal: Refusal) -> Response {
        match refusal {
            Refusal::ForeignOrigin => TripError::foreign_origin().into_response(),
            Refusal::SignedOut | Refusal::Impersonating => answer(refusal.into()),
        }
    }
}
