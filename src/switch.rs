use std::{
    collections::HashMap,
    error::Error,
    io::Write,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use axum::http::Method;
use sqlx::{Connection, MySqlConnection, MySqlExecutor, MySqlPool, query};
use strum::{EnumString, IntoStaticStr};
use tokio::time::timeout;

use crate::{domain::Domain, error::AppError, routes};

/// How long what was read counts. Tests change the switches and look at once.
const LIFETIME: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 5 });
/// Requests do not wait longer for the switches, because the last ones that were read still count. A server that has just started has
/// none, so tests, which are all such servers, wait even when the machine is busy.
const READ_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 60 } else { 1 });
/// When clients may ask again.
const RETRY_AFTER: Duration = Duration::from_mins(1);

/// What an application does at the moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, EnumString, IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum Mode {
    On,
    /// Only answers requests that read. These may still store something, such as when a session was used.
    ReadOnly,
    Off,
}

type Modes = Arc<HashMap<Domain, Mode>>;

/// Decides which applications answer. Those that do not are temporarily unavailable, which clients take for a reason to try again.
#[derive(Clone)]
pub struct Switches(Arc<Inner>);

struct Inner {
    database: MySqlPool,
    /// Off whatever the database says, or while it does not work. Those that are not complete yet are among them.
    forced_off: Vec<Domain>,
    /// Their settings could not be read.
    misconfigured: Vec<Domain>,
    lifetime: Duration,
    last: Mutex<Last>,
    reading: tokio::sync::Mutex<()>,
}

/// What was read last.
#[derive(Clone, Default)]
struct Last {
    /// Missing until the database has answered once.
    modes: Option<Modes>,
    tried_at: Option<Instant>,
}

impl Mode {
    pub fn name(self) -> &'static str {
        self.into()
    }
}

impl Switches {
    pub fn new(database: MySqlPool, forced_off: &[String], misconfigured: Vec<Domain>) -> Self {
        let forced_off = forced_off.iter().filter_map(|name| {
            let app = app(name);
            if app.is_none() {
                tracing::error!(name, "HUB_DOMAINS_OFF names an application that does not exist");
            }
            app
        });
        Self::with_lifetime(database, forced_off.chain(incomplete_apps()).collect(), misconfigured, LIFETIME)
    }

    fn with_lifetime(database: MySqlPool, forced_off: Vec<Domain>, misconfigured: Vec<Domain>, lifetime: Duration) -> Self {
        Self(Arc::new(Inner {
            database,
            forced_off,
            misconfigured,
            lifetime,
            last: Mutex::default(),
            reading: tokio::sync::Mutex::default(),
        }))
    }

    /// What an application does. Until the database has said so once, applications are off. One that was switched off while its data is
    /// moved must not store anything because the database is slow. The parts of the hub itself are always on.
    pub async fn mode(&self, domain: Domain) -> Mode {
        if !domain.is_app() {
            return Mode::On;
        }
        if self.0.forced_off.contains(&domain) || self.is_misconfigured(domain) {
            return Mode::Off;
        }
        let modes = self.0.modes().await;
        modes.map_or(Mode::Off, |modes| modes.get(&domain).copied().unwrap_or(Mode::On))
    }

    pub fn is_misconfigured(&self, domain: Domain) -> bool {
        self.0.misconfigured.contains(&domain)
    }

    /// Why an application does not answer a request, if it does not.
    pub async fn refusal(&self, domain: Domain, method: &Method) -> Option<AppError> {
        if self.is_misconfigured(domain) {
            return Some(AppError::ServiceNotConfigured);
        }
        let is_open = match self.mode(domain).await {
            Mode::On => true,
            Mode::ReadOnly => matches!(*method, Method::GET | Method::HEAD),
            Mode::Off => false,
        };
        (!is_open).then_some(AppError::ServiceUnavailable(RETRY_AFTER))
    }
}

impl Inner {
    fn last(&self) -> Last {
        self.last.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn is_recent(&self, last: &Last) -> bool {
        last.tried_at.is_some_and(|tried_at| tried_at.elapsed() < self.lifetime)
    }

    /// Reads the switches again when it is time. One request does so, while the others go on with what was read before.
    async fn modes(&self) -> Option<Modes> {
        let last = self.last();
        if self.is_recent(&last) {
            return last.modes;
        }
        let _reading = match self.reading.try_lock() {
            Ok(reading) => reading,
            Err(_) if last.modes.is_some() => return last.modes,
            Err(_) => self.reading.lock().await,
        };
        let last = self.last();
        if self.is_recent(&last) {
            return last.modes;
        }
        let modes = match timeout(READ_TIMEOUT, read(&self.database)).await {
            Ok(Ok(modes)) => Some(Arc::new(modes)),
            Ok(Err(error)) => {
                tracing::warn!(%error, "the switches of the applications could not be read");
                last.modes
            }
            Err(_) => {
                tracing::warn!("the switches of the applications took too long to read");
                last.modes
            }
        };
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) = Last {
            modes: modes.clone(),
            tried_at: Some(Instant::now()),
        };
        modes
    }
}

fn app(name: &str) -> Option<Domain> {
    name.parse().ok().filter(|domain: &Domain| domain.is_app())
}

/// The applications that lack addresses. Tests treat all as complete, to try on empty ones what holds for every application.
fn incomplete_apps() -> impl Iterator<Item = Domain> {
    Domain::apps().filter(|app| !cfg!(test) && !routes::is_complete(*app))
}

async fn read(database: impl MySqlExecutor<'_>) -> sqlx::Result<HashMap<Domain, Mode>> {
    let rows = query!("SELECT domain, mode FROM domain_switch").fetch_all(database).await?;
    let modes = rows.into_iter().filter_map(|row| {
        // Whoever wrote something that nobody understands wanted to change something, and off is the safe way to get it wrong.
        Some((app(&row.domain)?, row.mode.parse().unwrap_or(Mode::Off)))
    });
    Ok(modes.collect())
}

/// Switches an application, if one is named, and shows what each of them does. Running servers notice within seconds.
pub async fn switch_app(database_url: &str, change: Option<(&str, &str)>, mut output: impl Write) -> Result<(), Box<dyn Error>> {
    let change = change
        .map(|(name, mode)| {
            let names: Vec<_> = Domain::apps().map(Domain::name).collect();
            let app = app(name).ok_or_else(|| format!("앱은 {} 가운데 하나입니다", names.join(", ")))?;
            let mode: Mode = mode.parse().map_err(|_| "상태는 on, read_only, off 가운데 하나입니다")?;
            if mode != Mode::Off && incomplete_apps().any(|incomplete| incomplete == app) {
                return Err(format!("{name} 의 주소를 아직 다 만들지 않은 이미지라 켤 수 없습니다"));
            }
            Ok::<_, String>((app, mode))
        })
        .transpose()?;
    let mut connection = MySqlConnection::connect(database_url).await?;
    if let Some((app, mode)) = change {
        query!(
            "INSERT INTO domain_switch (domain, mode) VALUES (?, ?) AS new
             ON DUPLICATE KEY UPDATE mode = new.mode, note = NULL, changed_by = NULL, changed_at = NOW(3)",
            app.name(),
            mode.name()
        )
        .execute(&mut connection)
        .await?;
    }
    let modes = read(&mut connection).await?;
    for app in Domain::apps() {
        let mode = modes.get(&app).copied().unwrap_or(Mode::On).name();
        let note = if incomplete_apps().any(|incomplete| incomplete == app) {
            " (주소를 아직 다 만들지 않아 늘 503 입니다)"
        } else {
            ""
        };
        writeln!(output, "{}: {mode}{note}", app.name())?;
    }
    Ok(connection.close().await?)
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;
    use crate::{
        MigrationCommand, migrate,
        testing::{create_empty_database, drop_database},
    };

    const LONG: Duration = Duration::from_secs(600);

    #[tokio::test]
    async fn starts_with_every_application_off() {
        let url = create_empty_database("switch").await;
        migrate(url.as_str(), MigrationCommand::Apply, io::sink()).await.unwrap();
        let database = MySqlPool::connect(url.as_str()).await.unwrap();
        let switches = Switches::with_lifetime(database.clone(), vec![Domain::Trip], vec![Domain::Iidx], Duration::ZERO);
        for app in Domain::apps() {
            assert_eq!(switches.mode(app).await, Mode::Off, "{app:?}");
        }
        assert_eq!(switches.mode(Domain::Blog).await, Mode::On);

        for app in ["rbms", "trip", "iidx"] {
            let mut output = Vec::new();
            switch_app(url.as_str(), Some((app, "on")), &mut output).await.unwrap();
            assert!(String::from_utf8(output).unwrap().contains(&format!("{app}: on")));
        }
        assert!(switches.refusal(Domain::Rbms, &Method::POST).await.is_none());
        // The settings of the server count more than the database.
        assert_eq!(switches.mode(Domain::Trip).await, Mode::Off);
        assert!(matches!(
            switches.refusal(Domain::Iidx, &Method::GET).await,
            Some(AppError::ServiceNotConfigured)
        ));

        switch_app(url.as_str(), Some(("rbms", "read_only")), io::sink()).await.unwrap();
        assert!(switches.refusal(Domain::Rbms, &Method::GET).await.is_none());
        assert!(switches.refusal(Domain::Rbms, &Method::HEAD).await.is_none());
        for method in [Method::POST, Method::PUT, Method::DELETE, Method::OPTIONS] {
            let refusal = switches.refusal(Domain::Rbms, &method).await;
            assert!(matches!(refusal, Some(AppError::ServiceUnavailable(_))), "{method}");
        }
        for (app, mode) in [("blog", "off"), ("nothing", "off"), ("rbms", "maybe")] {
            assert!(
                switch_app(url.as_str(), Some((app, mode)), io::sink()).await.is_err(),
                "{app} {mode}"
            );
        }
        database.close().await;
        // Without the database, what was read last still counts.
        assert_eq!(switches.mode(Domain::Rbms).await, Mode::ReadOnly);
        let unknown = Switches::with_lifetime(database, Vec::new(), Vec::new(), Duration::ZERO);
        assert_eq!(unknown.mode(Domain::Rbms).await, Mode::Off);
        assert_eq!(unknown.mode(Domain::Mail).await, Mode::On);
        drop_database(&url).await;
    }

    #[tokio::test]
    async fn remembers_what_it_read() {
        let url = create_empty_database("switch_memory").await;
        migrate(url.as_str(), MigrationCommand::Apply, io::sink()).await.unwrap();
        let database = MySqlPool::connect(url.as_str()).await.unwrap();
        let switches = Switches::with_lifetime(database.clone(), Vec::new(), Vec::new(), LONG);
        assert_eq!(switches.mode(Domain::Luck).await, Mode::Off);
        switch_app(url.as_str(), Some(("luck", "on")), io::sink()).await.unwrap();
        assert_eq!(switches.mode(Domain::Luck).await, Mode::Off);
        database.close().await;
        drop_database(&url).await;
    }
}
