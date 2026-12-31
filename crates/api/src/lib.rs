//! Replies of the HTTP API, shared by the server and the web demo.

use community_pulse::{Cluster, Edge, RankComparison, Topic};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Body of `GET /pulse/current`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PulseResponse {
    pub topics: Vec<Topic>,
    /// Topics matching the filter, before pagination.
    pub total_count: usize,
    pub captured_at: Timestamp,
    /// Time of the earlier counts behind `trend`, if there are any.
    pub trend_since: Option<Timestamp>,
    /// Set if the last fetch failed or missed many stories.
    pub warning: Option<String>,
}

/// Body of `GET /pulse/graph`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GraphResponse {
    pub nodes: Vec<Topic>,
    /// Edges with at least the requested number of shared posts.
    pub edges: Vec<Edge>,
    /// Groups formed by all edges, including any left out of `edges`.
    pub clusters: Vec<Cluster>,
    pub captured_at: Timestamp,
    /// Time of the earlier counts behind `trend`, if there are any.
    pub trend_since: Option<Timestamp>,
    /// Set if the last fetch failed or missed many stories.
    pub warning: Option<String>,
}

/// Body of `GET /pulse/compare`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CompareResponse {
    #[serde(flatten)]
    pub comparison: RankComparison,
    pub captured_at: Timestamp,
    /// Set if the last fetch failed or missed many stories.
    pub warning: Option<String>,
}

/// Body of every reply that reports an error.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ErrorResponse {
    /// The reason, in words for people.
    pub detail: String,
}
