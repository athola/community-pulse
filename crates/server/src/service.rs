//! Keeps a current pulse in memory, renewed in the background.

use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use community_pulse::{Pulse, compute};
use futures_util::FutureExt;
use tokio::sync::watch;

use crate::baseline::BaselineStore;
use crate::hn::HackerNews;

const STORIES: usize = 100;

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
#[derive(Clone, Debug)]
pub struct Unavailable;

/// How long to wait before fetching again.
#[derive(Clone, Copy, Debug)]
pub struct Schedule {
    pub after_success: Duration,
    pub after_failure: Duration,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            after_success: Duration::from_secs(120),
            after_failure: Duration::from_secs(15),
        }
    }
}

/// `None` until the first fetch has finished.
type Status = Option<Result<Latest, Unavailable>>;

/// A handle to the latest reading. Refreshing stops when all clones are dropped.
#[derive(Clone)]
pub struct PulseService {
    status: watch::Receiver<Status>,
}

impl PulseService {
    /// Starts fetching at once. Must be called within a Tokio runtime.
    pub fn start(source: HackerNews, baseline_path: PathBuf, schedule: Schedule) -> Self {
        let (sender, status) = watch::channel(None);
        let baseline = BaselineStore::open(baseline_path);
        tokio::spawn(keep_fresh(source, baseline, schedule, sender));
        Self { status }
    }

    /// Returns the latest reading. Waits only if the first fetch is unfinished.
    pub async fn latest(&self) -> Result<Latest, Unavailable> {
        let mut status = self.status.clone();
        status
            .wait_for(Option::is_some)
            .await
            .ok()
            .and_then(|status| status.clone())
            .unwrap_or(Err(Unavailable))
    }
}

async fn keep_fresh(
    source: HackerNews,
    mut baseline: BaselineStore,
    schedule: Schedule,
    status: watch::Sender<Status>,
) {
    loop {
        // A panic counts as a failed refresh. It must not end the loop, or the
        // last reading would be served as current forever.
        let refreshed = AssertUnwindSafe(refresh(&source, &mut baseline))
            .catch_unwind()
            .await
            .unwrap_or(None);
        let wait = if let Some(reading) = refreshed {
            status.send_replace(Some(Ok(Latest {
                reading: Arc::new(reading),
                stale: false,
            })));
            schedule.after_success
        } else {
            status.send_modify(|status| match status {
                Some(Ok(latest)) => latest.stale = true,
                _ => *status = Some(Err(Unavailable)),
            });
            schedule.after_failure
        };
        tokio::select! {
            () = status.closed() => return,
            () = tokio::time::sleep(wait) => {}
        }
    }
}

async fn refresh(source: &HackerNews, baseline: &mut BaselineStore) -> Option<Reading> {
    let posts = source
        .top_stories(STORIES)
        .await
        .inspect_err(|error| tracing::error!(%error, "could not fetch stories"))
        .ok()?;
    let captured_at = Utc::now();
    let pulse = compute(&posts, &baseline.mentions());
    baseline.update(&pulse.topics, captured_at);
    tracing::info!(
        posts = posts.len(),
        topics = pulse.topics.len(),
        "refreshed"
    );
    Some(Reading { pulse, captured_at })
}
