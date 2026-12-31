//! Input and output types.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Mention counts of an earlier batch by topic slug, as in [`Pulse::baseline`].
///
/// A count of 0 means that nobody mentioned the topic. A topic without an entry
/// was not looked for, so it has no trend.
pub type Baseline = HashMap<String, u32>;

/// A post from any community, reduced to what the analysis needs.
///
/// Every post counts, so leave out repeated ones: `id` is not compared.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Post {
    pub id: String,
    /// Only the first 1,000 characters are searched for topics.
    pub title: String,
    /// Plain text. Only the first 100,000 characters are searched for topics.
    #[serde(default)]
    pub content: String,
    pub author: String,
    /// Link to the discussion, not to the article it is about.
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub score: i64,
    #[serde(default)]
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

/// A topic and its computed metrics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Topic {
    pub slug: String,
    pub label: String,
    /// Combined score from 0 to 1.
    pub pulse_score: f64,
    /// Mentions relative to the average topic of the batch, which has 1.
    pub mention_ratio: f64,
    /// `mention_count` divided by `earlier_mentions`, or 2 if that is 0.
    pub trend: Option<f64>,
    /// The topic's count in the baseline, if it has one.
    pub earlier_mentions: Option<u32>,
    /// Eigenvector centrality in the co-occurrence graph.
    pub centrality: f64,
    pub mention_count: u32,
    pub unique_authors: u32,
    /// Position by pulse score, starting at 1.
    pub pulse_rank: u32,
    /// Position by mention count, starting at 1. Topics with equal counts are in
    /// the order of `pulse_rank`.
    pub mention_rank: u32,
    /// Up to three posts about the topic, those with the highest scores first.
    pub sample_posts: Vec<SamplePost>,
}

/// Two topics that appear in the same posts, identified by slug.
///
/// It has no direction: `source` is the slug that comes first in the alphabet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Edge {
    pub source: String,
    pub target: String,
    pub shared_posts: u32,
}

/// A connected group of at least three topics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Cluster {
    /// Slugs of the members.
    pub topics: Vec<String>,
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
    /// Mentions of every topic looked for, including those with none. Save it to
    /// pass to a later call.
    pub baseline: Baseline,
}

/// A topic that is at least two places higher or lower by pulse than by mentions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RankChange {
    /// Slug of the topic.
    pub topic: String,
    pub pulse_rank: u32,
    pub mention_rank: u32,
    /// Places gained by using pulse; negative when places are lost.
    pub change: i64,
    /// Never empty.
    pub reasons: Vec<Reason>,
}

/// Why pulse ranks a topic differently from its mentions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Reason {
    /// It gained places and has over 1.5 times the mentions of the average topic.
    HighMentionRatio,
    /// It gained places and its centrality is over 0.3.
    HighCentrality,
    /// It gained places and over 5 people posted about it.
    ManyAuthors,
    /// No single signal explains it.
    CombinedSignals,
}

/// Pulse ranking beside a plain mention-count ranking.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct RankComparison {
    /// Slugs, best first.
    pub pulse_ranking: Vec<String>,
    /// Slugs, most mentioned first.
    pub mention_ranking: Vec<String>,
    /// Topics that differ by at least two places.
    pub differences: Vec<RankChange>,
    /// Whether the two rankings differ at all, even by one place.
    pub rankings_differ: bool,
}
