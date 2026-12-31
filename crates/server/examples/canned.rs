//! Runs the server on made-up stories, so that the web demo can be checked in a
//! browser without Hacker News. Takes the port and the folder of the built demo.
//!
//! `make browser-check` uses it.

use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use axum::routing::get;
use axum::{Json, Router};
use community_pulse::Topics;
use community_pulse_server::{HackerNews, PulseService, RateLimit, Schedule, Timeouts, serve};
use serde_json::json;
use tokio::net::TcpListener;

/// Mention all built-in topics. Some of them share posts.
const TITLES: [&str; 13] = [
    "Rust and Python for machine learning",
    "Calling Rust from Python",
    "Python on Kubernetes",
    "Postgres extensions in Rust",
    "A title that is much too long for one line, because it goes on and on about TypeScript and does not stop",
    "SQLite in the browser with WebAssembly and JavaScript",
    "An LLM that writes Python",
    "GPT and Claude compared",
    "Written in Go, runs on AWS",
    "A security flaw in OpenSSL",
    "Security of open source packages on GitHub",
    "How our startup moved from AWS to one server",
    "Open source LLM tools",
];

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    let mut args = std::env::args().skip(1);
    let (Some(port), Some(web_dir)) = (args.next(), args.next()) else {
        return Err("usage: canned <port> <web folder>".into());
    };

    let ids: Vec<usize> = (0..100).collect();
    let stories: Vec<_> = ids
        .iter()
        .map(|&id| {
            json!({
                "objectID": id.to_string(),
                "title": TITLES.get(id).unwrap_or(&"Gardening notes"),
                "author": format!("author{id}"),
                "points": 100 - id,
                "num_comments": id,
            })
        })
        .collect();
    let found = json!({ "hits": stories });
    let hacker_news = Router::new()
        .route("/topstories.json", get(async move || Json(ids.clone())))
        .route("/search", get(async move || Json(found.clone())));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    tokio::spawn(async { axum::serve(listener, hacker_news).await });

    let source = HackerNews::with_base_urls(url.clone(), url, Duration::from_secs(10))?;
    let folder = tempfile::tempdir()?;
    let baseline = folder.path().join("baseline.json");
    let service = PulseService::start(source, Topics::default(), baseline, Schedule::default());
    let limit = RateLimit::new(1_000_000.try_into()?, None);
    let app = community_pulse_server::router(service, limit, &PathBuf::from(web_dir));
    let listener = TcpListener::bind(("127.0.0.1", port.parse()?)).await?;
    serve(listener, app, Timeouts::default(), std::future::pending()).await;
    Ok(())
}
