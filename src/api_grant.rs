//! What programs may call with a token, and the permission that each address takes. Everything that is not listed here refuses them.
//!
//! Left out on purpose is what would let a token gain more than it was given: signing in, users and their roles, sessions, limits, and
//! whatever issues, shows or changes a credential, such as tokens, keys, secret addresses and connected accounts. So is the
//! administration of what users keep for themselves, such as their mail. `docs/memory/api-tokens.md` has the reasons.

use axum::http::Method;
use serde::{Serialize, Serializer};

use crate::access::{Action, Permission, Resource};

/// An address of the API. Its path is the one of the route, as in `/api/calendar/events/{uid}`.
#[derive(Debug, Serialize)]
pub struct Endpoint {
    #[serde(serialize_with = "as_text")]
    pub method: Method,
    pub path: &'static str,
}

/// A permission that tokens can have, with everything that it opens.
pub struct Grant {
    pub permission: Permission,
    pub endpoints: &'static [Endpoint],
}

/// What a program needs to call an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// Any token will do, because everybody may call it.
    Nothing,
    Permission(Permission),
}

fn as_text<S: Serializer>(method: &Method, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(method.as_str())
}

macro_rules! endpoints {
    ($($method:ident $path:literal),* $(,)?) => {
        &[$(Endpoint { method: Method::$method, path: $path }),*]
    };
}

macro_rules! grants {
    ($($reach:ident $resource:ident $action:ident { $($endpoints:tt)* })+) => {
        &[$(Grant {
            permission: Permission::$reach(Resource::$resource, Action::$action),
            endpoints: endpoints!($($endpoints)*),
        }),+]
    };
}

/// The permission to administer the game. Tokens from before there were permissions have only this one.
pub const RBMS: Permission = Permission::all(Resource::Rbms, Action::Write);

/// Every permission that tokens can have, in the order in which users choose from them.
///
/// The first one that names an address is what it takes. Others may name it again when they add to what it does.
pub const GRANTS: &[Grant] = grants! {
    own Calendar Read {
        GET "/api/calendar/events",
        GET "/api/calendar/events/range",
        GET "/api/calendar/events/search",
        GET "/api/calendar/events/detail/{uid}",
        GET "/api/calendar/groups",
    }
    own Calendar Write {
        POST "/api/calendar/events",
        POST "/api/calendar/events/create",
        PUT "/api/calendar/events/{uid}",
        PATCH "/api/calendar/events/{uid}",
        POST "/api/calendar/groups",
        PUT "/api/calendar/groups/order",
        PATCH "/api/calendar/groups/{id}",
    }
    own Calendar Delete {
        DELETE "/api/calendar/events/{uid}",
        DELETE "/api/calendar/groups/{id}",
    }
    own Drive Read {
        GET "/api/drive/assets",
        GET "/api/drive/assets/{id}",
        GET "/api/drive/assets/{id}/download",
        GET "/api/drive/assets/{id}/download-url",
        GET "/api/drive/folders",
        GET "/api/drive/folders/{id}",
        GET "/api/drive/quota",
        GET "/api/drive/usage",
    }
    own Drive Write {
        POST "/api/drive/assets",
        POST "/api/drive/assets/prepare",
        PATCH "/api/drive/assets/{id}",
        POST "/api/drive/folders",
        PATCH "/api/drive/folders/{id}",
        POST "/api/drive/items/move",
        POST "/api/drive/items/visibility",
    }
    own Drive Delete {
        DELETE "/api/drive/assets/{id}",
        DELETE "/api/drive/folders/{id}",
        POST "/api/drive/items/delete",
    }
    own Memo Read {
        GET "/api/memo/bootstrap",
        GET "/api/memo/databases/{id}",
        POST "/api/memo/properties/{id}/type",
        POST "/api/memo/sources/{id}/query",
        GET "/api/memo/pages/{id}/values/{propertyId}",
        POST "/api/memo/formulas/check",
        GET "/api/memo/sources/{id}/templates",
        GET "/api/memo/sources/{id}/csv",
        GET "/api/memo/my-tasks",
        GET "/api/memo/schedules",
        GET "/api/memo/notifications",
        GET "/api/memo/changes",
        GET "/api/memo/files",
        GET "/api/memo/files/{id}",
        GET "/api/memo/pages",
        POST "/api/memo/pages/query",
        POST "/api/memo/pages/export",
        GET "/api/memo/quick-notes/lookup",
        GET "/api/memo/search",
        GET "/api/memo/settings",
        GET "/api/memo/tags",
        GET "/api/memo/pages/{id}",
        GET "/api/memo/pages/{id}/backlinks",
        GET "/api/memo/pages/{id}/history",
        GET "/api/memo/pages/{id}/access",
        GET "/api/memo/pages/{id}/threads",
        GET "/api/memo/threads/{id}",
        GET "/api/memo/pages/{id}/views",
        GET "/api/memo/mcp",
        POST "/api/memo/mcp",
        GET "/api/memo/publications",
        GET "/api/memo/pages/{id}/automations",
        GET "/api/memo/publications/slug-check",
        POST "/api/memo/passages",
        GET "/api/memo/rag/settings",
        GET "/api/memo/pages/{id}/versions",
        GET "/api/memo/pages/{id}/versions/{versionId}/markdown",
        GET "/api/memo/pages/{id}/blocks",
        GET "/api/memo/pages/{id}/markdown",
    }
    own Memo Write {
        POST "/api/memo/mutations",
        POST "/api/memo/files/prepare",
        PATCH "/api/memo/files/{id}",
        POST "/api/memo/pages",
        POST "/api/memo/pages/import",
        PATCH "/api/memo/pages/{id}",
        POST "/api/memo/pages/{id}/move",
        POST "/api/memo/pages/{id}/restore",
        POST "/api/memo/pages/{id}/archive",
        POST "/api/memo/pages/{id}/unarchive",
        POST "/api/memo/pages/{id}/versions",
        POST "/api/memo/pages/{id}/versions/{versionId}/restore",
        POST "/api/memo/pages/{id}/duplicate",
        POST "/api/memo/public/{slug}/duplicate",
        POST "/api/memo/automations/{id}/run",
        POST "/api/memo/pages/{id}/convert",
        PUT "/api/memo/pages/{id}/state",
        POST "/api/memo/quick-notes",
        PATCH "/api/memo/settings",
        PATCH "/api/memo/tags/{id}",
        POST "/api/memo/pages/{id}/blocks",
        PATCH "/api/memo/pages/{id}/blocks/{blockId}",
        POST "/api/memo/pages/{id}/blocks/{blockId}/convert",
        DELETE "/api/memo/pages/{id}/blocks/{blockId}",
        POST "/api/memo/pages/{id}/blocks/move",
        PUT "/api/memo/pages/{id}/markdown",
        PATCH "/api/memo/pages/{id}/markdown",
        PATCH "/api/memo/pages/{id}/values",
        PATCH "/api/memo/pages/{id}/values/{propertyId}",
        POST "/api/memo/sources/{id}/csv",
        POST "/api/memo/schedules/{id}/complete",
        POST "/api/memo/schedules/{id}/snooze",
        PUT "/api/memo/pages/{id}/recurrence",
        DELETE "/api/memo/pages/{id}/recurrence",
        POST "/api/memo/notifications/read",
        POST "/api/memo/notifications/archive",
        POST "/api/memo/databases/{id}/sources",
        PATCH "/api/memo/sources/{id}",
        POST "/api/memo/sources/{id}/move",
        POST "/api/memo/sources/{id}/restore",
        POST "/api/memo/sources/{id}/properties",
        PATCH "/api/memo/sources/{id}/values",
        PATCH "/api/memo/properties/{id}",
        PUT "/api/memo/properties/{id}/type",
        POST "/api/memo/properties/{id}/restore",
        POST "/api/memo/properties/{id}/duplicate",
        POST "/api/memo/properties/{id}/options",
        PATCH "/api/memo/options/{id}",
        POST "/api/memo/views",
        PATCH "/api/memo/views/{id}",
        POST "/api/memo/views/{id}/duplicate",
        PUT "/api/memo/views/{id}/preference",
        DELETE "/api/memo/views/{id}/preference",
        POST "/api/memo/pages/{id}/threads",
        PATCH "/api/memo/threads/{id}",
        POST "/api/memo/threads/{id}/comments",
        PATCH "/api/memo/comments/{id}",
        PUT "/api/memo/comments/{id}/reactions/{emoji}",
        DELETE "/api/memo/comments/{id}/reactions/{emoji}",
    }
    own Memo Delete {
        DELETE "/api/memo/files/{id}",
        POST "/api/memo/tags/delete",
        POST "/api/memo/pages/{id}/trash",
        DELETE "/api/memo/sources/{id}",
        DELETE "/api/memo/properties/{id}",
        DELETE "/api/memo/options/{id}",
        DELETE "/api/memo/views/{id}",
        DELETE "/api/memo/threads/{id}",
        DELETE "/api/memo/comments/{id}",
    }
    own Memo Share {
        PUT "/api/memo/pages/{id}/publication",
        DELETE "/api/memo/pages/{id}/publication",
        PUT "/api/memo/pages/{id}/access/{userId}",
        DELETE "/api/memo/pages/{id}/access/{userId}",
        PUT "/api/memo/pages/{id}/inheritance",
        POST "/api/memo/pages/{id}/invites",
        DELETE "/api/memo/invites/{id}",
    }
    own Mail Read {
        GET "/api/mail/accounts",
        GET "/api/mail/accounts/{id}",
        GET "/api/mail/folders",
        GET "/api/mail/messages",
        GET "/api/mail/messages/search",
        GET "/api/mail/messages/thread",
        GET "/api/mail/messages/senders",
        GET "/api/mail/messages/{id}",
        GET "/api/mail/messages/{id}/attachments/{attachment_id}",
        GET "/api/mail/sync/status",
        GET "/api/mail/sync/logs",
        GET "/api/mail/uploads",
    }
    own Mail Write {
        POST "/api/mail/messages/mark-read",
        POST "/api/mail/messages/mark-all-read",
        POST "/api/mail/messages/mark-unread",
        POST "/api/mail/messages/star",
        POST "/api/mail/messages/unstar",
        POST "/api/mail/messages/move",
        POST "/api/mail/drafts",
        PUT "/api/mail/drafts/{id}",
        POST "/api/mail/uploads",
        POST "/api/mail/sync",
        POST "/api/mail/sync/historical",
    }
    own Mail Send {
        POST "/api/mail/messages/send",
        POST "/api/mail/messages/{id}/reply",
        POST "/api/mail/messages/{id}/forward",
    }
    own Mail Delete {
        POST "/api/mail/messages/delete",
        DELETE "/api/mail/drafts/{id}",
        DELETE "/api/mail/uploads/{id}",
    }
    own Ai Read {
        GET "/api/ai/providers",
        GET "/api/ai/{provider}/models",
        GET "/api/ai/prompts",
        GET "/api/ai/sessions",
        GET "/api/ai/sessions/{id}/messages",
    }
    own Ai Write {
        POST "/api/ai/completions",
        POST "/api/ai/completions/stream",
        POST "/api/ai/sessions",
        PATCH "/api/ai/sessions/{id}",
        POST "/api/ai/sessions/{id}/messages",
        POST "/api/ai/sessions/{id}/messages/stream",
        POST "/api/ai/attachments",
        POST "/api/ai/prompts",
        PATCH "/api/ai/prompts/{id}",
    }
    own Ai Delete {
        DELETE "/api/ai/sessions/{id}",
        DELETE "/api/ai/attachments/{id}",
        DELETE "/api/ai/prompts/{id}",
    }
    own Resume Read {
        GET "/api/resume",
        GET "/api/resume/{id}",
    }
    own Resume Write {
        POST "/api/resume",
        PATCH "/api/resume/{id}",
    }
    own Resume Delete {
        DELETE "/api/resume/{id}",
    }
    own Spotify Read {
        GET "/api/spotify/accounts",
        GET "/api/spotify/accounts/{id}",
        GET "/api/spotify/now-playing",
        GET "/api/spotify/playlists",
    }
    own Trender Read {
        GET "/api/trender/marks",
        GET "/api/trender/bookmarks",
    }
    own Trender Write {
        PUT "/api/trender/articles/{id}/bookmark",
        DELETE "/api/trender/articles/{id}/bookmark",
        PUT "/api/trender/articles/{id}/view",
        PUT "/api/trender/reports/{id}/bookmark",
        DELETE "/api/trender/reports/{id}/bookmark",
    }
    own Comment Write {
        POST "/api/blog/comments",
        PATCH "/api/blog/comments/{id}",
    }
    own Comment Delete {
        DELETE "/api/blog/comments/{id}",
    }

    all Dashboard Read {
        GET "/api/admin/dashboard",
    }
    all Post Read {
        GET "/api/blog/admin/posts",
        GET "/api/blog/admin/posts/counts",
        GET "/api/blog/admin/posts/{id}",
    }
    all Post Write {
        POST "/api/blog/posts",
        PUT "/api/blog/posts/{id}",
        PUT "/api/blog/posts/{id}/draft",
        DELETE "/api/blog/posts/{id}/draft",
        POST "/api/blog/posts/{id}/publish",
        POST "/api/blog/posts/{id}/unpublish",
        PATCH "/api/blog/admin/posts/{id}",
    }
    all Post Delete {
        DELETE "/api/blog/admin/posts/{id}",
    }
    all Taxonomy Read {
        GET "/api/blog/admin/categories",
    }
    all Taxonomy Write {
        POST "/api/blog/categories",
        POST "/api/blog/tags",
        PATCH "/api/blog/admin/categories/{id}",
        PATCH "/api/blog/admin/tags/{id}",
    }
    all Taxonomy Delete {
        DELETE "/api/blog/admin/categories/{id}",
        DELETE "/api/blog/admin/tags/{id}",
    }
    all Image Read {
        GET "/api/blog/images",
        GET "/api/blog/images/{id}",
        GET "/api/blog/admin/images",
    }
    all Image Write {
        POST "/api/blog/images/prepare",
    }
    all Image Delete {
        DELETE "/api/blog/images/{id}",
        DELETE "/api/blog/admin/images/{id}",
    }
    all Comment Read {
        GET "/api/blog/admin/comments",
    }
    all Comment Write {
        PATCH "/api/blog/admin/comments/{id}",
    }
    all Comment Delete {
        DELETE "/api/blog/admin/comments/{id}",
    }
    all Site Read {
        GET "/api/blog/admin/site-links",
        GET "/api/blog/admin/site-settings",
    }
    all Site Write {
        PUT "/api/blog/admin/site-links",
        PUT "/api/blog/admin/site-settings",
    }
    // Lets the same requests leave out links.
    all Site Delete {
        PUT "/api/blog/admin/site-links",
        PUT "/api/blog/admin/site-settings",
    }
    all Message Read {
        GET "/api/blog/admin/messages",
        GET "/api/blog/admin/messages/{id}",
        GET "/api/blog/admin/follows",
    }
    all Message Write {
        POST "/api/blog/messages",
        POST "/api/blog/admin/messages/{id}/restore",
    }
    all Message Delete {
        DELETE "/api/blog/messages/{id}",
        DELETE "/api/blog/admin/messages/{id}",
    }
    all Memo Write {
        GET "/api/memo/rag/model",
        PUT "/api/memo/rag/model",
    }
    // For the index server, which gets to see parts of the memos of everybody who has agreed to it, and nothing else.
    all Memo Index {
        POST "/api/memo/rag/work",
        PUT "/api/memo/rag/results",
    }
    all Resume Write {
        PATCH "/api/resume/web",
    }
    all Trender Read {
        GET "/api/trender/sources/status",
    }
    all Trender Write {
        POST "/api/trender/ingest",
        POST "/api/trender/ingest/check",
    }
    all Log Read {
        GET "/api/logs",
        GET "/api/logs/stats",
        GET "/api/logs/{id}",
        GET "/api/admin/requests",
        GET "/api/jobs",
    }
    all Log Write {
        POST "/api/logs/resolve",
        PATCH "/api/logs/{id}/resolve",
        DELETE "/api/logs/{id}/resolve",
    }
    all Log Delete {
        POST "/api/logs/purge",
    }
    all Metrics Read {
        GET "/api/metrics/devices",
        GET "/api/metrics/logs",
        GET "/api/metrics/series",
    }
    all Weather Read {
        GET "/api/weather/admin/cache",
        GET "/api/weather/admin/logs",
    }
    all Weather Delete {
        DELETE "/api/weather/admin/cache",
    }
    // The game asks for the token itself, in `src/rbms/extract.rs`.
    all Rbms Write {
        GET "/api/rbms/admin/chart-blocklist",
        PUT "/api/rbms/admin/chart-blocklist",
        GET "/api/rbms/admin/traces/usage",
        POST "/api/rbms/admin/traces/recompute",
        PUT "/api/rbms/admin/chart-patterns/{md5}",
        GET "/api/rbms/admin/chart-patterns/coverage",
        POST "/api/rbms/admin/chart-patterns/recompute",
    }
};

/// What everybody may read. A program that sends its token everywhere gets the same answer here, unless its token shows it more.
pub const OPEN: &[Endpoint] = endpoints! {
    GET "/api/memo/public",
    GET "/api/memo/public/{slug}",
    GET "/api/memo/public/{slug}/pages/{id}",
    GET "/api/memo/public/{slug}/files/{fileId}",
    POST "/api/memo/public/{slug}/query/{viewId}",
    GET "/api/memo/forms/{id}",
    POST "/api/memo/forms/{id}/answers",
    GET "/api/health",
    GET "/api/health/ready",
    GET "/api/badge/fonts",
    GET "/api/badge/image",
    GET "/api/image",
    GET "/api/blog/posts",
    GET "/api/blog/posts/facets",
    GET "/api/blog/posts/feed",
    GET "/api/blog/posts/{id}",
    GET "/api/blog/posts/{id}/related",
    GET "/api/blog/posts/{id}/thumbnail",
    POST "/api/blog/posts/{id}/view",
    GET "/api/blog/categories",
    GET "/api/blog/tags",
    GET "/api/blog/comments",
    GET "/api/blog/messages",
    GET "/api/blog/messages/user/{id}",
    GET "/api/blog/messages/user/{id}/profile",
    GET "/api/blog/site-links",
    GET "/api/blog/site-settings",
    GET "/api/blog/tools",
    GET "/api/resume/public/web",
    GET "/api/trender/articles",
    GET "/api/trender/articles/{id}",
    GET "/api/trender/reports",
    GET "/api/trender/reports/{id}",
    GET "/api/trender/sources",
    GET "/api/trender/summary",
};

/// What a program needs to call a route, or `None` when no token opens it.
pub fn need(method: &Method, path: &str) -> Option<Need> {
    let method = if *method == Method::HEAD { &Method::GET } else { method };
    let names = |endpoints: &[Endpoint]| endpoints.iter().any(|endpoint| endpoint.path == path && endpoint.method == *method);
    if names(OPEN) {
        return Some(Need::Nothing);
    }
    let grant = GRANTS.iter().find(|grant| names(grant.endpoints))?;
    Some(Need::Permission(grant.permission))
}

/// Finds the permission of a name, as in `own:calendar:read`.
pub fn find(name: &str) -> Option<Permission> {
    let mut permissions = GRANTS.iter().map(|grant| grant.permission);
    permissions.find(|permission| permission.to_string() == name)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::access::Reach;

    #[test]
    fn names_every_permission_once() {
        let names: Vec<_> = GRANTS.iter().map(|grant| grant.permission.to_string()).collect();
        assert_eq!(names.iter().collect::<BTreeSet<_>>().len(), names.len());
        for (name, grant) in names.iter().zip(GRANTS) {
            assert_eq!(find(name), Some(grant.permission));
            assert!(!grant.endpoints.is_empty(), "{name} opens nothing");
        }
        for unknown in [
            "",
            "own",
            "calendar:read",
            "all:calendar:read",
            "own:api-token:write",
            "OWN:calendar:read",
        ] {
            assert_eq!(find(unknown), None, "{unknown}");
        }
    }

    #[test]
    fn asks_for_one_permission_at_every_address() {
        let mut seen = BTreeSet::new();
        let granted = GRANTS
            .iter()
            .filter(|grant| grant.permission != Permission::all(Resource::Site, Action::Delete));
        for Endpoint { method, path } in granted.flat_map(|grant| grant.endpoints).chain(OPEN) {
            assert!(seen.insert((method.as_str(), *path)), "{method} {path} is there twice");
        }
        assert_eq!(
            need(&Method::PUT, "/api/blog/admin/site-links"),
            Some(Need::Permission(Permission::all(Resource::Site, Action::Write)))
        );
    }

    #[test]
    fn keeps_programs_away_from_what_would_give_them_more() {
        for resource in [Resource::User, Resource::Session, Resource::ApiToken, Resource::DeviceKey] {
            assert!(GRANTS.iter().all(|grant| grant.permission.resource != resource), "{resource:?}");
        }
        for (method, path) in [
            (Method::GET, "/api/auth/token"),
            (Method::POST, "/api/auth/token"),
            (Method::GET, "/api/auth/token/permissions"),
            (Method::GET, "/api/admin/api-tokens"),
            (Method::PUT, "/api/admin/api-limits/default"),
            (Method::PATCH, "/api/admin/users/{id}"),
            (Method::GET, "/api/calendar/subscription"),
            (Method::POST, "/api/weather/keys"),
            (Method::POST, "/api/spotify/keys"),
            (Method::GET, "/api/spotify/widget-tokens"),
            (Method::POST, "/api/metrics/tokens"),
            (Method::POST, "/api/logs/device-keys"),
            (Method::POST, "/api/ai/providers"),
            (Method::PATCH, "/api/mail/accounts/{id}/connection"),
            (Method::GET, "/api/mail/admin/accounts"),
        ] {
            assert_eq!(need(&method, path), None, "{method} {path}");
        }
    }

    #[test]
    fn tells_what_an_address_needs() {
        let calendar = Permission::own(Resource::Calendar, Action::Read);
        assert_eq!(need(&Method::GET, "/api/calendar/events"), Some(Need::Permission(calendar)));
        assert_eq!(need(&Method::HEAD, "/api/calendar/events"), Some(Need::Permission(calendar)));
        assert_eq!(need(&Method::GET, "/api/blog/posts"), Some(Need::Nothing));
        assert_eq!(need(&Method::DELETE, "/api/calendar/events"), None);
        assert_eq!(RBMS.reach, Reach::All);
    }
}
