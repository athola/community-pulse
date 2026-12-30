//! Detects emerging topics in community posts.
//!
//! [`compute`] takes posts from any source and ranks the topics they mention by
//! a weighted blend of popularity, graph centrality and author diversity. The
//! crate does no I/O, so it runs the same on a server and in the browser.
//!
//! It looks for ten technology topics, such as Rust, databases and security,
//! unless you supply your own [`Topics`]. Posts about anything else count only as authors and are otherwise
//! ignored.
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

mod graph;
mod model;
mod pulse;
mod sense;
mod topics;

pub use model::{
    Baseline, Cluster, Edge, GraphResponse, Post, Pulse, RankChange, RankComparison, SamplePost,
    Topic,
};
pub use pulse::compare_rankings;
pub use topics::Topics;

/// Finds the built-in topics in `posts` and ranks them by pulse score.
///
/// Use [`Topics`] to look for others.
pub fn compute(posts: &[Post], baseline: &Baseline) -> Pulse {
    Topics::default().compute(posts, baseline)
}
