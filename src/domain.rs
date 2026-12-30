use strum::{EnumIter, EnumString, IntoEnumIterator, IntoStaticStr};

/// A part of the server. Its name is the same in the records, the switches, the turns for heavy work and the scheduled jobs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, EnumIter, EnumString, IntoStaticStr)]
#[strum(serialize_all = "kebab-case")]
pub enum Domain {
    Luck,
    Lazy,
    Iidx,
    Trip,
    Rbms,
    Ai,
    Auth,
    Badge,
    Blog,
    Caldav,
    Calendar,
    Drive,
    Mail,
    Memo,
    Resume,
    Trender,
    /// What the hub answers itself, such as whether it works.
    Api,
    /// Everything outside of the API, such as icons.
    Web,
}

impl Domain {
    /// The part that answers a path.
    pub fn of(path: &str) -> Self {
        let mut segments = path.split('/').skip(1);
        match (segments.next(), segments.next()) {
            (Some("api"), segment) => segment.and_then(Self::of_api).unwrap_or(Self::Api),
            (Some("caldav" | ".well-known"), _) => Self::Caldav,
            (Some("upload"), None) => Self::Drive,
            _ => Self::Web,
        }
    }

    /// The part that has a segment below `/api`. Every segment has to be here, so that nothing new is taken for the hub itself.
    fn of_api(segment: &str) -> Option<Self> {
        Some(match segment {
            "luck" => Self::Luck,
            "lazy" => Self::Lazy,
            "iidx" => Self::Iidx,
            "trip" => Self::Trip,
            "rbms" => Self::Rbms,
            "ai" => Self::Ai,
            "auth" => Self::Auth,
            "badge" | "image" => Self::Badge,
            "blog" => Self::Blog,
            "calendar" => Self::Calendar,
            "drive" => Self::Drive,
            "mail" => Self::Mail,
            "memo" => Self::Memo,
            "resume" => Self::Resume,
            "trender" => Self::Trender,
            "admin" | "health" | "jobs" | "logs" | "me" | "metrics" => Self::Api,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        self.into()
    }

    /// The name in the records, which other services write to as well.
    pub fn service(self) -> String {
        format!("b-hub-{}", self.name())
    }

    /// The applications that share this server. Each can be switched off without the others.
    pub fn apps() -> impl Iterator<Item = Self> {
        Self::iter().filter(|domain| domain.is_app())
    }

    pub const fn is_app(self) -> bool {
        matches!(self, Self::Luck | Self::Lazy | Self::Iidx | Self::Trip | Self::Rbms)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeSet,
        fs,
        path::{Path, PathBuf},
    };

    use regex::Regex;

    use super::*;

    /// What applications may use. Everything else in `lib.rs` belongs to one part of the hub, or to another application.
    const SHARED: &[&str] = &[
        "access",
        "ai",
        "api_grant",
        "api_token",
        "auth",
        "background",
        "cipher",
        "config",
        "domain",
        "error",
        "extract",
        "filename",
        "golden",
        "heavy",
        "image_header",
        "image_type",
        "javascript",
        "jobs",
        "like",
        "listing",
        "logs",
        "mask",
        "outbound",
        "password",
        "public_url",
        "rate_limit",
        "response",
        "rich_text",
        "services",
        "signed_state",
        "site",
        "site_session",
        "sql",
        "storage",
        "switch",
        "testing",
        "text",
        "time",
        "token",
        "uri",
        "user_cleanup",
        "visits",
    ];
    /// The only table of the hub that applications may read and refer to, but not change. Those who sign in there are users of the applications too.
    const USERS: &str = "user";
    /// The keys of users for language models, and what they have used. Applications ask the module `ai`, and only tests touch the tables.
    const AI: [&str; 2] = ["ai_providers", "ai_usage"];
    /// Handlers that several applications add to their routes.
    const SHARED_ROUTES: &str = "crate::routes::site_auth";
    /// Where the applications are put together.
    const ASSEMBLY: &[&str] = &["lib.rs", "config.rs", "state.rs", "routes/mod.rs", "routes/jobs.rs"];

    #[test]
    fn names_the_part_that_answers_a_path() {
        for (path, service) in [
            ("/api/badge/image", "b-hub-badge"),
            ("/api/badge/fonts", "b-hub-badge"),
            ("/api/image", "b-hub-badge"),
            ("/api/trender/sources/status", "b-hub-trender"),
            ("/api/rbms/health", "b-hub-rbms"),
            ("/api/luck", "b-hub-luck"),
            ("/api/health", "b-hub-api"),
            ("/api/metrics/ingest", "b-hub-api"),
            ("/api/caldav", "b-hub-api"),
            ("/api", "b-hub-api"),
            ("/caldav/token/", "b-hub-caldav"),
            ("/.well-known/caldav", "b-hub-caldav"),
            ("/upload", "b-hub-drive"),
            ("/admin/users", "b-hub-web"),
            ("/", "b-hub-web"),
        ] {
            assert_eq!(Domain::of(path).service(), service, "{path}");
        }
    }

    #[test]
    fn knows_every_part_of_the_api() {
        let routes = include_str!("routes/mod.rs");
        let segment = Regex::new(r#"\.(?:route|nest)\(\s*"/([a-z-]+)"#).unwrap();
        let segments: BTreeSet<_> = segment.captures_iter(routes).map(|found| found.extract::<1>().1[0]).collect();
        assert!(segments.len() > 20, "{segments:?}");
        for segment in segments.into_iter().filter(|segment| *segment != "api") {
            assert!(
                Domain::of_api(segment).is_some(),
                "Domain::of_api has to name the part of /api/{segment}"
            );
        }
    }

    /// The modules that `crate::` leads to, also when several are named between braces.
    fn modules_of_crate(code: &str) -> BTreeSet<String> {
        let mut modules = BTreeSet::new();
        for (start, _) in code.match_indices("crate::") {
            let rest = &code[start + "crate::".len()..];
            let mut depth = 0;
            let mut name = String::new();
            let mut is_first = true;
            for character in rest.chars() {
                match character {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    ',' if depth == 1 => is_first = true,
                    _ if character.is_alphanumeric() || character == '_' => {
                        if is_first && depth <= 1 {
                            name.push(character);
                        }
                        continue;
                    }
                    _ => {}
                }
                if !name.is_empty() {
                    modules.insert(std::mem::take(&mut name));
                    is_first = false;
                }
                if depth <= 0 && !character.is_whitespace() {
                    break;
                }
                if character == ',' && depth == 1 {
                    is_first = true;
                }
            }
        }
        modules
    }

    /// Writes the paths that begin with `super` the way they are from the root, so that they cannot hide a module.
    fn without_super(path: &Path, code: &str) -> String {
        let mut place: Vec<_> = path
            .with_extension("")
            .iter()
            .map(|part| part.to_str().unwrap().to_owned())
            .collect();
        place.retain(|part| part != "mod");
        let chain = Regex::new(r"\b(?:super::)+").unwrap();
        chain
            .replace_all(code, |found: &regex::Captures<'_>| {
                let levels = found[0].matches("super::").count();
                let parents = &place[..place.len().saturating_sub(levels)];
                parents.iter().fold("crate::".to_owned(), |path, part| format!("{path}{part}::"))
            })
            .into_owned()
    }

    /// Everything that a file of an application uses although it belongs to somebody else.
    fn trespasses(app: Domain, path: &Path, code: &str, modules: &[&str], tables: &[&str]) -> Vec<String> {
        let own = app.name();
        let comments = Regex::new(r"(?m)^\s*//.*$").unwrap();
        let code = comments.replace_all(code, "");
        let code = without_super(path, &code);
        let is_route = path.starts_with("routes");
        let code = code.replace(SHARED_ROUTES, "");
        let own_routes = format!("crate::routes::{own}");
        let used = modules_of_crate(&code.replace(&own_routes, if is_route { "" } else { "crate::routes" }));
        let foreign_modules = modules
            .iter()
            .filter(|module| used.contains(**module) && **module != own && !SHARED.contains(module))
            .map(|module| format!("{}: {own} uses the module {module}", path.display()));

        let prefix = format!("{own}_");
        let other_prefixes: Vec<_> = Domain::apps()
            .filter(|other| *other != app)
            .map(|other| format!("{}_", other.name()))
            .collect();
        let word = Regex::new(r"\w+").unwrap();
        let words: BTreeSet<_> = word.find_iter(&code).map(|word| word.as_str()).collect();
        let statement = Regex::new(r"(?i)\b(?:from|join|into|update|table)\s+`?(\w+)").unwrap();
        let in_statements: BTreeSet<_> = statement.captures_iter(&code).map(|found| found.extract::<1>().1[0]).collect();
        let change = Regex::new(&format!(
            r"(?i)\b(?:(?:delete(?:\s+from)?|into|update|table)\s+`?{USERS}\b|set\s+`?{USERS}`?\.)"
        ))
        .unwrap();
        // Tests make the users that they need.
        let served = code.split("#[cfg(test)]\nmod tests").next().unwrap();
        let is_test = path.ends_with("tests.rs") || path.ends_with("testing.rs");
        let changes_users = !path.ends_with("tests.rs") && change.is_match(served);
        let foreign_tables = tables
            .iter()
            .filter(|table| {
                !table.starts_with(&prefix)
                    && (**table != USERS || changes_users)
                    && !(AI.contains(table) && (is_test || !served.contains(**table)))
            })
            .filter(|table| {
                in_statements.contains(**table) || words.contains(**table) && other_prefixes.iter().any(|other| table.starts_with(other))
            })
            .map(|table| format!("{}: {own} uses the table {table}", path.display()));
        foreign_modules.chain(foreign_tables).collect()
    }

    fn rust_files(directory: &Path) -> Vec<PathBuf> {
        let entries = fs::read_dir(directory).unwrap().map(|entry| entry.unwrap().path());
        entries
            .flat_map(|path| if path.is_dir() { rust_files(&path) } else { vec![path] })
            .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
            .collect()
    }

    fn read_folder(name: &str) -> String {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join(name);
        let files = fs::read_dir(folder)
            .unwrap()
            .map(|file| fs::read_to_string(file.unwrap().path()).unwrap());
        files.collect()
    }

    fn captures<'a>(pattern: &str, text: &'a str) -> Vec<&'a str> {
        let pattern = Regex::new(pattern).unwrap();
        pattern.captures_iter(text).map(|found| found.extract::<1>().1[0]).collect()
    }

    #[test]
    fn applications_only_use_what_is_theirs() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let modules = captures(r"(?m)^(?:pub )?mod (\w+);", include_str!("lib.rs"));
        for shared in SHARED {
            assert!(modules.contains(shared), "{shared} is no module");
        }
        let migrations = read_folder("database/migrations");
        let tables = captures(r"CREATE TABLE `(\w+)`", &migrations);
        let mut problems = Vec::new();
        for path in rust_files(&root) {
            let code = fs::read_to_string(&path).unwrap();
            let path = path.strip_prefix(&root).unwrap();
            let owner = path.strip_prefix("routes").unwrap_or(path).iter().next().unwrap().to_str().unwrap();
            match Domain::apps().find(|app| app.name() == owner.trim_end_matches(".rs")) {
                Some(app) => problems.extend(trespasses(app, path, &code, &modules, &tables)),
                None if ASSEMBLY.iter().any(|file| path == Path::new(file)) => {}
                None => {
                    // Tests may use the applications to try what holds for all of them.
                    let code = code.split("#[cfg(test)]\nmod tests").next().unwrap();
                    let used = modules_of_crate(&without_super(path, code));
                    let apps = Domain::apps().filter(|app| used.contains(app.name()));
                    problems.extend(apps.map(|app| format!("{}: uses the application {}", path.display(), app.name())));
                }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn tables_of_applications_only_refer_to_each_other() {
        for app in Domain::apps() {
            let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("database/migrations");
            for file in fs::read_dir(folder).unwrap().map(|file| file.unwrap().path()) {
                let name = file.file_name().unwrap().to_str().unwrap();
                if name.split('_').nth(1) == Some(app.name()) {
                    let sql = fs::read_to_string(&file).unwrap();
                    for table in captures(r"(?i)REFERENCES\s+`?(\w+)", &sql) {
                        let is_known = table == USERS || table.starts_with(&format!("{}_", app.name()));
                        assert!(is_known, "{name} refers to {table}");
                    }
                }
            }
        }
    }

    #[test]
    fn notices_what_belongs_to_somebody_else() {
        let modules = ["blog", "error", "routes", "trip", "rbms", "middleware"];
        let tables = ["user", "session", "trip_day", "rbms_score", "domain_switch"];
        let found = |path: &str, code: &str| trespasses(Domain::Rbms, Path::new(path), code, &modules, &tables).len();
        for code in [
            "use crate::trip::Trip;",
            "use crate::{\n    error::{AppError, Result},\n    trip::Trip,\n};",
            "use crate::{trip, error::AppError};",
            "use super::super::trip::Trip;",
            "let post = crate::blog::Post::default();",
            "use crate::routes::rbms;",
            "use crate::middleware::cors;",
            r#"query!("SELECT * FROM trip_day")"#,
            r#"query!("SELECT * FROM rbms_score JOIN session ON TRUE")"#,
            r#"query!("SELECT * FROM rbms_score, trip_day")"#,
            r#"query!("UPDATE `domain_switch` SET mode = 'on'")"#,
            r#"query!("UPDATE user SET role = 'admin' WHERE id = ?")"#,
            r#"query!("UPDATE rbms_score JOIN user ON TRUE SET user.role = 'admin'")"#,
            r#"query!("INSERT INTO `user` (id) VALUES (?)")"#,
            r#"query!("DELETE FROM user WHERE id = ?")"#,
            r#"query!("DELETE user FROM user JOIN rbms_score ON TRUE")"#,
            r#"query!("TRUNCATE TABLE user")"#,
        ] {
            assert_eq!(found("rbms/score.rs", code), 1, "{code}");
        }
        for code in [
            "use crate::{error::{AppError, blog}, rbms::Rbms};",
            "use super::score::Score;",
            "/// Reads from trip_day.",
            r#"query!("SELECT * FROM rbms_score FOR UPDATE")"#,
            r#"query!("SELECT * FROM rbms_score JOIN user ON TRUE")"#,
            r#"query!("DELETE FROM rbms_score WHERE user_id IN (SELECT id FROM user)")"#,
            "let (user, blog) = (1, 2);",
        ] {
            assert_eq!(found("rbms/score.rs", code), 0, "{code}");
        }
        let change = r#"query!("DELETE FROM user")"#;
        assert_eq!(found("routes/rbms/tests.rs", change), 0);
        assert_eq!(found("rbms/score.rs", &format!("#[cfg(test)]\nmod tests {{ {change} }}")), 0);
        assert_eq!(found("rbms/score.rs", &format!("{change}\n#[cfg(test)]\nmod tests {{}}")), 1);
        assert_eq!(found("routes/rbms/mod.rs", "use super::trip;"), 1);
        assert_eq!(found("routes/rbms/score.rs", "use super::guard; use crate::rbms::Rbms;"), 0);
        assert_eq!(found("routes/rbms/mod.rs", "use super::site_auth;"), 0);
    }
}
