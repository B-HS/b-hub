use std::{env, error::Error, io, net::Ipv4Addr};

use hub::{AppState, Config};
use sentry::{ClientOptions, integrations::tracing::ErrorLayer};
use sqlx::MySqlPool;
use tokio::{
    net::TcpListener,
    runtime::{self, Runtime},
    signal,
};
use tracing_subscriber::{EnvFilter, Layer, filter::LevelFilter, fmt, layer::SubscriberExt, util::SubscriberInitExt};

/// Parts of an icon can be nested hundreds of times, and the painter visits them by calling itself.
/// An overflow would end the whole server.
const STACK_BYTES: usize = 8 * 1024 * 1024;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<_> = env::args().skip(1).collect();
    match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => start_server(),
        // Shows names that must not reach the logs or Sentry, so neither of them is started.
        ["trender-link"] => Runtime::new()?.block_on(link_previous_users()),
        _ => Err("the only command is trender-link; without one, the server starts".into()),
    }
}

async fn link_previous_users() -> Result<(), Box<dyn Error>> {
    let database = MySqlPool::connect(&Config::from_env()?.database_url).await?;
    hub::link_previous_users(database, io::stdin().lock(), io::stdout().lock()).await
}

/// Sentry has to be ready before the runtime starts its threads, so this function is not asynchronous.
fn start_server() -> Result<(), Box<dyn Error>> {
    let config = Config::from_env()?;
    let mut options = ClientOptions::new().maybe_release(sentry::release_name!());
    options.dsn.clone_from(&config.sentry_dsn);
    let _reporter = sentry::init(options);
    let shown = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::registry()
        .with(fmt::layer().with_filter(shown))
        .with(ErrorLayer::new().with_filter(LevelFilter::ERROR))
        .init();
    let runtime = runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(STACK_BYTES)
        .build()?;
    runtime.block_on(serve(config))
}

async fn serve(config: Config) -> Result<(), Box<dyn Error>> {
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, config.port)).await?;
    tracing::info!(address = %listener.local_addr()?, "listening");

    let state = AppState::new(config).await?;
    // Given the router itself, axum would prepare every route again for each connection.
    let service = hub::router(state.clone()).into_make_service();
    axum::serve(listener, service).with_graceful_shutdown(shutdown_requested()).await?;
    state.background.finish().await;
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
