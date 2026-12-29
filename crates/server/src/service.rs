//! Computes the pulse at most once per refresh interval, for all callers.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use community_pulse::{Pulse, compute};
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::baseline::BaselineStore;
use crate::hn::HackerNews;

const STORIES: usize = 100;
const REFRESH_AFTER: Duration = Duration::from_secs(120);
const RETRY_AFTER: Duration = Duration::from_secs(15);

/// A computed pulse and when its posts were fetched.
#[derive(Debug)]
pub struct Reading {
    pub pulse: Pulse,
    pub captured_at: DateTime<Utc>,
}

/// The latest reading, and whether the last attempt to renew it failed.
#[derive(Clone, Debug)]
pub struct Latest {
    pub reading: Arc<Reading>,
    pub stale: bool,
}

/// No reading has ever succeeded and the source is failing.
#[derive(Debug)]
pub struct Unavailable;

struct State {
    latest: Option<Latest>,
    next_refresh: Instant,
    baseline: BaselineStore,
}

pub struct PulseService {
    source: HackerNews,
    state: Mutex<State>,
}

impl PulseService {
    pub fn new(source: HackerNews, baseline_path: PathBuf) -> Self {
        Self {
            source,
            state: Mutex::new(State {
                latest: None,
                next_refresh: Instant::now(),
                baseline: BaselineStore::open(baseline_path),
            }),
        }
    }

    /// Returns the current reading, refreshing it first if it is due.
    ///
    /// If the source fails, the previous reading is served as stale. The work
    /// runs in its own task: a client that disconnects must not cancel a
    /// refresh, or aborted requests could bypass the refresh interval.
    pub async fn latest(self: &Arc<Self>) -> Result<Latest, Unavailable> {
        let service = Arc::clone(self);
        tokio::spawn(async move { service.refresh_if_due().await })
            .await
            .unwrap_or(Err(Unavailable))
    }

    /// Holds the lock while refreshing, so simultaneous requests share a fetch.
    async fn refresh_if_due(&self) -> Result<Latest, Unavailable> {
        let mut state = self.state.lock().await;
        if Instant::now() >= state.next_refresh {
            match self.source.top_stories(STORIES).await {
                Ok(posts) => {
                    let captured_at = Utc::now();
                    let pulse = compute(&posts, &state.baseline.mentions());
                    state.baseline.update(&pulse.topics, captured_at);
                    tracing::info!(
                        posts = posts.len(),
                        topics = pulse.topics.len(),
                        "refreshed"
                    );
                    state.latest = Some(Latest {
                        reading: Arc::new(Reading { pulse, captured_at }),
                        stale: false,
                    });
                    state.next_refresh = Instant::now() + REFRESH_AFTER;
                }
                Err(error) => {
                    tracing::error!(%error, "could not fetch stories");
                    if let Some(latest) = &mut state.latest {
                        latest.stale = true;
                    }
                    state.next_refresh = Instant::now() + RETRY_AFTER;
                }
            }
        }
        state.latest.clone().ok_or(Unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn serves_the_last_reading_as_stale_when_a_refresh_fails() {
        let dir = tempfile::tempdir().unwrap();
        // An invalid URL fails every request without using the network.
        let source = HackerNews::with_base_url("invalid").unwrap();
        let service = Arc::new(PulseService::new(source, dir.path().join("baseline.json")));
        let captured_at = Utc::now();
        service.state.lock().await.latest = Some(Latest {
            reading: Arc::new(Reading {
                pulse: Pulse::default(),
                captured_at,
            }),
            stale: false,
        });

        let latest = service.latest().await.unwrap();
        assert!(latest.stale);
        assert_eq!(latest.reading.captured_at, captured_at);
    }
}
