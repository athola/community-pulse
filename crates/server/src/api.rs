//! Routes and handlers.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use axum::extract::connect_info::IntoMakeServiceWithConnectInfo;
use axum::extract::{Query, State};
use axum::http::header::CACHE_CONTROL;
use axum::http::{HeaderValue, StatusCode};
use axum::middleware::from_fn_with_state;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use community_pulse::{GraphResponse, RankComparison, Topic, compare_rankings};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tower_http::compression::CompressionLayer;
use tower_http::services::ServeDir;
use tower_http::set_header::SetResponseHeader;
use tower_http::trace::TraceLayer;

use crate::limit::{self, RateLimit};
use crate::service::{Latest, PulseService, Unavailable};

const MAX_TOPICS: usize = 100;
const STALE_WARNING: &str = "Hacker News could not be reached. Showing the last data received.";

/// Body of `GET /pulse/current`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PulseResponse {
    pub topics: Vec<Topic>,
    /// Topics matching the filter, before pagination.
    pub total_count: usize,
    pub captured_at: DateTime<Utc>,
    /// Set when the data is older than it should be.
    pub warning: Option<String>,
}

/// Body of `GET /pulse/compare`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CompareResponse {
    #[serde(flatten)]
    pub comparison: RankComparison,
    pub captured_at: DateTime<Utc>,
    /// Set when the data is older than it should be.
    pub warning: Option<String>,
}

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
        .layer(TraceLayer::new_for_http())
        .into_make_service_with_connect_info()
}

impl IntoResponse for Unavailable {
    fn into_response(self) -> Response {
        let body = json!({ "detail": "Hacker News is unavailable. Try again shortly." });
        (StatusCode::SERVICE_UNAVAILABLE, Json(body)).into_response()
    }
}

fn warning(latest: &Latest) -> Option<String> {
    latest.stale.then(|| STALE_WARNING.into())
}

async fn health() -> Json<Value> {
    Json(json!({ "status": "healthy" }))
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
    Query(params): Query<CurrentParams>,
) -> Result<Json<PulseResponse>, Unavailable> {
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
    Query(params): Query<GraphParams>,
) -> Result<Json<GraphResponse>, Unavailable> {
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
        warning: warning(&latest),
    }))
}

async fn compare(
    State(service): State<PulseService>,
) -> Result<Json<CompareResponse>, Unavailable> {
    let latest = service.latest().await?;
    Ok(Json(CompareResponse {
        comparison: compare_rankings(&latest.reading.pulse.topics),
        captured_at: latest.reading.captured_at,
        warning: warning(&latest),
    }))
}
