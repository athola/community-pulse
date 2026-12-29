//! HTTP API over the `community-pulse` library, fed by Hacker News.

mod api;
mod baseline;
mod hn;
mod service;

pub use api::router;
pub use hn::HackerNews;
pub use service::PulseService;
