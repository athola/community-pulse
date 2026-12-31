use std::env;
use std::fmt::Display;
use std::io::{self, IsTerminal};
use std::path::PathBuf;
use std::str::FromStr;

use axum::http::HeaderName;
use community_pulse::Topics;
use community_pulse_server::{
    HackerNews, PulseService, RateLimit, Schedule, Timeouts, read_topics, router, serve,
};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let filter = setting("RUST_LOG")?;
    if let Some(filter) = &filter {
        // Not through the log, which a mistyped filter turns off.
        eprintln!("RUST_LOG={filter}");
    }
    let filter = filter.unwrap_or_else(|| "info".into());
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_new(&filter).map_err(|error| format!("RUST_LOG={filter}: {error}"))?,
        )
        .with_ansi(io::stdout().is_terminal())
        // It panics if neither stdout nor stderr can be written to.
        .log_internal_errors(false)
        .init();

    let port: u16 = parse("PORT")?.unwrap_or(8000);
    let web_dir = PathBuf::from(setting("WEB_DIR")?.unwrap_or("crates/web/dist".into()));
    let baseline = PathBuf::from(setting("BASELINE_PATH")?.unwrap_or("data/baseline.json".into()));
    let topics = match setting("TOPICS_PATH")? {
        Some(path) => {
            read_topics(path.as_ref()).map_err(|error| format!("TOPICS_PATH: {error}"))?
        }
        None => Topics::default(),
    };
    let per_minute =
        parse("RATE_LIMIT")?.unwrap_or(const { std::num::NonZeroU32::new(120).unwrap() });
    let ip_header: Option<HeaderName> = parse("CLIENT_IP_HEADER")?;

    let listener = TcpListener::bind(("0.0.0.0", port))
        .await
        .map_err(|error| format!("PORT={port}: {error}"))?;
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    tracing::info!(
        ?web_dir,
        ?baseline,
        topics = topics.slugs().count(),
        rate_limit = per_minute,
        client_ip_header = ip_header.as_ref().map(HeaderName::as_str),
        "settings"
    );
    if !web_dir.join("index.html").is_file() {
        tracing::warn!(
            ?web_dir,
            "no index.html in WEB_DIR, so there is no web page"
        );
    }

    let service = PulseService::start(HackerNews::new()?, topics, baseline, Schedule::default());
    tracing::info!("listening on http://{}", listener.local_addr()?);
    let stop = async move {
        let name = tokio::select! {
            _ = terminate.recv() => "SIGTERM",
            _ = interrupt.recv() => "SIGINT",
        };
        tracing::info!("received {name}, stopping");
    };
    let app = router(service, RateLimit::new(per_minute, ip_header), &web_dir);
    serve(listener, app, Timeouts::default(), stop).await;
    Ok(())
}

/// Reads a setting. A blank one is unset, as Docker Compose passes a blank value
/// for a variable that has none.
fn setting(name: &str) -> Result<Option<String>, String> {
    match env::var(name) {
        Ok(value) if value.trim().is_empty() => Ok(None),
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(error) => Err(format!("{name}: {error}")),
    }
}

/// Names the setting in the error, which would otherwise only say what is wrong.
fn parse<T: FromStr<Err: Display>>(name: &str) -> Result<Option<T>, String> {
    let parse = |value: String| {
        value
            .trim()
            .parse()
            .map_err(|error| format!("{name}={value}: {error}"))
    };
    setting(name)?.map(parse).transpose()
}
