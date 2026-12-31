use std::{
    collections::BTreeMap,
    fmt::{self, Display, Formatter},
};

use serde_json::{Map, Value};
use strum::{EnumString, IntoEnumIterator};

/// Connects a type to the value it stands for, so that handlers can name permissions in their signatures.
pub trait Stands<T> {
    const FOR: T;
}

macro_rules! named_by_types {
    ($(#[$attribute:meta])* $kind:ident in $module:ident {
        $($(#[$note:meta])* $name:ident),+ $(,)?
    }) => {
        $(#[$attribute])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, strum::EnumIter, strum::IntoStaticStr, EnumString)]
        #[strum(serialize_all = "kebab-case")]
        pub enum $kind {
            $($(#[$note])* $name),+
        }

        pub mod $module {
            $(
                #[allow(dead_code, reason = "some permissions are only checked by their names")]
                pub struct $name;

                impl super::Stands<super::$kind> for $name {
                    const FOR: super::$kind = super::$kind::$name;
                }
            )+
        }
    };
}

named_by_types! {
    /// What permissions are about. What users own themselves needs no permission.
    Resource in resource {
        User,
        Session,
        ApiToken,
        Dashboard,
        Post,
        Comment,
        /// Categories and tags.
        Taxonomy,
        Image,
        Site,
        Message,
        Resume,
        Log,
        DeviceKey,
        Metrics,
        Mail,
        Memo,
        Calendar,
        Drive,
        Ai,
        /// Whether articles still arrive, and storing them. Reading them needs no permission.
        Trender,
        /// What administrators do in the applications of the same name.
        Trip,
        Iidx,
        Rbms,
    }
}

named_by_types! {
    /// What somebody does to a resource. Users and sessions use the names that better-auth gives them.
    Action in action {
        Read,
        Write,
        Delete,
        Get,
        List,
        Create,
        Update,
        SetRole,
        SetEmail,
        Ban,
        Impersonate,
        Revoke,
        /// Lets others see something.
        Share,
        /// Makes what questions about memos are answered with. Only the program that does it needs it.
        Index,
        /// Puts up new versions of the app of the memos. Only the program that builds it needs it.
        Release,
        /// Sends mail. Only programs need it, because users may always send their own.
        Send,
    }
}

impl Resource {
    pub const fn actions(self) -> &'static [Action] {
        match self {
            Self::User => &[
                Action::Get,
                Action::List,
                Action::Create,
                Action::Update,
                Action::Delete,
                Action::SetRole,
                Action::SetEmail,
                Action::Ban,
                Action::Impersonate,
            ],
            Self::Session => &[Action::List, Action::Revoke, Action::Delete],
            Self::Dashboard => &[Action::Read],
            Self::Trender => &[Action::Read, Action::Write],
            Self::Memo => &[
                Action::Read,
                Action::Write,
                Action::Delete,
                Action::Share,
                Action::Index,
                Action::Release,
            ],
            _ => &[Action::Read, Action::Write, Action::Delete],
        }
    }

    /// What it takes to look at things of this kind.
    pub const fn viewing(self) -> Action {
        match self {
            Self::User | Self::Session => Action::List,
            _ => Action::Read,
        }
    }

    pub const fn has(self, action: Action) -> bool {
        let actions = self.actions();
        let mut index = 0;
        while index < actions.len() {
            if actions[index] as u8 == action as u8 {
                return true;
            }
            index += 1;
        }
        false
    }
}

/// A set of permissions that users are given. Users may have several, separated by commas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::EnumIter, strum::IntoStaticStr, EnumString)]
#[strum(serialize_all = "lowercase")]
pub enum Role {
    /// May do everything.
    Admin,
    /// Looks after the blog.
    Editor,
    /// Looks after the server and its devices, without seeing what users keep here.
    Operator,
    /// Only uses what belongs to them.
    User,
}

impl Role {
    pub fn name(self) -> &'static str {
        self.into()
    }

    pub fn allows(self, resource: Resource, action: Action) -> bool {
        resource.has(action)
            && match self {
                Self::Admin => true,
                Self::Editor => matches!(
                    resource,
                    Resource::Dashboard
                        | Resource::Post
                        | Resource::Comment
                        | Resource::Taxonomy
                        | Resource::Image
                        | Resource::Site
                        | Resource::Message
                ),
                Self::Operator => match resource {
                    Resource::Dashboard | Resource::Log | Resource::DeviceKey | Resource::Metrics => true,
                    Resource::Trender => matches!(action, Action::Read),
                    _ => false,
                },
                Self::User => false,
            }
    }
}

/// Whose things a permission of a program is about. Users need none for what is their own, but their programs do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub enum Reach {
    /// Only those of the user that the program acts for.
    Own,
    /// Those of everybody, which also takes a role that permits it.
    All,
}

/// What a program may do for its user, written as in `own:calendar:read`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Permission {
    pub reach: Reach,
    pub resource: Resource,
    pub action: Action,
}

impl Permission {
    pub const fn own(resource: Resource, action: Action) -> Self {
        Self {
            reach: Reach::Own,
            resource,
            action,
        }
    }

    pub const fn all(resource: Resource, action: Action) -> Self {
        assert!(resource.has(action), "nobody can do this to the resource");
        Self {
            reach: Reach::All,
            resource,
            action,
        }
    }

    /// Whether somebody with these roles may do this at all, and so may let a program do it.
    pub fn is_within(self, roles: Option<&str>) -> bool {
        match self.reach {
            Reach::Own => true,
            Reach::All => allows(roles, self.resource, self.action),
        }
    }
}

impl Display for Permission {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        let (reach, resource, action): (&str, &str, &str) = (self.reach.into(), self.resource.into(), self.action.into());
        write!(formatter, "{reach}:{resource}:{action}")
    }
}

/// Whether somebody with these roles may do something. Unknown roles permit nothing.
pub fn allows(roles: Option<&str>, resource: Resource, action: Action) -> bool {
    roles
        .unwrap_or_default()
        .split(',')
        .filter_map(|role| role.trim().parse::<Role>().ok())
        .any(|role| role.allows(resource, action))
}

/// Lists what somebody with these roles may do, as the names of actions by resource.
pub fn permissions(roles: Option<&str>) -> BTreeMap<&'static str, Vec<&'static str>> {
    let permitted = Resource::iter().map(|resource| {
        let actions = resource.actions().iter().filter(|action| allows(roles, resource, **action));
        (resource.into(), actions.map(Into::into).collect())
    });
    permitted.filter(|(_, actions): &(_, Vec<_>)| !actions.is_empty()).collect()
}

/// Checks several permissions that a client names, as lists of actions by resource. Asking for nothing is refused.
pub fn allows_all(roles: Option<&str>, permissions: &Map<String, Value>) -> bool {
    let mut requested = permissions
        .iter()
        .flat_map(|(resource, actions)| actions.as_array().into_iter().flatten().map(move |action| (resource, action)))
        .peekable();
    requested.peek().is_some()
        && requested.all(|(resource, action)| {
            let action = action.as_str().and_then(|action| action.parse().ok());
            resource
                .parse()
                .ok()
                .zip(action)
                .is_some_and(|(resource, action)| allows(roles, resource, action))
        })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn requires_every_permission_that_is_named() {
        let check = |roles, permissions: Value| allows_all(Some(roles), permissions.as_object().unwrap());
        assert!(check("editor,operator", json!({ "post": ["write"], "device-key": ["read"] })));
        assert!(check("admin", json!({ "user": ["set-role", "ban"] })));
        assert!(!check("editor", json!({ "post": ["write"], "log": ["read"] })));
        assert!(!check("admin", json!({ "post": ["write", "unknown"] })));
        assert!(!check("admin", json!({ "unknown": ["read"] })));
        for nothing in [json!({}), json!({ "post": [] }), json!({ "post": [1] }), json!({ "post": "write" })] {
            assert!(!check("admin", nothing));
        }
    }

    #[test]
    fn gives_every_role_what_it_needs() {
        for (role, resource, action, expected) in [
            ("admin", Resource::User, Action::SetRole, true),
            ("admin", Resource::Mail, Action::Read, true),
            ("editor", Resource::Post, Action::Delete, true),
            ("editor", Resource::Log, Action::Read, false),
            ("editor", Resource::User, Action::List, false),
            ("operator", Resource::Log, Action::Delete, true),
            ("operator", Resource::Mail, Action::Read, false),
            ("operator", Resource::Session, Action::List, false),
            ("operator", Resource::Trender, Action::Read, true),
            ("operator", Resource::Trender, Action::Write, false),
            ("admin", Resource::Trender, Action::Write, true),
            ("editor", Resource::Trender, Action::Read, false),
            ("editor,operator", Resource::Log, Action::Read, true),
            ("user", Resource::Post, Action::Read, false),
            ("user", Resource::Trender, Action::Read, false),
            ("admin", Resource::Trip, Action::Write, true),
            ("admin", Resource::Iidx, Action::Delete, true),
            ("admin", Resource::Rbms, Action::Write, true),
            ("editor,operator", Resource::Trip, Action::Read, false),
            ("editor,operator", Resource::Iidx, Action::Read, false),
            ("editor,operator", Resource::Rbms, Action::Read, false),
            ("Admin", Resource::Post, Action::Read, false),
            ("", Resource::Post, Action::Read, false),
        ] {
            assert_eq!(allows(Some(role), resource, action), expected, "{role} {resource:?} {action:?}");
        }
        assert!(!allows(None, Resource::Dashboard, Action::Read));
    }

    #[test]
    fn lists_exactly_what_is_permitted() {
        for roles in [
            None,
            Some("user"),
            Some("editor"),
            Some("operator"),
            Some("admin"),
            Some("admin,editor"),
            Some("king"),
        ] {
            let permissions = permissions(roles);
            for resource in Resource::iter() {
                for action in Action::iter() {
                    let (name, action_name): (&str, &str) = (resource.into(), action.into());
                    let is_listed = permissions.get(name).is_some_and(|actions| actions.contains(&action_name));
                    assert_eq!(is_listed, allows(roles, resource, action), "{roles:?} {name} {action_name}");
                }
            }
        }
        assert!(permissions(None).is_empty());
        assert!(permissions(Some("user,king")).is_empty());
        assert_eq!(permissions(Some("editor"))["post"], ["read", "write", "delete"]);
        assert_eq!(permissions(Some("editor,operator"))["device-key"], ["read", "write", "delete"]);
        assert!(!permissions(Some("editor")).contains_key("log"));
        assert!(permissions(Some("admin"))["user"].contains(&"set-role"));
    }

    #[test]
    fn only_administrators_manage_users() {
        for role in Role::iter().filter(|role| *role != Role::Admin) {
            for resource in [Resource::User, Resource::Session, Resource::ApiToken] {
                assert!(resource.actions().iter().all(|action| !role.allows(resource, *action)), "{role:?}");
            }
        }
    }

    #[test]
    fn has_no_actions_that_make_no_sense() {
        assert!(!allows(Some("admin"), Resource::Post, Action::Ban));
        assert!(!allows(Some("admin"), Resource::Dashboard, Action::Write));
        assert!(!allows(Some("admin"), Resource::Trender, Action::Delete));
        assert!(!allows(Some("admin"), Resource::Mail, Action::Send));
    }
}
