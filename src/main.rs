use std::{error::Error, net::Ipv4Addr};

use hub::{AppState, Config};
use tokio::{net::TcpListener, signal};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();

    let config = Config::from_env()?;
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
