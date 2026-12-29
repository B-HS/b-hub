//! Lets others see and change pages of a user. What is granted for a page also counts for everything below it.

use std::collections::{HashMap, HashSet};

use chrono::TimeDelta;
use garde::Validate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{MySqlConnection, types::Json};
use uuid::Uuid;

use super::{
    MAX_DEPTH, Memo,
    access::{Person, Role, Share, roles},
    mutation::split,
    notification::{Kind, NewNotification},
    page::{Icon, Page, PageKind},
    space::Space,
};
use crate::{
    auth::User,
    error::{AppError, Result, retry_locked},
    extract::Reason,
    time::Timestamp,
    token,
};

/// How many others a page may have, with those who were invited and have not come yet.
const MAX_MEMBERS: i64 = 99;
/// How many requests of one user may wait for an answer.
const MAX_REQUESTS: i64 = 50;
/// How many requests may wait at one page. The rest get lost without a word.
const MAX_REQUESTS_OF_PAGE: i64 = 100;
const MAX_EMAIL_CHARS: usize = 255;
const MAX_MESSAGE_CHARS: usize = 500;
const LINK_LIFETIME: TimeDelta = TimeDelta::days(7);
const INVITE_LIFETIME: TimeDelta = TimeDelta::days(30);
const LONGEST_LIFETIME: TimeDelta = TimeDelta::days(365);

/// Who may do what with a page.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Access {
    /// What the user who asks may do.
    role: Role,
    owner: Person,
    /// Whether what is granted above the page counts for it as well.
    inherits: bool,
    members: Vec<Member>,
    /// Those that nobody has accepted yet. Only for whoever may invite.
    invites: Vec<Invite>,
    requests: Vec<AccessRequest>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    #[serde(flatten)]
    person: Person,
    /// Only for whoever may invite.
    #[serde(skip_serializing_if = "Option::is_none")]
    email: Option<String>,
    role: Role,
    /// Where this was granted, if whoever asks may see that page.
    page_id: Option<String>,
    page_title: Option<String>,
    /// Whether it was granted above, where it has to be changed as well.
    is_inherited: bool,
    created_at: Timestamp,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Invite {
    id: String,
    /// Whoever has the link may come if this is missing.
    email: Option<String>,
    role: Role,
    expires_at: Option<Timestamp>,
    created_at: Timestamp,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessRequest {
    id: String,
    person: Person,
    email: String,
    role: Role,
    message: Option<String>,
    created_at: Timestamp,
}

#[derive(Clone, Copy, Debug, Deserialize, Validate)]
pub struct RoleChange {
    #[garde(custom(is_no_owner))]
    role: Role,
}

#[derive(Clone, Copy, Debug, Deserialize, Validate)]
pub struct Inheritance {
    #[garde(skip)]
    inherits: bool,
}

#[derive(Clone, Debug, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
pub struct NewInvite {
    /// Without one, everybody who has the link may come.
    #[garde(inner(email, length(chars, max = MAX_EMAIL_CHARS)))]
    email: Option<String>,
    #[garde(custom(is_grantable))]
    role: Role,
    /// Links end after seven days and other invites after thirty, if this is missing.
    #[garde(inner(custom(is_soon)))]
    expires_at: Option<Timestamp>,
}

/// The token is only here when it is new. The hub does not know it anymore afterwards.
#[derive(Debug, Serialize)]
pub struct InviteWithToken {
    #[serde(flatten)]
    invite: Invite,
    token: String,
}

/// An invite as whoever is invited sees it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceivedInvite {
    id: String,
    title: String,
    icon: Option<Json<Icon>>,
    kind: PageKind,
    role: Role,
    from: Person,
    expires_at: Option<Timestamp>,
    created_at: Timestamp,
}

/// Names an invite by what the link has, or by its id if it was sent to the address of the user.
#[derive(Clone, Debug, Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct Acceptance {
    #[garde(inner(length(bytes, min = 1, max = 100)))]
    token: Option<String>,
    id: Option<Uuid>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Accepted {
    page_id: String,
    role: Role,
}

#[derive(Clone, Debug, Deserialize, Validate)]
pub struct NewAccessRequest {
    #[garde(custom(is_grantable))]
    role: Role,
    #[garde(inner(length(chars, max = MAX_MESSAGE_CHARS)))]
    message: Option<String>,
}

/// `null` refuses the request.
#[derive(Clone, Copy, Debug, Deserialize, Validate)]
pub struct Decision {
    #[garde(inner(custom(is_grantable)))]
    role: Option<Role>,
}

/// Everything that was granted to one user on the way from a page to the top.
#[derive(Clone, Debug)]
struct Grant {
    page_id: String,
    page_title: String,
    depth: u64,
    role: Role,
    created_at: Timestamp,
    user_id: String,
    name: String,
    image: Option<String>,
    email: String,
}

/// Something that is done with the grants of a page, while nobody else changes anything in its space.
enum Step<'a> {
    ChangeRole {
        member_id: &'a str,
        role: Role,
    },
    Remove {
        member_id: &'a str,
    },
    Inherit(bool),
    Invite {
        invite: &'a Invite,
        token_hash: &'a str,
        from: &'a str,
    },
    Accept {
        invite_id: &'a str,
        is_personal: bool,
        role: Role,
        granted_by: &'a str,
    },
    Answer {
        request_id: &'a str,
        asked_by: &'a str,
        role: Option<Role>,
    },
    /// Shows a row to whoever has filled in a form for it.
    LetIn {
        role: Role,
        granted_by: &'a str,
    },
}

/// What came of it that others have to hear of.
#[derive(Default)]
struct Outcome {
    /// What a newcomer may do. Their devices begin again, because they see more than before.
    role: Option<Role>,
    notifications: Vec<(String, u64)>,
}

/// Does a step for a user, on one page.
struct Clerk<'a> {
    connection: &'a mut MySqlConnection,
    space: &'a mut Space,
    user_id: &'a str,
    page_id: &'a str,
}

fn is_grantable(role: &Role, (): &()) -> garde::Result {
    if *role == Role::None {
        return Err(Reason::InvalidValue.into());
    }
    is_no_owner(role, &())
}

fn is_no_owner(role: &Role, (): &()) -> garde::Result {
    if *role == Role::Owner {
        Err(Reason::InvalidValue.into())
    } else {
        Ok(())
    }
}

fn is_soon(time: &Timestamp, (): &()) -> garde::Result {
    let now = Timestamp::now();
    if *time > now && *time <= now + LONGEST_LIFETIME {
        Ok(())
    } else {
        Err(Reason::OutOfRange.into())
    }
}

impl Page {
    /// Refuses pages that others can never see, because only the owner could read them or because they show other pages.
    fn refuse_to_share(&self) -> Result<()> {
        if self.is_in_trash() {
            Err(AppError::MemoPageInTrash)
        } else if self.system_name.is_some() || self.kind == PageKind::SmartFolder || self.encryption.is_some() || self.is_template {
            Err(AppError::MemoCannotShare)
        } else {
            Ok(())
        }
    }
}

/// Reads who may see a page. Everybody is here once for every grant, the nearest first.
async fn grants(connection: &mut MySqlConnection, page_id: &str) -> sqlx::Result<Vec<Grant>> {
    sqlx::query_as!(
        Grant,
        r#"
        WITH RECURSIVE way (id, parent_id, title, goes_on, depth) AS (
            SELECT id, parent_id, title, inherits_access, 1 FROM memo_page WHERE id = ?
            UNION ALL
            SELECT above.id, above.parent_id, above.title, above.inherits_access, way.depth + 1
            FROM way JOIN memo_page AS above ON above.id = way.parent_id WHERE way.goes_on AND way.depth <= ?
        )
        SELECT way.id AS "page_id!", way.title AS "page_title!", CAST(way.depth AS UNSIGNED) AS "depth!: u64", memo_grant.role AS "role: Role",
               memo_grant.created_at AS "created_at: Timestamp", user.id AS user_id, user.name, user.image, user.email
        FROM way JOIN memo_grant ON memo_grant.page_id = way.id JOIN user ON user.id = memo_grant.user_id
        ORDER BY user.name, user.id, way.depth
        "#,
        page_id,
        MAX_DEPTH as u64
    )
    .fetch_all(connection)
    .await
}

/// Finds the grant that decides what each user may do, which is the widest one before the way ends.
fn deciding(grants: &[Grant]) -> Vec<&Grant> {
    let by_user = grants.chunk_by(|one, next| one.user_id == next.user_id);
    let decide = |of_user: &'_ [Grant]| -> usize {
        let open = of_user.iter().take_while(|grant| grant.role != Role::None);
        // The nearest of several that are the same, because it can be changed there.
        let widest = open
            .enumerate()
            .max_by_key(|(index, grant)| (grant.role, std::cmp::Reverse(*index)));
        widest.map_or(0, |(index, _)| index)
    };
    let deciding = by_user.map(|of_user| &of_user[decide(of_user)]);
    // Whoever is kept away further up was never there, as far as this page is concerned.
    deciding.filter(|grant| grant.role != Role::None || grant.depth == 1).collect()
}

/// Everybody who may see a page, except for its owner.
pub(super) async fn members_of(connection: &mut MySqlConnection, page_id: &str) -> sqlx::Result<Vec<String>> {
    let grants = grants(connection, page_id).await?;
    let members = deciding(&grants).into_iter().filter(|grant| grant.role != Role::None);
    Ok(members.map(|grant| grant.user_id.clone()).collect())
}

/// The address that a user has proven to be theirs. Case does not matter in addresses.
fn address_of(user: &User) -> Option<String> {
    user.email_verified.then(|| user.email.to_lowercase())
}

async fn refuse_if_full(connection: &mut MySqlConnection, page_id: &str) -> Result<()> {
    let count = sqlx::query_scalar!(
        r#"SELECT (SELECT COUNT(*) FROM memo_grant WHERE page_id = ? AND role <> 'none')
                + (SELECT COUNT(*) FROM memo_invite WHERE page_id = ? AND email IS NOT NULL AND expires_at > ?) AS "count!: i64""#,
        page_id,
        page_id,
        Timestamp::now()
    );
    if count.fetch_one(connection).await? >= MAX_MEMBERS {
        Err(AppError::MemoLimitReached)
    } else {
        Ok(())
    }
}

impl Memo {
    /// Lists who may see a page.
    pub async fn access(&self, user_id: &str, page_id: Uuid) -> Result<Access> {
        let id = page_id.to_string();
        let opened = self.open(user_id, &id, Role::Viewer).await?;
        let manages = opened.role >= Role::Manager;
        let mut connection = self.database.acquire().await?;
        let inherits = sqlx::query_scalar!(r#"SELECT inherits_access AS "inherits: bool" FROM memo_page WHERE id = ?"#, id);
        let inherits = inherits.fetch_one(&mut *connection).await?;
        let grants = grants(&mut connection, &id).await?;
        let sources: Vec<_> = grants.iter().map(|grant| &*grant.page_id).collect();
        let visible = if opened.is_own() {
            sources.iter().map(|id| (*id).to_owned()).collect()
        } else {
            roles(&mut connection, user_id, &sources).await?.into_keys().collect::<HashSet<_>>()
        };
        let members = deciding(&grants).into_iter().filter(|grant| manages || grant.role != Role::None);
        let members = members.cloned().map(|grant| Member::new(grant, manages, &visible)).collect();
        let (invites, requests) = if manages {
            (invites(&mut connection, &id).await?, requests(&mut connection, &id).await?)
        } else {
            (Vec::new(), Vec::new())
        };
        drop(connection);
        Ok(Access {
            role: opened.role,
            owner: self.owner_of(&opened.space).await?,
            inherits,
            members,
            invites,
            requests,
        })
    }

    pub(super) fn tell_of(&self, notifications: &[(String, u64)]) {
        for (user_id, notification) in notifications {
            self.live.notified(user_id, Some(*notification));
            self.tell_devices(user_id, *notification);
        }
    }

    async fn take_step(&self, user_id: &str, owner_id: &str, page_id: &str, step: &Step<'_>) -> Result<Outcome> {
        let (outcome, space) = retry_locked(|| self.try_take(user_id, owner_id, page_id, step)).await??;
        self.tell(&space);
        if outcome.role.is_some() {
            self.live.restart(step.newcomer(user_id));
        }
        self.tell_of(&outcome.notifications);
        Ok(outcome)
    }

    async fn try_take(&self, user_id: &str, owner_id: &str, page_id: &str, step: &Step<'_>) -> sqlx::Result<Result<(Outcome, Space)>> {
        let mut transaction = self.database.begin().await?;
        let mut space = Space::lock(&mut transaction, owner_id).await?;
        let clerk = Clerk {
            connection: &mut transaction,
            space: &mut space,
            user_id,
            page_id,
        };
        let outcome = match split(clerk.take(step).await)? {
            Ok(outcome) => outcome,
            Err(refusal) => return Ok(Err(refusal)),
        };
        space.save(&mut transaction).await?;
        transaction.commit().await?;
        Ok(Ok((outcome, space)))
    }

    /// Lets somebody see what they have answered in a form of another user.
    pub(super) async fn let_respondent_in(&self, user_id: &str, owner_id: &str, page_id: Uuid, role: Role) -> Result<()> {
        // Everybody has a space, also those who have come for the page of somebody else.
        self.space(user_id).await?;
        let step = Step::LetIn {
            role,
            granted_by: owner_id,
        };
        self.take_step(user_id, owner_id, &page_id.to_string(), &step).await?;
        Ok(())
    }

    /// Changes what somebody may do who may see the page already.
    pub async fn change_role(&self, user_id: &str, page_id: Uuid, member_id: &str, change: RoleChange) -> Result<Access> {
        let id = page_id.to_string();
        let opened = self.open(user_id, &id, Role::Manager).await?;
        let step = Step::ChangeRole {
            member_id,
            role: change.role,
        };
        self.take_step(user_id, &opened.space.user_id, &id, &step).await?;
        // Whoever has taken this away from themselves gets no list anymore.
        self.access(user_id, page_id).await
    }

    /// Takes a page away from somebody. Everybody may do that to themselves.
    pub async fn remove_member(&self, user_id: &str, page_id: Uuid, member_id: &str) -> Result<()> {
        let id = page_id.to_string();
        let needed = if user_id == member_id { Role::Viewer } else { Role::Manager };
        let opened = self.open(user_id, &id, needed).await?;
        self.take_step(user_id, &opened.space.user_id, &id, &Step::Remove { member_id })
            .await?;
        Ok(())
    }

    /// Decides whether what is granted above a page counts for it. Whoever sees it now keeps seeing it until they are taken away.
    pub async fn set_inheritance(&self, user_id: &str, page_id: Uuid, wanted: Inheritance) -> Result<Access> {
        let id = page_id.to_string();
        let opened = self.open(user_id, &id, Role::Manager).await?;
        self.take_step(user_id, &opened.space.user_id, &id, &Step::Inherit(wanted.inherits))
            .await?;
        self.access(user_id, page_id).await
    }

    /// Invites somebody by their address, or everybody who gets the link. Nothing tells whether the address has an account here.
    pub async fn invite(&self, user: &User, page_id: Uuid, new: NewInvite) -> Result<InviteWithToken> {
        let page_id = page_id.to_string();
        let email = new.email.map(|email| email.to_lowercase());
        let opened = self.open(&user.id, &page_id, Role::Manager).await?;
        let token = token::generate();
        let now = Timestamp::now();
        let lifetime = if email.is_some() { INVITE_LIFETIME } else { LINK_LIFETIME };
        let invite = Invite {
            id: Uuid::new_v4().to_string(),
            email,
            role: new.role,
            expires_at: Some(new.expires_at.unwrap_or(now + lifetime)),
            created_at: now,
        };
        let step = Step::Invite {
            invite: &invite,
            token_hash: &token::hash(&token),
            from: &user.name,
        };
        self.take_step(&user.id, &opened.space.user_id, &page_id, &step).await?;
        Ok(InviteWithToken { invite, token })
    }

    /// Lists the invites that were sent to the address of a user.
    pub async fn received_invites(&self, user: &User) -> Result<Vec<ReceivedInvite>> {
        let Some(address) = address_of(user) else {
            return Ok(Vec::new());
        };
        let invites = sqlx::query!(
            r#"SELECT invite.id, invite.email AS "email!", page.title, page.icon AS "icon: Json<Icon>", page.kind AS "kind: PageKind", invite.role AS "role: Role",
                      sender.id AS from_id, sender.name AS from_name, sender.image AS from_image,
                      invite.expires_at AS "expires_at: Timestamp", invite.created_at AS "created_at: Timestamp"
               FROM memo_invite AS invite
               JOIN memo_page AS page ON page.id = invite.page_id AND page.trashed_at IS NULL AND page.encryption IS NULL
               JOIN user AS sender ON sender.id = invite.created_by
               WHERE invite.email = ? AND invite.kind = 'invite' AND invite.expires_at > ? ORDER BY invite.created_at DESC LIMIT 100"#,
            address,
            Timestamp::now()
        );
        let invites = invites.fetch_all(&self.database).await?.into_iter();
        let invites = invites.filter(|invite| invite.email == address).map(|invite| ReceivedInvite {
            id: invite.id,
            title: invite.title,
            icon: invite.icon,
            kind: invite.kind,
            role: invite.role,
            from: Person {
                id: invite.from_id,
                name: invite.from_name,
                image: invite.from_image,
            },
            expires_at: invite.expires_at,
            created_at: invite.created_at,
        });
        Ok(invites.collect())
    }

    /// Lets a user in who was invited.
    pub async fn accept_invite(&self, user: &User, acceptance: Acceptance) -> Result<Accepted> {
        let (hash, id) = (acceptance.token.as_deref().map(token::hash), acceptance.id.map(|id| id.to_string()));
        if hash.is_some() == id.is_some() {
            return Err(AppError::invalid_field("token", Reason::Required));
        }
        let user_id = &*user.id;
        // Everybody has a space, also those who have come for the page of somebody else.
        self.space(user_id).await?;
        let invite = sqlx::query!(
            r#"SELECT invite.id, invite.page_id, invite.role AS "role: Role", invite.created_by, invite.email,
                      space.user_id AS owner_id
               FROM memo_invite AS invite JOIN memo_page AS page ON page.id = invite.page_id AND page.trashed_at IS NULL
               JOIN memo_space AS space ON space.id = page.space_id
               WHERE invite.kind = 'invite' AND invite.expires_at > ? AND (invite.token_hash = ? OR (invite.id = ? AND invite.email IS NOT NULL))"#,
            Timestamp::now(),
            hash,
            id
        );
        let invite = invite.fetch_optional(&self.database).await?.ok_or(AppError::MemoInviteNotFound)?;
        if invite.email.is_some() && invite.email != address_of(user) {
            // Whoever only guesses the name of an invite does not learn that there is one.
            return Err(if hash.is_some() {
                AppError::MemoInviteForOther
            } else {
                AppError::MemoInviteNotFound
            });
        }
        if invite.owner_id == user_id {
            return Ok(Accepted {
                page_id: invite.page_id,
                role: Role::Owner,
            });
        }
        let step = Step::Accept {
            invite_id: &invite.id,
            is_personal: invite.email.is_some(),
            role: invite.role,
            granted_by: &invite.created_by,
        };
        let outcome = self.take_step(user_id, &invite.owner_id, &invite.page_id, &step).await?;
        Ok(Accepted {
            page_id: invite.page_id,
            role: outcome.role.unwrap_or(invite.role),
        })
    }

    /// Takes an invite back, or refuses one that was sent to the user.
    pub async fn delete_invite(&self, user: &User, id: Uuid) -> Result<()> {
        let id = id.to_string();
        let invite = sqlx::query!("SELECT page_id, email FROM memo_invite WHERE id = ? AND kind = 'invite'", id);
        let invite = invite.fetch_optional(&self.database).await?.ok_or(AppError::MemoInviteNotFound)?;
        if invite.email.is_none() || invite.email != address_of(user) {
            self.open(&user.id, &invite.page_id, Role::Manager)
                .await
                .map_err(|error| if error.is_lasting() { AppError::MemoInviteNotFound } else { error })?;
        }
        sqlx::query!("DELETE FROM memo_invite WHERE id = ?", id)
            .execute(&self.database)
            .await?;
        Ok(())
    }

    /// Asks whoever manages a page to let the user in. The answer is the same when there is no such page.
    pub async fn request_access(&self, user: &User, page_id: Uuid, new: NewAccessRequest) -> Result<()> {
        let page_id = page_id.to_string();
        let page = sqlx::query!(
            "SELECT page.title, space.user_id AS owner_id FROM memo_page AS page JOIN memo_space AS space ON space.id = page.space_id
             WHERE page.id = ? AND page.trashed_at IS NULL AND page.encryption IS NULL AND page.kind <> 'smart_folder' AND page.system_name IS NULL",
            page_id
        );
        let count = sqlx::query!(
            r#"SELECT COUNT(IF(user_id = ?, 1, NULL)) AS "of_user!", COUNT(IF(page_id = ?, 1, NULL)) AS "of_page!"
               FROM memo_invite WHERE kind = 'request' AND (user_id = ? OR page_id = ?)"#,
            user.id,
            page_id,
            user.id,
            page_id
        );
        let count = count.fetch_one(&self.database).await?;
        if count.of_user >= MAX_REQUESTS {
            return Err(AppError::MemoLimitReached);
        }
        let Some(page) = page.fetch_optional(&self.database).await? else {
            return Ok(());
        };
        let mut connection = self.database.acquire().await?;
        let has = roles(&mut connection, &user.id, &[&page_id]).await?.remove(&page_id);
        if page.owner_id == user.id || has.is_some_and(|role| role >= new.role) || count.of_page >= MAX_REQUESTS_OF_PAGE {
            return Ok(());
        }
        let id = Uuid::new_v4().to_string();
        let inserted = sqlx::query!(
            "INSERT INTO memo_invite (id, page_id, kind, user_id, role, message, created_by) VALUES (?, ?, 'request', ?, ?, ?, ?) AS new
             ON DUPLICATE KEY UPDATE role = new.role, message = new.message",
            id,
            page_id,
            user.id,
            new.role,
            new.message,
            user.id
        );
        inserted.execute(&mut *connection).await?;
        // Asking again changes the request, but nobody hears of it twice.
        let is_new = sqlx::query_scalar!(r#"SELECT EXISTS (SELECT 1 FROM memo_invite WHERE id = ?) AS "is_new: bool""#, id);
        if !is_new.fetch_one(&mut *connection).await? {
            return Ok(());
        }
        let grants = grants(&mut connection, &page_id).await?;
        let managers = deciding(&grants).into_iter().filter(|grant| grant.role == Role::Manager);
        let mut notifications = Vec::new();
        for manager in managers.map(|grant| grant.user_id.clone()).chain([page.owner_id]) {
            let data = json!({ "requestId": id, "title": page.title, "role": new.role, "from": user.name });
            notifications.push(notify(&mut connection, manager, Kind::AccessRequest, Some(&page_id), data).await?);
        }
        self.tell_of(&notifications);
        Ok(())
    }

    /// Lets somebody in who has asked, or refuses that. Whoever is refused does not hear of it.
    pub async fn answer_request(&self, user_id: &str, id: Uuid, decision: Decision) -> Result<()> {
        let id = id.to_string();
        let request = sqlx::query!(
            r#"SELECT page_id, user_id AS "user_id!" FROM memo_invite WHERE id = ? AND kind = 'request'"#,
            id
        );
        let request = request.fetch_optional(&self.database).await?.ok_or(AppError::MemoInviteNotFound)?;
        let opened = self.open(user_id, &request.page_id, Role::Manager).await;
        let opened = opened.map_err(|error| if error.is_lasting() { AppError::MemoInviteNotFound } else { error })?;
        let step = Step::Answer {
            request_id: &id,
            asked_by: &request.user_id,
            role: decision.role,
        };
        self.take_step(user_id, &opened.space.user_id, &request.page_id, &step).await?;
        Ok(())
    }

    /// Says for some pages of others whose they are, and what the user may do with them.
    pub(super) async fn shares(&self, user_id: &str, space: &Space, page_ids: &[&str]) -> Result<HashMap<String, Share>> {
        let owner = self.owner_of(space).await?;
        let mut connection = self.database.acquire().await?;
        let roles = roles(&mut connection, user_id, page_ids).await?;
        let share = |role| Share {
            role,
            owner: owner.clone(),
        };
        Ok(roles.into_iter().map(|(id, role)| (id, share(role))).collect())
    }
}

impl<'a> Step<'a> {
    /// Who sees more afterwards.
    fn newcomer(&self, user_id: &'a str) -> &'a str {
        match self {
            Self::Answer { asked_by, .. } => asked_by,
            _ => user_id,
        }
    }
}

impl Clerk<'_> {
    async fn take(mut self, step: &Step<'_>) -> Result<Outcome> {
        match *step {
            Step::ChangeRole { member_id, role } => self.change_role(member_id, role).await,
            Step::Remove { member_id } => self.remove(member_id).await,
            Step::Inherit(inherits) => self.inherit(inherits).await,
            Step::Invite { invite, token_hash, from } => self.invite(invite, token_hash, from).await,
            Step::Accept {
                invite_id,
                is_personal,
                role,
                granted_by,
            } => self.accept(invite_id, is_personal, role, granted_by).await,
            Step::Answer {
                request_id,
                asked_by,
                role,
            } => self.answer(request_id, asked_by, role).await,
            Step::LetIn { role, granted_by } => self.let_in(self.user_id, role, granted_by).await,
        }
    }

    /// Notes that somebody may see more or less than before.
    async fn record(&mut self) -> Result<()> {
        Ok(self.space.record_access(self.connection, self.page_id).await?)
    }

    async fn page(&mut self) -> Result<Page> {
        let page = Page::find(self.connection, &self.space.id, self.page_id).await?;
        page.refuse_to_share()?;
        Ok(page)
    }

    async fn grant(&mut self, member_id: &str, role: Role, granted_by: &str) -> sqlx::Result<()> {
        sqlx::query!(
            "INSERT INTO memo_grant (page_id, user_id, role, granted_by) VALUES (?, ?, ?, ?) AS new
             ON DUPLICATE KEY UPDATE role = new.role, granted_by = new.granted_by",
            self.page_id,
            member_id,
            role,
            granted_by
        )
        .execute(&mut *self.connection)
        .await?;
        Ok(())
    }

    async fn role_of(&mut self, member_id: &str) -> sqlx::Result<Option<Role>> {
        Ok(roles(self.connection, member_id, &[self.page_id]).await?.remove(self.page_id))
    }

    async fn change_role(&mut self, member_id: &str, role: Role) -> Result<Outcome> {
        let known = grants(self.connection, self.page_id).await?;
        if !known.iter().any(|grant| grant.user_id == member_id) {
            return Err(AppError::MemoMemberNotFound);
        }
        self.grant(member_id, role, self.user_id).await?;
        if self.role_of(member_id).await?.is_some_and(|now| now != role) {
            return Err(AppError::MemoAccessInherited);
        }
        self.record().await?;
        Ok(Outcome::default())
    }

    async fn remove(&mut self, member_id: &str) -> Result<Outcome> {
        let deleted = sqlx::query!("DELETE FROM memo_grant WHERE page_id = ? AND user_id = ?", self.page_id, member_id);
        if deleted.execute(&mut *self.connection).await?.rows_affected() == 0 {
            return Err(if self.role_of(member_id).await?.is_some() {
                AppError::MemoAccessInherited
            } else {
                AppError::MemoMemberNotFound
            });
        }
        self.record().await?;
        Ok(Outcome::default())
    }

    async fn inherit(&mut self, inherits: bool) -> Result<Outcome> {
        if !inherits {
            let grants = grants(self.connection, self.page_id).await?;
            for inherited in deciding(&grants).into_iter().filter(|grant| grant.depth > 1) {
                self.grant(&inherited.user_id, inherited.role, self.user_id).await?;
            }
        }
        sqlx::query!(
            "UPDATE memo_page SET inherits_access = ?, revision = revision + 1 WHERE id = ?",
            inherits,
            self.page_id
        )
        .execute(&mut *self.connection)
        .await?;
        self.record().await?;
        Ok(Outcome::default())
    }

    async fn invite(&mut self, invite: &Invite, token_hash: &str, from: &str) -> Result<Outcome> {
        let page = self.page().await?;
        // Another one to the same address takes its place.
        sqlx::query!(
            "DELETE FROM memo_invite WHERE page_id = ? AND kind = 'invite' AND (email = ? OR expires_at < ?)",
            self.page_id,
            invite.email,
            invite.created_at
        )
        .execute(&mut *self.connection)
        .await?;
        refuse_if_full(self.connection, self.page_id).await?;
        sqlx::query!(
            "INSERT INTO memo_invite (id, page_id, kind, email, role, token_hash, created_by, expires_at, created_at)
             VALUES (?, ?, 'invite', ?, ?, ?, ?, ?, ?)",
            invite.id,
            self.page_id,
            invite.email,
            invite.role,
            token_hash,
            self.user_id,
            invite.expires_at,
            invite.created_at
        )
        .execute(&mut *self.connection)
        .await?;
        let mut outcome = Outcome::default();
        if let Some(invited) = user_with(self.connection, invite.email.as_deref()).await? {
            let data = json!({ "inviteId": invite.id, "title": page.title, "role": invite.role, "from": from });
            let notification = notify(self.connection, invited, Kind::Invite, None, data).await?;
            outcome.notifications.push(notification);
        }
        Ok(outcome)
    }

    async fn accept(&mut self, invite_id: &str, is_personal: bool, role: Role, granted_by: &str) -> Result<Outcome> {
        self.page().await?;
        let is_left = sqlx::query_scalar!("SELECT 1 FROM memo_invite WHERE id = ? FOR UPDATE", invite_id);
        if is_left.fetch_optional(&mut *self.connection).await?.is_none() {
            return Err(AppError::MemoInviteNotFound);
        }
        if is_personal {
            sqlx::query!("DELETE FROM memo_invite WHERE id = ?", invite_id)
                .execute(&mut *self.connection)
                .await?;
        }
        self.let_in(self.user_id, role, granted_by).await
    }

    async fn answer(&mut self, request_id: &str, asked_by: &str, role: Option<Role>) -> Result<Outcome> {
        let deleted = sqlx::query!("DELETE FROM memo_invite WHERE id = ?", request_id);
        if deleted.execute(&mut *self.connection).await?.rows_affected() == 0 {
            return Err(AppError::MemoInviteNotFound);
        }
        let Some(role) = role else {
            return Ok(Outcome::default());
        };
        let page = self.page().await?;
        let mut outcome = self.let_in(asked_by, role, self.user_id).await?;
        let data = json!({ "title": page.title, "role": outcome.role, "isGranted": true });
        let notification = notify(self.connection, asked_by.to_owned(), Kind::AccessRequest, Some(self.page_id), data).await?;
        outcome.notifications.push(notification);
        Ok(outcome)
    }

    /// Somebody who may do more already keeps that.
    async fn let_in(&mut self, member_id: &str, role: Role, granted_by: &str) -> Result<Outcome> {
        let known = sqlx::query!(
            r#"SELECT role AS "role: Role" FROM memo_grant WHERE page_id = ? AND user_id = ?"#,
            self.page_id,
            member_id
        );
        let known = known.fetch_optional(&mut *self.connection).await?.map(|known| known.role);
        if known.is_none() {
            refuse_if_full(self.connection, self.page_id).await?;
        }
        let role = known.map_or(role, |known| known.max(role));
        self.grant(member_id, role, granted_by).await?;
        self.record().await?;
        Ok(Outcome {
            role: Some(role),
            notifications: Vec::new(),
        })
    }
}

impl Member {
    fn new(grant: Grant, shows_email: bool, visible: &HashSet<String>) -> Self {
        let is_visible = visible.contains(&grant.page_id);
        Self {
            person: Person {
                id: grant.user_id,
                name: grant.name,
                image: grant.image,
            },
            email: shows_email.then_some(grant.email),
            role: grant.role,
            page_id: is_visible.then_some(grant.page_id),
            page_title: is_visible.then_some(grant.page_title),
            is_inherited: grant.depth > 1,
            created_at: grant.created_at,
        }
    }
}

async fn invites(connection: &mut MySqlConnection, page_id: &str) -> sqlx::Result<Vec<Invite>> {
    sqlx::query_as!(
        Invite,
        r#"SELECT id, email, role AS "role: Role", expires_at AS "expires_at: Timestamp", created_at AS "created_at: Timestamp"
           FROM memo_invite WHERE page_id = ? AND kind = 'invite' AND expires_at > ? ORDER BY created_at, id"#,
        page_id,
        Timestamp::now()
    )
    .fetch_all(connection)
    .await
}

async fn requests(connection: &mut MySqlConnection, page_id: &str) -> sqlx::Result<Vec<AccessRequest>> {
    let requests = sqlx::query!(
        r#"SELECT invite.id, invite.role AS "role: Role", invite.message, invite.created_at AS "created_at: Timestamp",
                  user.id AS user_id, user.name, user.image, user.email
           FROM memo_invite AS invite JOIN user ON user.id = invite.user_id
           WHERE invite.page_id = ? AND invite.kind = 'request' ORDER BY invite.created_at, invite.id"#,
        page_id
    );
    let requests = requests.fetch_all(connection).await?.into_iter().map(|request| AccessRequest {
        id: request.id,
        person: Person {
            id: request.user_id,
            name: request.name,
            image: request.image,
        },
        email: request.email,
        role: request.role,
        message: request.message,
        created_at: request.created_at,
    });
    Ok(requests.collect())
}

/// Finds the user who has an address. Others may only have claimed it.
async fn user_with(connection: &mut MySqlConnection, email: Option<&str>) -> sqlx::Result<Option<String>> {
    let Some(email) = email else { return Ok(None) };
    let user = sqlx::query!("SELECT id, email FROM user WHERE email = ? AND email_verified", email);
    let user = user.fetch_optional(connection).await?;
    Ok(user.filter(|user| user.email.to_lowercase() == email).map(|user| user.id))
}

async fn notify(
    connection: &mut MySqlConnection,
    user_id: String,
    kind: Kind,
    page_id: Option<&str>,
    data: Value,
) -> sqlx::Result<(String, u64)> {
    let new = NewNotification {
        user_id: &user_id,
        kind,
        actor_id: None,
        page_id,
        schedule_id: None,
        data,
    };
    let id = new.insert(connection).await?;
    Ok((user_id, id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(user_id: &str, depth: u64, role: Role) -> Grant {
        Grant {
            page_id: depth.to_string(),
            page_title: String::new(),
            depth,
            role,
            created_at: Timestamp::now(),
            user_id: user_id.to_owned(),
            name: String::new(),
            image: None,
            email: String::new(),
        }
    }

    #[test]
    fn names_the_grant_that_counts() {
        let grants = [
            grant("a", 1, Role::Viewer),
            grant("a", 2, Role::Editor),
            grant("b", 1, Role::Editor),
            grant("b", 3, Role::Editor),
            grant("c", 1, Role::None),
            grant("c", 2, Role::Manager),
            grant("d", 2, Role::None),
            grant("d", 3, Role::Manager),
            grant("e", 1, Role::Viewer),
            grant("e", 2, Role::None),
            grant("e", 3, Role::Manager),
        ];
        let deciding: Vec<_> = deciding(&grants)
            .into_iter()
            .map(|grant| (&*grant.user_id, grant.depth, grant.role))
            .collect();
        assert_eq!(
            deciding,
            [
                ("a", 2, Role::Editor),
                ("b", 1, Role::Editor),
                ("c", 1, Role::None),
                ("e", 1, Role::Viewer),
            ]
        );
    }
}
