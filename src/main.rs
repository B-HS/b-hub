use std::{env, error::Error, io, time::Duration};

use hub::{AppState, Config, MigrationCommand, Telemetry};
use sentry::{ClientOptions, integrations::tracing::ErrorLayer};
use sqlx::MySqlPool;
use tokio::{
    runtime::{self, Runtime},
    signal,
    sync::SetOnce,
    time::{Instant, sleep},
};
use tracing_subscriber::{EnvFilter, Layer, filter::LevelFilter, fmt, layer::SubscriberExt, util::SubscriberInitExt};

/// Parts of an icon can be nested hundreds of times, and the painter visits them by calling itself.
/// An overflow would end the whole server.
const STACK_BYTES: usize = 8 * 1024 * 1024;
/// How long requests may take to end once the server was asked to stop. Some answers, such as those of an AI, go on for minutes.
const REQUEST_GRACE: Duration = Duration::from_secs(30);
/// How long everything together may take. The container is stopped by force after `stop_grace_period` in `deploy/compose.yml`.
const GRACE: Duration = Duration::from_secs(45);
/// How long work on the threads for heavy work may take after that.
const LAST_GRACE: Duration = Duration::from_secs(5);

static ASKED_TO_STOP_AT: SetOnce<Instant> = SetOnce::const_new();

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = env::args().skip(1).collect();
    match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => start_server(),
        // These show names that must not reach the logs or Sentry, so none of them is started.
        ["trender-link"] => Runtime::new()?.block_on(link_previous_users()),
        ["trender-refill", provider_id] => Runtime::new()?.block_on(refill_articles(provider_id, false)),
        ["trender-refill", provider_id, "--check"] => Runtime::new()?.block_on(refill_articles(provider_id, true)),
        ["rbms-account", change, login_id, user_id] => Runtime::new()?.block_on(change_account_link(change, login_id, user_id)),
        ["iidx-account", ref arguments @ ..] => Runtime::new()?.block_on(manage_iidx_accounts(arguments)),
        ["migrate"] => migrate(MigrationCommand::Apply),
        ["migrate", "--check"] => migrate(MigrationCommand::Check),
        ["revoke-access", user_id] => revoke_access(user_id),
        ["domain"] => switch(None),
        ["domain", app, mode] => switch(Some((app, mode))),
        ["rbms-courses"] => store_courses(false),
        ["rbms-courses", "--check"] => store_courses(true),
        ["rbms-dans"] => award_dans(false),
        ["rbms-dans", "--check"] => award_dans(true),
        ["rbms-tables", "--check"] => copy_tables(true),
        ["rbms-tables", "--accept-large-changes"] => copy_tables(false),
        ["luck-copy"] => copy_luck_results(false),
        ["luck-copy", "--check"] => copy_luck_results(true),
        ["migrate", "--baseline", version] => migrate(MigrationCommand::Baseline(version.parse()?)),
        _ => Err(
            "the commands are migrate [--check | --baseline <version>], domain [<app> on|read_only|off], revoke-access <user id>, \
                   rbms-account link|move <game id> <hub id>, \
                   iidx-account audit|delete|sign-out <handle or address>, iidx-account link|move <handle or address> <hub id>, rbms-courses [--check], rbms-dans [--check], rbms-tables --check|--accept-large-changes, luck-copy [--check], trender-refill <source> [--check] and trender-link; without one, the server starts"
                .into(),
        ),
    }
}

fn migrate(command: MigrationCommand) -> Result<(), Box<dyn Error>> {
    let database_url = hub::database_url()?;
    let migration = hub::migrate(&database_url, command, io::stdout().lock());
    // As it is, the error would be shown the way it is written in the code.
    Runtime::new()?.block_on(migration).map_err(|error| error.to_string().into())
}

fn switch(change: Option<(&str, &str)>) -> Result<(), Box<dyn Error>> {
    let database_url = hub::database_url()?;
    Runtime::new()?.block_on(hub::switch_app(&database_url, change, io::stdout().lock()))
}

fn revoke_access(user_id: &str) -> Result<(), Box<dyn Error>> {
    let database_url = hub::database_url()?;
    Runtime::new()?.block_on(hub::revoke_access(&database_url, user_id, io::stdout().lock()))
}

fn copy_luck_results(is_check: bool) -> Result<(), Box<dyn Error>> {
    let (source, database_url) = (hub::ResultSource::from_env()?, hub::database_url()?);
    let copying = hub::copy_results(&source, &database_url, is_check, io::stdout().lock());
    // As it is, the error would be shown the way it is written in the code.
    Runtime::new()?.block_on(copying).map_err(|error| error.to_string().into())
}

fn store_courses(is_check: bool) -> Result<(), Box<dyn Error>> {
    let database_url = hub::database_url()?;
    Runtime::new()?.block_on(hub::store_bundled_courses(&database_url, is_check, io::stdout().lock()))
}

fn award_dans(is_check: bool) -> Result<(), Box<dyn Error>> {
    let database_url = hub::database_url()?;
    Runtime::new()?.block_on(hub::award_dans_again(&database_url, is_check, io::stdout().lock()))
}

fn copy_tables(is_check: bool) -> Result<(), Box<dyn Error>> {
    // Tells why a table could not be copied.
    fmt().with_writer(io::stderr).with_max_level(LevelFilter::ERROR).init();
    let database_url = hub::database_url()?;
    Runtime::new()?.block_on(hub::copy_large_changes(&database_url, is_check, io::stdout().lock()))
}

async fn link_previous_users() -> Result<(), Box<dyn Error>> {
    let database = MySqlPool::connect(&Config::from_env()?.database_url).await?;
    hub::link_previous_users(database, io::stdin().lock(), io::stdout().lock()).await
}

async fn refill_articles(provider_id: &str, is_check: bool) -> Result<(), Box<dyn Error>> {
    let database = MySqlPool::connect(&hub::database_url()?).await?;
    hub::refill_articles(database, provider_id, is_check, io::stdout().lock()).await
}

async fn change_account_link(change: &str, login_id: &str, user_id: &str) -> Result<(), Box<dyn Error>> {
    let database = MySqlPool::connect(&hub::database_url()?).await?;
    hub::change_account_link(database, change, login_id, user_id, io::stdin().lock(), io::stdout().lock()).await
}

async fn manage_iidx_accounts(arguments: &[&str]) -> Result<(), Box<dyn Error>> {
    let database = MySqlPool::connect(&hub::database_url()?).await?;
    hub::manage_iidx_accounts(database, arguments, io::stdin().lock(), io::stdout().lock()).await
}

/// Sentry and the telemetry have to be ready before the runtime starts its threads, so this function is not asynchronous.
fn start_server() -> Result<(), Box<dyn Error>> {
    let config = Config::from_env()?;
    let mut options = ClientOptions::new().maybe_release(sentry::release_name!());
    options.dsn.clone_from(&config.sentry_dsn);
    let _reporter = sentry::init(options);
    let telemetry = Telemetry::from_env()?;
    let shown = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::registry()
        .with(fmt::layer().with_filter(shown))
        .with(ErrorLayer::new().with_filter(LevelFilter::ERROR))
        .with(telemetry.as_ref().map(Telemetry::span_layer))
        .with(telemetry.as_ref().map(Telemetry::log_layer))
        .init();
    let runtime = runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(STACK_BYTES)
        .build()?;
    let result = runtime.block_on(serve(config));
    runtime.shutdown_timeout(LAST_GRACE);
    if let Some(telemetry) = telemetry {
        telemetry.finish();
    }
    result
}

async fn serve(config: Config) -> Result<(), Box<dyn Error>> {
    let listener = hub::listen(config.port)?;
    tracing::info!(address = %listener.local_addr()?, "listening");

    let state = AppState::new(config)?;
    match hub::unapplied_migrations(&state.database).await {
        Ok(missing) if missing.is_empty() => {}
        Ok(missing) => return Err(format!("/hub migrate has to run first, the database lacks {}", missing.join(", ")).into()),
        // The database may start later than this server, which has always been able to wait for it.
        Err(error) => tracing::warn!(%error, "the structure of the database is unknown"),
    }
    let apps = state.clone();
    state.background.spawn("ai-keys", async move {
        if let Err(error) = apps.gather_ai_keys().await {
            tracing::error!(%error, "keys for AI services that applications have stored themselves wait until the next start");
        }
    });
    let memo = state.memo.clone();
    state.background.spawn("memo-resume", async move {
        if let Err(error) = memo.resume().await {
            tracing::warn!(%error, "what the last server has left behind waits until somebody opens it");
        }
    });
    let memo = state.memo.clone();
    state.background.spawn("memo-clock", async move { memo.keep_time().await });
    let apps = state.clone();
    state
        .background
        .spawn("trip-ai-clock", async move { apps.keep_trip_ai_queue().await });
    // Given the router itself, axum would prepare every route again for each connection.
    let service = hub::router(state.clone()).into_make_service();
    let background = state.background.clone();
    let server = axum::serve(listener, service).with_graceful_shutdown(async move {
        shutdown_requested().await;
        background.close();
        ASKED_TO_STOP_AT.set(Instant::now()).expect("this happens once");
    });
    let requests_are_late = async {
        ASKED_TO_STOP_AT.wait().await;
        sleep(REQUEST_GRACE).await;
    };
    tokio::select! {
        result = server.into_future() => result?,
        () = requests_are_late => tracing::warn!("some requests were cut off"),
    }
    let passed = ASKED_TO_STOP_AT.get().map_or(Duration::ZERO, Instant::elapsed);
    state.background.finish(GRACE.saturating_sub(passed)).await;
    Ok(())
}

async fn shutdown_requested() {
    let interrupt = async { signal::ctrl_c().await.expect("the interrupt handler can be installed") };
    let terminate = async {
        signal::unix::signal(signal::unix::SignalKind::terminate())
            .expect("the terminate handler can be installed")
            .recv()
            .await;
    };
    tokio::select! {
        () = interrupt => {}
        () = terminate => {}
    }
}
