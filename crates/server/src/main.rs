use std::env;
use std::path::PathBuf;

use community_pulse_server::{HackerNews, PulseService, RateLimit, Schedule, router};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let port: u16 = var("PORT", "8000").parse()?;
    let web_dir = PathBuf::from(var("WEB_DIR", "crates/web/dist"));
    let baseline = PathBuf::from(var("BASELINE_PATH", "data/baseline.json"));

    let ip_header = env::var("CLIENT_IP_HEADER").ok();
    let limit = RateLimit::new(
        var("RATE_LIMIT", "120").parse()?,
        ip_header.map(|name| name.parse()).transpose()?,
    );

    let service = PulseService::start(HackerNews::new()?, baseline, Schedule::default());
    let listener = TcpListener::bind(("0.0.0.0", port)).await?;
    tracing::info!("listening on http://{}", listener.local_addr()?);

    let mut terminate = signal(SignalKind::terminate())?;
    axum::serve(listener, router(service, limit, &web_dir))
        .with_graceful_shutdown(async move {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
        })
        .await?;
    Ok(())
}

fn var(name: &str, default: &str) -> String {
    env::var(name).unwrap_or_else(|_| default.into())
}
