//! Detects emerging topics in community posts.
//!
//! [`compute`] takes posts from any source and ranks the topics they mention by
//! a weighted blend of mentions, graph centrality and author diversity. The
//! crate does no I/O, so it runs the same on a server and in the browser.
//!
//! It looks for ten technology topics, such as Rust, databases and security,
//! unless you supply your own [`Topics`]. Posts about anything else add only to the
//! number of authors, which lowers the author share of every topic.
//!
//! ```
//! use community_pulse::{Baseline, Post, compute};
//!
//! let post = |id: &str, title: &str, author: &str| Post {
//!     id: id.into(),
//!     title: title.into(),
//!     author: author.into(),
//!     ..Post::default()
//! };
//! let posts = [
//!     post("1", "Rust bindings for Postgres", "ada"),
//!     post("2", "Learning Rust in a week", "brian"),
//! ];
//!
//! let pulse = compute(&posts, &Baseline::new());
//! assert_eq!(pulse.topics[0].slug, "rust");
//! assert_eq!(pulse.edges[0].shared_posts, 1);
//! ```

use std::sync::LazyLock;

mod graph;
mod model;
mod pulse;
mod sense;
mod topics;

pub use model::{
    Baseline, Cluster, Edge, Post, Pulse, RankChange, RankComparison, Reason, SamplePost, Topic,
};
pub use pulse::compare_rankings;
pub use sense::{Otherwise, Sense};
pub use topics::{InvalidTopic, TopicDef, Topics};

/// Finds the built-in topics in `posts` and ranks them by pulse score.
///
/// Use [`Topics`] to look for others.
pub fn compute(posts: &[Post], baseline: &Baseline) -> Pulse {
    static BUILT_IN: LazyLock<Topics> = LazyLock::new(Topics::default);
    BUILT_IN.compute(posts, baseline)
}

/// Compiles and runs the examples in the README.
#[cfg(doctest)]
#[doc = include_str!("../../../README.md")]
struct Readme;
