use std::env;
use std::net::SocketAddr;
use std::path::PathBuf;

use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

use patrick_saranghaeyo_online::db::{DbLocation, RankingRepository};
use patrick_saranghaeyo_online::http::{AppConfig, AppState, build_router};

#[tokio::main]
async fn main() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let host = env::var("HOST").unwrap_or_else(|_| "0.0.0.0".to_owned());
    let port: u16 = env::var("PORT")
        .ok()
        .and_then(|raw| raw.parse().ok())
        .unwrap_or(3000);
    let db_path = env::var("DB_PATH").unwrap_or_else(|_| "data/rankings.db".to_owned());
    let public_dir = PathBuf::from(env::var("PUBLIC_DIR").unwrap_or_else(|_| "public".to_owned()));
    let cors_origin = env::var("CORS_ORIGIN").ok().filter(|v| !v.is_empty());

    let db_location = if db_path == ":memory:" {
        DbLocation::InMemory
    } else {
        DbLocation::File(PathBuf::from(db_path))
    };

    let repo = match RankingRepository::open(db_location) {
        Ok(repo) => repo,
        Err(err) => {
            tracing::error!(error = %err, "failed to open sqlite ranking database");
            std::process::exit(1);
        }
    };

    let config = AppConfig {
        public_dir,
        cors_origin,
        score_rate_limit: 20,
        event_rate_limit: 40,
    };
    let state = AppState::new(repo.clone(), config.score_rate_limit, config.event_rate_limit);
    let app = build_router(state, &config);

    let bind_addr: SocketAddr = match format!("{host}:{port}").parse() {
        Ok(addr) => addr,
        Err(err) => {
            tracing::error!(host = %host, port, error = %err, "invalid bind address");
            std::process::exit(1);
        }
    };

    let listener = match TcpListener::bind(bind_addr).await {
        Ok(listener) => listener,
        Err(err) => {
            tracing::error!(addr = %bind_addr, error = %err, "failed to bind tcp listener");
            std::process::exit(1);
        }
    };

    tracing::info!(addr = %bind_addr, "patrick-saranghaeyo-online server started");

    let serve_result = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await;

    if let Err(err) = serve_result {
        tracing::error!(error = %err, "http server exited with error");
    }

    if let Err(err) = repo.checkpoint().await {
        tracing::warn!(error = %err, "sqlite wal checkpoint failed during shutdown");
    }
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sigterm) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sigterm.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => tracing::info!("received SIGINT, initiating graceful shutdown"),
        () = terminate => tracing::info!("received SIGTERM, initiating graceful shutdown"),
    }
}
