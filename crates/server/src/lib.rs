//! HTTP API over the `community-pulse` library, fed by Hacker News.

mod api;
mod baseline;
mod hn;
mod limit;
mod service;

pub use api::router;
pub use hn::HackerNews;
pub use limit::RateLimit;
pub use service::{PulseService, Schedule};
