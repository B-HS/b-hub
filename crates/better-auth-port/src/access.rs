use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

/// The role of users who were never given one.
pub(crate) const DEFAULT_ROLE: &str = "user";

/// Which roles exist and what they permit. Everything that was not granted is refused.
///
/// Users may have several roles, which better-auth separates with commas. They may do what any of them permits.
#[derive(Debug, Default)]
pub struct AccessControl(HashMap<String, HashSet<(String, String)>>);

impl AccessControl {
    /// Adds a role that permits nothing yet.
    #[must_use]
    pub fn with_role(mut self, role: &str) -> Self {
        self.0.entry(role.to_owned()).or_default();
        self
    }

    /// Permits a role to do something to a kind of things.
    #[must_use]
    pub fn grant(mut self, role: &str, resource: &str, action: &str) -> Self {
        let permissions = self.0.entry(role.to_owned()).or_default();
        permissions.insert((resource.to_owned(), action.to_owned()));
        self
    }

    pub(crate) fn has_role(&self, role: &str) -> bool {
        self.0.contains_key(role)
    }

    pub(crate) fn allows(&self, roles: Option<&str>, resource: &str, action: &str) -> bool {
        roles
            .unwrap_or(DEFAULT_ROLE)
            .split(',')
            .filter_map(|role| self.0.get(role.trim()))
            .flatten()
            .any(|(allowed_resource, allowed_action)| allowed_resource == resource && allowed_action == action)
    }

    /// Checks several permissions at once, given as lists of actions by resource. Asking for nothing is refused.
    pub(crate) fn allows_all(&self, roles: Option<&str>, permissions: &Map<String, Value>) -> bool {
        let mut requested = permissions
            .iter()
            .flat_map(|(resource, actions)| actions.as_array().into_iter().flatten().map(move |action| (resource, action)))
            .peekable();
        requested.peek().is_some()
            && requested.all(|(resource, action)| action.as_str().is_some_and(|action| self.allows(roles, resource, action)))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn access() -> AccessControl {
        AccessControl::default()
            .grant("editor", "post", "write")
            .grant("operator", "log", "read")
            .with_role(DEFAULT_ROLE)
    }

    #[test]
    fn combines_roles() {
        let access = access();
        assert!(access.allows(Some("editor"), "post", "write"));
        assert!(!access.allows(Some("editor"), "post", "delete"));
        assert!(!access.allows(Some("editor"), "log", "read"));
        assert!(access.allows(Some("editor, operator"), "log", "read"));
        for role in [None, Some(DEFAULT_ROLE), Some("unknown"), Some("")] {
            assert!(!access.allows(role, "post", "write"), "{role:?}");
        }
    }

    #[test]
    fn requires_every_permission() {
        let access = access();
        let check = |roles, permissions: Value| access.allows_all(Some(roles), permissions.as_object().unwrap());
        assert!(check("editor,operator", json!({ "post": ["write"], "log": ["read"] })));
        assert!(!check("editor", json!({ "post": ["write"], "log": ["read"] })));
        for nothing in [json!({}), json!({ "post": [] }), json!({ "post": [1] }), json!({ "post": "write" })] {
            assert!(!check("editor", nothing));
        }
    }
}
