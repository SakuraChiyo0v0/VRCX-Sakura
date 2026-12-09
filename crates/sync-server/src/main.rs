use std::{env, process::ExitCode};

use vrcx_0_sync_server::config::Config;
use vrcx_0_sync_server::{router, Store};

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    let rotate = match env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => false,
        [option] if option == "--rotate-epoch" => true,
        _ => {
            eprintln!("Usage: vrcx-0-sync-server [--rotate-epoch]");
            return ExitCode::FAILURE;
        }
    };
    match run(rotate).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            tracing::error!("{message}");
            ExitCode::FAILURE
        }
    }
}

async fn run(rotate: bool) -> Result<(), &'static str> {
    let config = Config::from_env()?;
    let pool = config.connect().await?;
    let store = Store::new(pool)
        .await
        .map_err(|error| error.public_message("Unable to initialize PostgreSQL sync schema"))?;

    if rotate {
        store
            .rotate_epoch()
            .await
            .map_err(|error| error.public_message("Unable to rotate remote sync epoch"))?;
        tracing::info!("Rotated remote sync epoch");
        return Ok(());
    }

    let listener = tokio::net::TcpListener::bind(config.bind_address())
        .await
        .map_err(|_| "Unable to bind the sync service address")?;
    tracing::info!(address = %config.bind_address(), "Started PostgreSQL sync service");
    axum::serve(listener, router(store, config.tokens()))
        .with_graceful_shutdown(shutdown())
        .await
        .map_err(|_| "PostgreSQL sync service stopped unexpectedly")
}

async fn shutdown() {
    if tokio::signal::ctrl_c().await.is_err() {
        tracing::warn!("Could not register the sync service shutdown handler");
        std::future::pending::<()>().await;
    }
}
