use std::sync::{Arc, OnceLock};

use axum::{extract::Request, http::Extensions};

use crate::auth::User;

/// Who made a request. Middleware that keeps records runs before anybody knows, so the guards tell it later.
#[derive(Clone, Default)]
pub struct Actor(Arc<OnceLock<String>>);

impl Actor {
    /// Begins to follow a request. Everything that follows the same request learns the same.
    pub fn follow(request: &mut Request) -> Self {
        request.extensions_mut().get_or_insert_default::<Self>().clone()
    }

    /// The user that the request turned out to be from. Requests that needed no user, or had none, are from nobody.
    pub fn user_id(&self) -> Option<&str> {
        self.0.get().map(String::as_str)
    }

    pub(super) fn identify(extensions: &Extensions, user: &User) {
        if let Some(Self(id)) = extensions.get() {
            id.get_or_init(|| user.id.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;

    use super::*;

    #[test]
    fn is_shared_by_everything_that_follows_a_request() {
        let mut request = Request::new(Body::empty());
        let (first, second) = (Actor::follow(&mut request), Actor::follow(&mut request));
        assert_eq!(first.user_id(), None);
        first.0.set("a".to_owned()).unwrap();
        assert_eq!(second.user_id(), Some("a"));
    }
}
