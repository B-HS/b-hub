use std::sync::Arc;

use axum::extract::FromRef;
use sqlx::MySqlPool;

use crate::{
    Config, ConfigError, PublicUrl,
    ai::{Ai, Keys},
    api_limit::ApiLimits,
    api_token::ApiTokens,
    auth::{Auth, AuthConfig},
    background::Background,
    badge::Badges,
    blog::Blog,
    calendar::Calendar,
    config::{AppConfigs, FORMER_STORAGE_URLS},
    console::Console,
    database::{self, AppDatabases},
    domain::Domain,
    drive::{Drive, GoogleDrive},
    error::AppError,
    iidx::Iidx,
    jobs::Jobs,
    lazy::Lazy,
    logs::Logs,
    luck::Luck,
    mail::{Mail, MailConfig},
    memo::{AppBuilds, Credentials, MapToken, Memo, Neighbors, Weather},
    metrics::Metrics,
    middleware::BodyRoom,
    outbound::Outbound,
    public_url::CaldavUrl,
    rate_limit::RateLimits,
    rbms::Rbms,
    resume::Resumes,
    services::Services,
    site::Sites,
    site_session::SiteSessions,
    spool::Spool,
    storage::Storage,
    switch::Switches,
    trender::Trender,
    trip::Trip,
    user_cleanup::UserCleanups,
};

/// Sites that may keep users signed in and send them here to sign in.
const TRUSTED_DOMAINS: [&str; 3] = ["gumyo.net", "hyns.dev", "seok.dev"];

pub type SharedMetrics = Arc<Metrics>;

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("the database address is invalid")]
    Database(#[from] sqlx::Error),
}

#[derive(Clone, FromRef)]
pub struct AppState {
    pub background: Background,
    pub database: MySqlPool,
    /// Applications use these instead of `database`, so that none of them keeps the hub from working.
    pub(crate) app_databases: AppDatabases,
    pub(crate) switches: Switches,
    pub(crate) jobs: Jobs,
    pub(crate) apps: Apps,
    pub(crate) auth: Auth,
    pub(crate) sites: Sites,
    pub(crate) site_sessions: SiteSessions,
    pub(crate) user_cleanups: UserCleanups,
    pub(crate) logs: Logs,
    pub(crate) upload_server: Arc<UploadServer>,
    pub(crate) spool: Spool,
    pub(crate) limits: Arc<RateLimits>,
    pub(crate) bodies: BodyRoom,
    pub(crate) public_url: PublicUrl,
    pub(crate) caldav_url: CaldavUrl,
    pub(crate) console: Console,
    pub(crate) badges: Badges,
    pub(crate) blog: Blog,
    pub(crate) calendar: Calendar,
    pub(crate) drive: Drive,
    pub(crate) trender: Trender,
    pub(crate) ai: Ai,
    pub(crate) mail: Mail,
    pub memo: Memo,
    pub(crate) map_token: MapToken,
    pub(crate) weather: Weather,
    pub(crate) app_builds: AppBuilds,
    pub(crate) api_tokens: ApiTokens,
    pub(crate) api_limits: ApiLimits,
    pub(crate) resumes: Resumes,
    pub(crate) storage: Storage,
    pub(crate) metrics: SharedMetrics,
}

/// The applications that share this server. Their handlers ask for theirs, as in `State<Rbms>`.
#[derive(Clone)]
pub struct Apps {
    pub(crate) luck: Luck,
    pub(crate) lazy: Lazy,
    pub(crate) iidx: Iidx,
    pub(crate) trip: Trip,
    pub(crate) rbms: Rbms,
}

macro_rules! from_state {
    ($($app:ident: $kind:ty),+) => {
        $(impl FromRef<AppState> for $kind {
            fn from_ref(state: &AppState) -> Self {
                state.apps.$app.clone()
            }
        })+
    };
}

from_state!(luck: Luck, lazy: Lazy, iidx: Iidx, trip: Trip, rbms: Rbms);

/// What the addresses that take files from browsers need to know.
pub struct UploadServer {
    /// Whether this server takes files. A copy of it for tests must not store any.
    pub is_open: bool,
}

const UPLOAD_PATH: &str = "/upload";

impl AppState {
    #[allow(clippy::too_many_lines, reason = "every part of the server is made here, once")]
    pub fn new(config: Config) -> Result<Self, StartError> {
        let database = database::core(&config.database_url)?;
        let app_databases = AppDatabases::new(&config.database_url)?;
        let background = Background::default();
        let outbound = Outbound::new(config.stand_in);
        let storage =
            Storage::new(config.storage, config.storage_public_url, outbound.clone()).formerly_at(FORMER_STORAGE_URLS.map(str::to_owned));
        let google_drive = GoogleDrive::new(
            database.clone(),
            outbound.clone(),
            config.google.clone(),
            config.google_drive_root_folder_id,
        );
        let public_url = PublicUrl::new(&config.base_url);
        let caldav_url = CaldavUrl::new(config.caldav_public_url.as_ref().unwrap_or(&config.base_url));
        let console = Console::new(config.console_url);
        let logs = Logs::new(database.clone(), background.clone(), outbound.clone(), config.discord_webhook_url);
        let ai_keys = Keys::new(database.clone(), config.ai_encryption_key.as_deref());
        let ai = Ai::new(
            database.clone(),
            background.clone(),
            outbound.clone(),
            storage.clone(),
            logs.clone(),
            ai_keys.clone(),
        );
        let drive = Drive::new(
            database.clone(),
            background.clone(),
            storage.clone(),
            google_drive,
            public_url.to(UPLOAD_PATH),
            // What does not fit on the disk cannot be passed on.
            config.max_upload_bytes.min(config.upload_disk_bytes),
        );
        let mail = Mail::new(
            database.clone(),
            background.clone(),
            outbound.clone(),
            storage.clone(),
            drive.clone(),
            MailConfig {
                google: config.google.clone(),
                encryption_secret: config.mail_encryption_key.as_deref(),
                state_secret: &config.auth_secret,
                public_url: public_url.clone(),
                console: console.clone(),
            },
        );
        let services = |database: &MySqlPool| Services {
            database: database.clone(),
            background: background.clone(),
            outbound: outbound.clone(),
            logs: logs.clone(),
            ai_keys: ai_keys.with_database(database.clone()),
        };
        let sites = Sites::new(&config.apps);
        let (apps, misconfigured) = Apps::new(config.apps, &app_databases, services);
        let switches = Switches::new(database.clone(), &config.domains_off, misconfigured);
        let user_cleanups = UserCleanups::new(vec![
            Box::new(apps.iidx.clone()),
            Box::new(apps.trip.clone()),
            Box::new(apps.rbms.clone()),
        ]);
        let jobs = Jobs::new(
            app_databases.jobs.clone(),
            background.clone(),
            logs.clone(),
            switches.clone(),
            config.cron_secret,
        );
        let auth_config = AuthConfig {
            base_url: config.base_url,
            secret: config.auth_secret,
            cookie_domain: config.cookie_domain,
            trusted_domains: TRUSTED_DOMAINS.map(str::to_owned).to_vec(),
            trusted_origins: config.trusted_origins,
            console: console.clone(),
            github: config.github,
            google: config.google,
            sites: sites.clone(),
            user_cleanups: user_cleanups.clone(),
        };
        let calendar = Calendar::new(database.clone(), background.clone());
        let blog = Blog::new(database.clone(), background.clone(), storage.clone());
        let trender = Trender::new(
            database.clone(),
            background.clone(),
            outbound.clone(),
            config.trender_webhook_secret,
        );
        let auth = Auth::new(auth_config, database.clone(), outbound.clone());
        Ok(Self {
            metrics: Arc::new(Metrics::new(database.clone(), storage.clone(), background.clone())),
            api_tokens: ApiTokens::new(database.clone()),
            api_limits: ApiLimits::new(database.clone()),
            resumes: Resumes::new(database.clone()),
            site_sessions: SiteSessions::new(database.clone(), auth.clone()),
            auth,
            sites,
            user_cleanups,
            logs: logs.clone(),
            ai,
            memo: Memo::new(
                app_databases.memo.clone(),
                background.clone(),
                drive.clone(),
                Neighbors {
                    blog: blog.clone(),
                    calendar: calendar.clone(),
                    mail: mail.clone(),
                    trender: trender.clone(),
                },
                outbound.clone(),
                logs.clone(),
                Credentials {
                    secret: config.ai_encryption_key.as_deref(),
                    apple: config.apple_key.as_ref(),
                },
            ),
            map_token: MapToken::new(config.apple_maps_token),
            app_builds: AppBuilds::new(app_databases.memo.clone(), storage.clone(), public_url.clone()),
            weather: Weather::new(outbound.clone(), config.apple_key, config.apple_weather_service_id),
            upload_server: Arc::new(UploadServer {
                is_open: config.upload_server_secret.is_some(),
            }),
            spool: Spool::new(config.upload_directory, config.upload_disk_bytes),
            limits: Arc::default(),
            bodies: BodyRoom::default(),
            public_url,
            caldav_url,
            console,
            mail,
            calendar,
            badges: Badges::new(background.clone(), outbound.clone(), config.font_directory),
            blog,
            trender,
            drive,
            storage,
            database,
            app_databases,
            switches,
            jobs,
            apps,
            background,
        })
    }

    /// Brings the keys for AI services that applications have stored themselves to the others. Nothing is left to do the next time.
    ///
    /// # Errors
    ///
    /// When the database cannot be reached. What is left then waits until the next start.
    pub async fn gather_ai_keys(&self) -> Result<(), AppError> {
        self.ai.add_key_hints().await?;
        self.apps.trip.hand_over_ai_keys().await?;
        self.apps.rbms.ai.hand_over_keys(None).await
    }

    /// Looks after the questions about trips that could not be answered at once, until the server ends.
    pub async fn keep_trip_ai_queue(&self) {
        self.apps.trip.keep_ai_queue(&self.switches).await;
    }
}

impl Apps {
    /// Also returns the applications whose settings cannot be read.
    fn new(configs: AppConfigs, databases: &AppDatabases, services: impl Fn(&MySqlPool) -> Services) -> (Self, Vec<Domain>) {
        let mut misconfigured = Vec::new();
        let apps = Self {
            luck: Luck::new(services(&databases.small)),
            lazy: Lazy::new(services(&databases.small), usable(Domain::Lazy, configs.lazy, &mut misconfigured)),
            iidx: Iidx::new(services(&databases.iidx), usable(Domain::Iidx, configs.iidx, &mut misconfigured)),
            trip: Trip::new(
                services(&databases.trip),
                databases.jobs.clone(),
                usable(Domain::Trip, configs.trip, &mut misconfigured),
            ),
            rbms: Rbms::new(services(&databases.rbms), usable(Domain::Rbms, configs.rbms, &mut misconfigured)),
        };
        (apps, misconfigured)
    }
}

/// Takes the settings of an application, or notes that it cannot work with them. The others start without it.
fn usable<T: Default>(app: Domain, config: Result<T, ConfigError>, misconfigured: &mut Vec<Domain>) -> T {
    config.unwrap_or_else(|error| {
        tracing::error!(%error, app = app.name(), "an application is unavailable because of its settings");
        misconfigured.push(app);
        T::default()
    })
}
