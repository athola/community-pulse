use std::env;
use std::fmt::Display;
use std::path::PathBuf;
use std::str::FromStr;

use community_pulse::Topics;
use community_pulse_server::{
    HackerNews, PulseService, RateLimit, Schedule, Timeouts, read_topics, router, serve,
};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let port: u16 = parse("PORT", &var("PORT", "8000"))?;
    let web_dir = PathBuf::from(var("WEB_DIR", "crates/web/dist"));
    let baseline = PathBuf::from(var("BASELINE_PATH", "data/baseline.json"));

    let topics = match env::var_os("TOPICS_PATH") {
        Some(path) => {
            read_topics(path.as_ref()).map_err(|error| format!("TOPICS_PATH: {error}"))?
        }
        None => Topics::default(),
    };

    let ip_header = env::var("CLIENT_IP_HEADER").ok();
    let limit = RateLimit::new(
        parse("RATE_LIMIT", &var("RATE_LIMIT", "120"))?,
        ip_header
            .map(|name| parse("CLIENT_IP_HEADER", &name))
            .transpose()?,
    );

    let service = PulseService::start(HackerNews::new()?, topics, baseline, Schedule::default());
    let listener = TcpListener::bind(("0.0.0.0", port)).await?;
    tracing::info!("listening on http://{}", listener.local_addr()?);

    let mut terminate = signal(SignalKind::terminate())?;
    let stop = async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    };
    let app = router(service, limit, &web_dir);
    serve(listener, app, Timeouts::default(), stop).await;
    Ok(())
}

fn var(name: &str, default: &str) -> String {
    env::var(name).unwrap_or_else(|_| default.into())
}

/// Names the setting in the error, which would otherwise only say what is wrong.
fn parse<T: FromStr<Err: Display>>(name: &str, value: &str) -> Result<T, String> {
    value
        .parse()
        .map_err(|error| format!("{name}={value}: {error}"))
}
