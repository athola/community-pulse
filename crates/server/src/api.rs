//! Routes and handlers.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use axum::extract::connect_info::IntoMakeServiceWithConnectInfo;
use axum::extract::{FromRequestParts, Query, State};
use axum::http::header::CACHE_CONTROL;
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode};
use axum::middleware::from_fn_with_state;
use axum::routing::get;
use axum::{Json, Router};
use community_pulse::compare_rankings;
use community_pulse_api::{CompareResponse, GraphResponse, PulseResponse};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tower_http::compression::CompressionLayer;
use tower_http::services::ServeDir;
use tower_http::set_header::SetResponseHeader;
use tower_http::trace::{DefaultMakeSpan, TraceLayer};
use tracing::Level;

use crate::hn::Failure;
use crate::limit::{self, RateLimit};
use crate::problem::Problem;
use crate::service::{Latest, PulseService, Unavailable};

const MAX_TOPICS: usize = 100;

/// Builds the app: the API, plus the web demo from `web_dir` at the root.
///
/// `limit` applies to the pulse endpoints only, so health checks always work.
pub fn router(
    service: PulseService,
    limit: RateLimit,
    web_dir: &Path,
) -> IntoMakeServiceWithConnectInfo<Router, SocketAddr> {
    // Browsers must check for a new page, because an old one names files that a
    // new release no longer has.
    let files = SetResponseHeader::overriding(
        ServeDir::new(web_dir).precompressed_gzip(),
        CACHE_CONTROL,
        HeaderValue::from_static("no-cache"),
    );
    Router::new()
        .route("/pulse/current", get(current))
        .route("/pulse/graph", get(graph))
        .route("/pulse/compare", get(compare))
        .route_layer(from_fn_with_state(Arc::new(limit), limit::enforce))
        .route("/health", get(health))
        .with_state(service)
        .fallback_service(files)
        .layer(CompressionLayer::new())
        // The level puts the method and path in the log of a failed request.
        .layer(TraceLayer::new_for_http().make_span_with(DefaultMakeSpan::new().level(Level::INFO)))
        .into_make_service_with_connect_info()
}

/// What went wrong, for visitors.
fn explain(failure: Failure) -> &'static str {
    match failure {
        Failure::Unreachable => "Hacker News could not be reached.",
        Failure::Limited { .. } => "Hacker News is refusing requests because there were too many.",
        Failure::Unexpected => "Hacker News sent an unexpected reply.",
        Failure::Internal => "This server could not analyse the posts.",
    }
}

impl From<Unavailable> for Problem {
    fn from(error: Unavailable) -> Self {
        Self {
            status: match error.failure {
                Failure::Internal => StatusCode::INTERNAL_SERVER_ERROR,
                _ => StatusCode::SERVICE_UNAVAILABLE,
            },
            detail: format!("{} Try again later.", explain(error.failure)),
            retry_after: Some(error.retry_after),
        }
    }
}

fn warning(latest: &Latest) -> Option<String> {
    match latest.failure {
        Some(failure) => Some(format!(
            "{} Showing the last data received.",
            explain(failure)
        )),
        None if !latest.reading.complete => {
            Some("Many Hacker News stories are missing from this result.".into())
        }
        None => None,
    }
}

fn bad_request(detail: String) -> Problem {
    Problem {
        status: StatusCode::BAD_REQUEST,
        detail,
        retry_after: None,
    }
}

/// Query parameters. Unlike with [`Query`], errors are JSON as all others are.
struct Params<T>(T);

impl<S: Sync, T: DeserializeOwned> FromRequestParts<S> for Params<T> {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Problem> {
        Query::try_from_uri(&parts.uri)
            .map(|Query(params)| Self(params))
            .map_err(|error| bad_request(error.body_text()))
    }
}

/// Fails if the data is no longer renewed, so that the host restarts the server.
async fn health(State(service): State<PulseService>) -> Result<Json<Value>, Problem> {
    if service.is_running() {
        Ok(Json(json!({ "status": "healthy" })))
    } else {
        Err(Problem {
            status: StatusCode::SERVICE_UNAVAILABLE,
            detail: "The data is no longer updated. Restart the server.".into(),
            retry_after: None,
        })
    }
}

#[derive(Deserialize)]
#[serde(default)]
struct CurrentParams {
    limit: usize,
    offset: usize,
    min_score: f64,
}

impl Default for CurrentParams {
    fn default() -> Self {
        Self {
            limit: 20,
            offset: 0,
            min_score: 0.0,
        }
    }
}

async fn current(
    State(service): State<PulseService>,
    Params(params): Params<CurrentParams>,
) -> Result<Json<PulseResponse>, Problem> {
    if !(0.0..=1.0).contains(&params.min_score) {
        return Err(bad_request("min_score must be from 0 to 1".into()));
    }
    let latest = service.latest().await?;
    // Topics are sorted by score, so the matches are a prefix.
    let topics = &latest.reading.pulse.topics;
    let total_count = topics.partition_point(|t| t.pulse_score >= params.min_score);
    Ok(Json(PulseResponse {
        topics: topics[..total_count]
            .iter()
            .skip(params.offset)
            .take(params.limit.min(MAX_TOPICS))
            .cloned()
            .collect(),
        total_count,
        captured_at: latest.reading.captured_at,
        trend_since: latest.reading.trend_since,
        warning: warning(&latest),
    }))
}

#[derive(Deserialize)]
#[serde(default)]
struct GraphParams {
    min_edge_weight: u32,
}

impl Default for GraphParams {
    fn default() -> Self {
        Self { min_edge_weight: 2 }
    }
}

async fn graph(
    State(service): State<PulseService>,
    Params(params): Params<GraphParams>,
) -> Result<Json<GraphResponse>, Problem> {
    let latest = service.latest().await?;
    let pulse = &latest.reading.pulse;
    Ok(Json(GraphResponse {
        nodes: pulse.topics.clone(),
        edges: pulse
            .edges
            .iter()
            .filter(|e| e.shared_posts >= params.min_edge_weight)
            .cloned()
            .collect(),
        clusters: pulse.clusters.clone(),
        captured_at: latest.reading.captured_at,
        trend_since: latest.reading.trend_since,
        warning: warning(&latest),
    }))
}

async fn compare(State(service): State<PulseService>) -> Result<Json<CompareResponse>, Problem> {
    let latest = service.latest().await?;
    Ok(Json(CompareResponse {
        comparison: compare_rankings(&latest.reading.pulse.topics),
        captured_at: latest.reading.captured_at,
        warning: warning(&latest),
    }))
}
