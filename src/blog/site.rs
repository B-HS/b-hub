use std::collections::HashSet;

use chrono::NaiveDate;
use garde::Validate;
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{MySqlConnection, QueryBuilder};
use url::Url;
use uuid::Uuid;

use super::Blog;
use crate::{
    error::{AppError, InvalidField, Result},
    extract::Reason,
    time::Timestamp,
};

const PROFILE_ID: i32 = 1;
const SORT_STEP: i32 = 10;
const SLUG_SUFFIX_LENGTH: usize = 8;
pub const ICONS: [&str; 22] = [
    "box",
    "mail",
    "flame",
    "calendar",
    "clover",
    "image",
    "file-text",
    "link",
    "globe",
    "wrench",
    "code",
    "terminal",
    "book-open",
    "database",
    "cloud",
    "music",
    "map",
    "shield",
    "briefcase",
    "scroll-text",
    "github",
    "paperclip",
];

/// Where a link is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::EnumString, strum::IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub enum Section {
    About,
    Tools,
}

impl Section {
    pub fn name(self) -> &'static str {
        self.into()
    }

    /// The section about the author may also contain mail addresses.
    pub fn accepts(self, href: &str) -> bool {
        let Ok(url) = Url::parse(href) else {
            return false;
        };
        match url.scheme() {
            "https" => true,
            "mailto" => self == Self::About && garde::rules::email::parse_email(url.path()).is_ok(),
            _ => false,
        }
    }
}

struct LinkRow {
    id: i32,
    slug: String,
    section: String,
    label: String,
    href: String,
    icon: String,
    sort_order: i32,
    is_hide: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteTool {
    id: i32,
    slug: String,
    label: String,
    href: String,
    icon: String,
    sort_order: i32,
    /// Only administrators learn about hidden links.
    #[serde(skip_serializing_if = "Option::is_none")]
    is_hide: Option<bool>,
}

#[derive(Serialize)]
pub struct SiteLinks {
    /// Changes whenever any link does. Writers send it back to prove that they saw the latest state.
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    about: Vec<SiteTool>,
    tools: Vec<SiteTool>,
}

#[derive(Serialize)]
pub struct SiteSettings {
    profile: Option<SiteProfile>,
    #[serde(flatten)]
    links: SiteLinks,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
struct SiteProfile {
    #[serde(deserialize_with = "single_line")]
    #[garde(length(chars, min = 1, max = 100))]
    name: String,
    #[serde(deserialize_with = "single_line")]
    #[garde(length(chars, min = 1, max = 50))]
    handle: String,
    #[serde(deserialize_with = "single_line")]
    #[garde(length(chars, min = 1, max = 100))]
    role_label: String,
    #[serde(deserialize_with = "single_line")]
    #[garde(length(chars, min = 1, max = 200))]
    tagline: String,
    #[serde(deserialize_with = "single_line")]
    #[garde(length(chars, max = 200))]
    log_bio: String,
    started_on: Option<NaiveDate>,
    #[serde(deserialize_with = "single_line")]
    #[garde(length(chars, max = 100))]
    location: String,
}

#[derive(Deserialize, Validate)]
#[serde(rename_all = "camelCase")]
#[garde(allow_unvalidated)]
#[garde(context(Section))]
struct NewLink {
    /// `null` adds a link.
    id: Option<i32>,
    #[serde(deserialize_with = "trimmed")]
    #[garde(length(chars, min = 1, max = 100))]
    label: String,
    #[serde(deserialize_with = "trimmed")]
    #[garde(length(chars, max = 500), custom(is_allowed_in))]
    href: String,
    #[garde(custom(is_known_icon))]
    icon: String,
    is_hide: bool,
}

/// The complete list of links. Existing links that are missing here are deleted.
#[derive(Deserialize, Validate)]
#[garde(allow_unvalidated)]
pub struct SiteLinkReplacement {
    #[garde(length(min = 1, max = 128))]
    version: String,
    #[garde(length(max = 30), dive(Section::About))]
    about: Vec<NewLink>,
    #[garde(length(max = 30), dive(Section::Tools))]
    tools: Vec<NewLink>,
}

/// Comes with a [`SiteLinkReplacement`] when all of the settings are saved together.
#[derive(Deserialize, Validate)]
pub struct SiteProfileReplacement {
    #[garde(dive)]
    profile: SiteProfile,
}

fn trimmed<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(String::deserialize(deserializer)?.trim().to_owned())
}

fn single_line<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let text = String::deserialize(deserializer)?;
    if text.contains(|char: char| char.is_control() || matches!(char, '\u{2028}' | '\u{2029}')) {
        return Err(serde::de::Error::custom("line breaks are not allowed"));
    }
    Ok(text.trim().to_owned())
}

fn is_known_icon(icon: &str, _: &Section) -> garde::Result {
    if ICONS.contains(&icon) {
        Ok(())
    } else {
        Err(Reason::InvalidValue.into())
    }
}

fn is_allowed_in(href: &str, section: &Section) -> garde::Result {
    if section.accepts(href) {
        Ok(())
    } else {
        Err(Reason::InvalidValue.into())
    }
}

/// Links that were stored under other rules are not shown.
fn links_in(section: Section, rows: &[LinkRow], is_admin: bool) -> Vec<SiteTool> {
    rows.iter()
        .filter(|row| row.section == section.name() && (is_admin || !row.is_hide))
        .filter(|row| section.accepts(&row.href) && ICONS.contains(&row.icon.as_str()))
        .map(|row| SiteTool {
            id: row.id,
            slug: row.slug.clone(),
            label: row.label.clone(),
            href: row.href.clone(),
            icon: row.icon.clone(),
            sort_order: row.sort_order,
            is_hide: is_admin.then_some(row.is_hide),
        })
        .collect()
}

fn public_links(rows: &[LinkRow]) -> SiteLinks {
    SiteLinks {
        version: None,
        about: links_in(Section::About, rows, false),
        tools: links_in(Section::Tools, rows, false),
    }
}

fn admin_links(rows: &[LinkRow], version: String) -> SiteLinks {
    SiteLinks {
        version: Some(version),
        about: links_in(Section::About, rows, true),
        tools: links_in(Section::Tools, rows, true),
    }
}

fn fingerprint(rows: &[LinkRow]) -> impl Serialize {
    let mut fields: Vec<_> = rows
        .iter()
        .map(|row| (row.id, &row.section, &row.label, &row.href, &row.icon, row.sort_order, row.is_hide))
        .collect();
    fields.sort_unstable_by_key(|(id, ..)| *id);
    fields
}

fn version_of(state: impl Serialize) -> Result<String> {
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(&state)?)))
}

fn settings_version(profile: Option<&SiteProfile>, rows: &[LinkRow]) -> Result<String> {
    let profile = profile.map(|profile| {
        (
            &profile.name,
            &profile.handle,
            &profile.role_label,
            &profile.tagline,
            &profile.log_bio,
            profile.started_on,
            &profile.location,
        )
    });
    version_of((profile, fingerprint(rows)))
}

async fn links(connection: &mut MySqlConnection) -> sqlx::Result<Vec<LinkRow>> {
    sqlx::query_as!(
        LinkRow,
        r#"
        SELECT id, slug, section, label, href, icon, sort_order, is_hide AS "is_hide: bool"
        FROM site_tools
        ORDER BY sort_order, id
        "#
    )
    .fetch_all(connection)
    .await
}

async fn profile(connection: &mut MySqlConnection) -> sqlx::Result<Option<SiteProfile>> {
    sqlx::query_as!(
        SiteProfile,
        "SELECT name, handle, role_label, tagline, log_bio, started_on, location FROM site_profile WHERE id = ?",
        PROFILE_ID
    )
    .fetch_optional(connection)
    .await
}

/// Makes other writers wait until the transaction ends.
async fn lock(connection: &mut MySqlConnection) -> sqlx::Result<()> {
    sqlx::query!("SELECT id FROM site_profile FOR UPDATE")
        .fetch_all(&mut *connection)
        .await?;
    sqlx::query!("SELECT id FROM site_tools FOR UPDATE").fetch_all(connection).await?;
    Ok(())
}

async fn replace_links(connection: &mut MySqlConnection, current: &[LinkRow], replacement: SiteLinkReplacement) -> Result<()> {
    let sections = [(Section::About, replacement.about), (Section::Tools, replacement.tools)];
    let requested: Vec<(Section, i32, NewLink)> = sections
        .into_iter()
        .flat_map(|(section, links)| (1..).zip(links).map(move |(position, link)| (section, position * SORT_STEP, link)))
        .collect();

    let kept: HashSet<i32> = requested.iter().filter_map(|(_, _, link)| link.id).collect();
    if kept.iter().any(|id| current.iter().all(|row| row.id != *id)) {
        return Err(AppError::BlogSiteLinkConflict);
    }
    let removed: Vec<i32> = current.iter().map(|row| row.id).filter(|id| !kept.contains(id)).collect();
    if !removed.is_empty() {
        let mut query = QueryBuilder::new("DELETE FROM site_tools WHERE id IN (");
        let mut ids = query.separated(", ");
        for id in removed {
            ids.push_bind(id);
        }
        query.push(")").build().execute(&mut *connection).await?;
    }

    let now = Timestamp::now();
    let (existing, added): (Vec<_>, Vec<_>) = requested.into_iter().partition(|(_, _, link)| link.id.is_some());
    let changed: Vec<_> = existing
        .into_iter()
        .filter_map(|(section, sort_order, link)| {
            let row = current.iter().find(|row| Some(row.id) == link.id)?;
            let is_same = row.section == section.name()
                && row.sort_order == sort_order
                && row.label == link.label
                && row.href == link.href
                && row.icon == link.icon
                && row.is_hide == link.is_hide;
            (!is_same).then(|| (section, sort_order, row.slug.clone(), link))
        })
        .collect();
    let added: Vec<_> = added
        .into_iter()
        .map(|(section, sort_order, link)| {
            let suffix = Uuid::new_v4().simple().to_string();
            (
                section,
                sort_order,
                format!("{}-{}", section.name(), &suffix[..SLUG_SUFFIX_LENGTH]),
                link,
            )
        })
        .collect();

    for rows in [changed, added] {
        if rows.is_empty() {
            continue;
        }
        let mut query = QueryBuilder::new(
            "INSERT INTO site_tools (id, slug, section, label, href, icon, sort_order, is_hide, created_at, updated_at) ",
        );
        query.push_values(rows, |mut row, (section, sort_order, slug, link)| {
            row.push_bind(link.id)
                .push_bind(slug)
                .push_bind(section.name())
                .push_bind(link.label)
                .push_bind(link.href)
                .push_bind(link.icon)
                .push_bind(sort_order)
                .push_bind(link.is_hide)
                .push_bind(now)
                .push_bind(now);
        });
        query.push(
            " AS new ON DUPLICATE KEY UPDATE section = new.section, label = new.label, href = new.href, icon = new.icon, \
             sort_order = new.sort_order, is_hide = new.is_hide, updated_at = new.updated_at",
        );
        query.build().execute(&mut *connection).await?;
    }
    Ok(())
}

async fn replace_profile(connection: &mut MySqlConnection, current: Option<&SiteProfile>, new: &SiteProfile) -> Result<()> {
    if current == Some(new) {
        return Ok(());
    }
    let now = Timestamp::now();
    sqlx::query!(
        "
        INSERT INTO site_profile (id, name, handle, role_label, tagline, log_bio, started_on, location, created_at, updated_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) AS new
        ON DUPLICATE KEY UPDATE name = new.name, handle = new.handle, role_label = new.role_label, tagline = new.tagline,
                                log_bio = new.log_bio, started_on = new.started_on, location = new.location, updated_at = new.updated_at
        ",
        PROFILE_ID,
        new.name,
        new.handle,
        new.role_label,
        new.tagline,
        new.log_bio,
        new.started_on,
        new.location,
        now,
        now
    )
    .execute(connection)
    .await?;
    Ok(())
}

impl SiteLinkReplacement {
    /// Every existing link may appear once.
    fn check_ids(&self) -> Result<()> {
        let mut seen = HashSet::new();
        let repeated: Vec<_> = [(Section::About, &self.about), (Section::Tools, &self.tools)]
            .into_iter()
            .flat_map(|(section, links)| links.iter().enumerate().map(move |(index, link)| (section, index, link.id)))
            .filter(|(_, _, id)| id.is_some_and(|id| !seen.insert(id)))
            .map(|(section, index, _)| InvalidField::new(format!("{}[{index}].id", section.name()), Reason::InvalidValue))
            .collect();
        if repeated.is_empty() {
            Ok(())
        } else {
            Err(AppError::invalid_fields(repeated))
        }
    }
}

impl Blog {
    pub async fn site_tools(&self) -> Result<Vec<SiteTool>> {
        Ok(self.site_links().await?.tools)
    }

    pub async fn site_links(&self) -> Result<SiteLinks> {
        let mut connection = self.database.acquire().await?;
        Ok(public_links(&links(&mut connection).await?))
    }

    pub async fn site_links_for_admin(&self) -> Result<SiteLinks> {
        let mut connection = self.database.acquire().await?;
        let rows = links(&mut connection).await?;
        Ok(admin_links(&rows, version_of(fingerprint(&rows))?))
    }

    pub async fn replace_site_links(&self, replacement: SiteLinkReplacement) -> Result<SiteLinks> {
        replacement.check_ids()?;
        let mut transaction = self.database.begin().await?;
        lock(&mut transaction).await?;
        let current = links(&mut transaction).await?;
        if version_of(fingerprint(&current))? != replacement.version {
            return Err(AppError::BlogSiteLinkConflict);
        }
        replace_links(&mut transaction, &current, replacement).await?;
        let rows = links(&mut transaction).await?;
        transaction.commit().await?;
        Ok(admin_links(&rows, version_of(fingerprint(&rows))?))
    }

    pub async fn site_settings(&self) -> Result<SiteSettings> {
        let mut connection = self.database.acquire().await?;
        Ok(SiteSettings {
            profile: profile(&mut connection).await?,
            links: public_links(&links(&mut connection).await?),
        })
    }

    pub async fn site_settings_for_admin(&self) -> Result<SiteSettings> {
        let mut connection = self.database.acquire().await?;
        let profile = profile(&mut connection).await?;
        let rows = links(&mut connection).await?;
        let version = settings_version(profile.as_ref(), &rows)?;
        Ok(SiteSettings {
            profile,
            links: admin_links(&rows, version),
        })
    }

    pub async fn replace_site_settings(
        &self,
        SiteProfileReplacement { profile: new }: SiteProfileReplacement,
        replacement: SiteLinkReplacement,
    ) -> Result<SiteSettings> {
        replacement.check_ids()?;
        let mut transaction = self.database.begin().await?;
        lock(&mut transaction).await?;
        let current_profile = profile(&mut transaction).await?;
        let current_links = links(&mut transaction).await?;
        if settings_version(current_profile.as_ref(), &current_links)? != replacement.version {
            return Err(AppError::BlogSiteLinkConflict);
        }
        replace_links(&mut transaction, &current_links, replacement).await?;
        replace_profile(&mut transaction, current_profile.as_ref(), &new).await?;
        let rows = links(&mut transaction).await?;
        transaction.commit().await?;
        let version = settings_version(Some(&new), &rows)?;
        Ok(SiteSettings {
            profile: Some(new),
            links: admin_links(&rows, version),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restricts_addresses_to_their_section() {
        for (href, in_about, in_tools) in [
            ("https://example.test/a", true, true),
            ("http://example.test", false, false),
            ("mailto:me@example.test", true, false),
            ("mailto:me", false, false),
            ("javascript:alert(1)", false, false),
            ("/relative", false, false),
        ] {
            assert_eq!(Section::About.accepts(href), in_about, "{href}");
            assert_eq!(Section::Tools.accepts(href), in_tools, "{href}");
        }
    }

    fn link(id: Option<i32>, href: &str) -> NewLink {
        NewLink {
            id,
            label: "이름".to_owned(),
            href: href.to_owned(),
            icon: "link".to_owned(),
            is_hide: false,
        }
    }

    #[test]
    fn points_to_addresses_that_a_section_does_not_accept() {
        let (web, mail) = ("https://example.test", "mailto:me@example.test");
        let replacement = SiteLinkReplacement {
            version: "1".to_owned(),
            about: vec![link(None, web), link(None, mail)],
            tools: vec![link(None, web), link(None, mail), link(None, "http://example.test")],
        };
        let report = replacement.validate().unwrap_err();
        let paths: Vec<_> = report.iter().map(|(path, _)| path.to_string()).collect();
        assert_eq!(paths, ["tools[1].href", "tools[2].href"]);
    }

    #[test]
    fn points_to_links_that_appear_again() {
        let replacement = |about, tools| SiteLinkReplacement {
            version: "1".to_owned(),
            about,
            tools,
        };
        let link = |id| link(id, "https://example.test");
        assert!(
            replacement(vec![link(None), link(Some(1))], vec![link(None), link(Some(2))])
                .check_ids()
                .is_ok()
        );
        let repeated = replacement(vec![link(Some(1)), link(Some(1))], vec![link(Some(2)), link(None), link(Some(1))]);
        let Err(AppError::ValidationError(invalid)) = repeated.check_ids() else {
            panic!("the links are accepted");
        };
        let paths: Vec<_> = invalid.fields.into_iter().map(|field| field.path).collect();
        assert_eq!(paths, ["about[1].id", "tools[2].id"]);
    }

    #[test]
    fn versions_match_those_of_the_original_server() {
        let row = |id, label: &str| LinkRow {
            id,
            slug: String::new(),
            section: "tools".to_owned(),
            label: label.to_owned(),
            href: "https://a.test".to_owned(),
            icon: "box".to_owned(),
            sort_order: 10,
            is_hide: false,
        };
        let expected =
            Sha256::digest(r#"[[1,"tools","가 \"나\"","https://a.test","box",10,false],[2,"tools","b","https://a.test","box",10,false]]"#);
        assert_eq!(
            version_of(fingerprint(&[row(2, "b"), row(1, "가 \"나\"")])).unwrap(),
            hex::encode(expected)
        );
    }
}
