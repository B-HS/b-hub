use std::{error::Error, net::Ipv4Addr};

use hub::{AppState, Config};
use sentry::{ClientOptions, integrations::tracing::ErrorLayer};
use tokio::{net::TcpListener, runtime::Runtime, signal};
use tracing_subscriber::{EnvFilter, Layer, filter::LevelFilter, fmt, layer::SubscriberExt, util::SubscriberInitExt};

/// Sentry has to be ready before the runtime starts its threads, so this function is not asynchronous.
fn main() -> Result<(), Box<dyn Error>> {
    let config = Config::from_env()?;
    let mut options = ClientOptions::new().maybe_release(sentry::release_name!());
    options.dsn.clone_from(&config.sentry_dsn);
    let _reporter = sentry::init(options);
    let shown = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::registry()
        .with(fmt::layer().with_filter(shown))
        .with(ErrorLayer::new().with_filter(LevelFilter::ERROR))
        .init();
    Runtime::new()?.block_on(serve(config))
}

async fn serve(config: Config) -> Result<(), Box<dyn Error>> {
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, config.port)).await?;
    tracing::info!(address = %listener.local_addr()?, "listening");

    let state = AppState::new(config).await?;
    axum::serve(listener, hub::router(state.clone()))
        .with_graceful_shutdown(shutdown_requested())
        .await?;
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
