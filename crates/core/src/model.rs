//! Types shared by the library, the HTTP API and the web demo.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Earlier mention counts by topic slug, used for temporal velocity.
pub type Baseline = HashMap<String, u32>;

/// A post from any community, reduced to what the analysis needs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Post {
    pub id: String,
    pub title: String,
    pub content: String,
    pub author: String,
    /// Link to the discussion, not to the article it is about.
    pub url: String,
    pub score: i64,
    pub comment_count: u32,
}

/// A post shown as an example of a topic.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct SamplePost {
    pub id: String,
    pub title: String,
    pub url: String,
    pub score: i64,
    pub comment_count: u32,
}

impl From<&Post> for SamplePost {
    fn from(post: &Post) -> Self {
        Self {
            id: post.id.clone(),
            title: post.title.clone(),
            url: post.url.clone(),
            score: post.score,
            comment_count: post.comment_count,
        }
    }
}

/// A topic and its computed metrics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Topic {
    pub slug: String,
    pub label: String,
    /// Combined score from 0 to 1.
    pub pulse_score: f64,
    /// Mentions relative to the average topic: above 1 is more popular.
    pub velocity: f64,
    /// Mentions relative to this topic's own baseline, if there is one.
    pub temporal_velocity: Option<f64>,
    /// Eigenvector centrality in the co-occurrence graph.
    pub centrality: f64,
    pub mention_count: u32,
    pub unique_authors: u32,
    /// Position by pulse score, starting at 1.
    pub pulse_rank: u32,
    /// Position by mention count, starting at 1.
    pub mention_rank: u32,
    pub sample_posts: Vec<SamplePost>,
}

/// Two topics that appear in the same posts, identified by slug.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Edge {
    pub source: String,
    pub target: String,
    pub shared_posts: u32,
}

/// A connected group of topics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Cluster {
    pub topics: Vec<String>,
    /// Mean velocity of the member topics.
    pub velocity: f64,
}

/// The result of analysing one batch of posts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Pulse {
    /// Topics in descending pulse score order.
    pub topics: Vec<Topic>,
    /// Edges in descending order of shared posts.
    pub edges: Vec<Edge>,
    pub clusters: Vec<Cluster>,
}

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

/// Body of `GET /pulse/graph`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GraphResponse {
    pub nodes: Vec<Topic>,
    /// Edges with at least the requested number of shared posts.
    pub edges: Vec<Edge>,
    /// Groups formed by all edges, including any left out of `edges`.
    pub clusters: Vec<Cluster>,
    pub captured_at: DateTime<Utc>,
    /// Set when the data is older than it should be.
    pub warning: Option<String>,
}

/// A topic that pulse ranks very differently from raw mention count.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RankChange {
    pub topic: String,
    pub pulse_rank: u32,
    pub mention_rank: u32,
    /// Places gained by using pulse; negative when places are lost.
    pub change: i64,
    pub reasons: Vec<String>,
}

/// Pulse ranking beside a plain mention-count ranking.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RankComparison {
    pub pulse_ranking: Vec<String>,
    pub mention_ranking: Vec<String>,
    pub differences: Vec<RankChange>,
    /// Whether the two rankings differ at all.
    pub hypothesis_supported: bool,
}
