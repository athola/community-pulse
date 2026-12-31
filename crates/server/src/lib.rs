//! HTTP API over the `community-pulse` library, fed by Hacker News.

mod api;
mod baseline;
mod hn;
mod limit;
mod problem;
mod serve;
mod service;
mod topics;

pub use api::router;
pub use hn::{Failure, FetchError, FrontPage, HackerNews};
pub use limit::RateLimit;
pub use serve::{Timeouts, serve};
pub use service::{PulseService, Schedule};
pub use topics::read_topics;
