//! Keeps a current pulse in memory while anyone is asking for it.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use community_pulse::{Pulse, Topics};
use jiff::Timestamp;
use tokio::sync::watch;
use tokio::time::Instant;

use crate::baseline::BaselineStore;
use crate::hn::HackerNews;

const STORIES: usize = 100;

/// A computed pulse and when its posts were fetched.
#[derive(Debug)]
pub struct Reading {
    pub pulse: Pulse,
    pub captured_at: Timestamp,
    /// Time of the counts that trends are measured against.
    pub trend_since: Option<Timestamp>,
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

/// When to fetch again.
#[derive(Clone, Copy, Debug)]
pub struct Schedule {
    pub after_success: Duration,
    pub after_failure: Duration,
    /// Fetching pauses once nobody has asked for this long.
    pub idle_after: Duration,
    /// A request waits for a fetch if the last one is older than this. Longer
    /// than `after_success`, so it only happens after a pause.
    pub max_age: Duration,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            after_success: Duration::from_secs(120),
            after_failure: Duration::from_secs(15),
            idle_after: Duration::from_secs(10 * 60),
            max_age: Duration::from_secs(5 * 60),
        }
    }
}

#[derive(Default)]
struct Status {
    latest: Option<Latest>,
    /// When the last fetch ended, whether or not it succeeded.
    fetched_at: Option<Instant>,
}

/// A handle to the latest reading. Fetching stops when all clones are dropped.
#[derive(Clone)]
pub struct PulseService {
    status: watch::Receiver<Status>,
    last_asked: Arc<watch::Sender<Instant>>,
    max_age: Duration,
}

impl PulseService {
    /// Starts fetching at once. Must be called within a Tokio runtime.
    pub fn start(
        source: HackerNews,
        topics: Topics,
        baseline_path: PathBuf,
        schedule: Schedule,
    ) -> Self {
        let (status_sender, status) = watch::channel(Status::default());
        let (last_asked, asked) = watch::channel(Instant::now());
        let baseline = Arc::new(Mutex::new(BaselineStore::open(baseline_path)));
        tokio::spawn(keep_fresh(
            source,
            topics,
            baseline,
            schedule,
            status_sender,
            asked,
        ));
        Self {
            status,
            last_asked: Arc::new(last_asked),
            max_age: schedule.max_age,
        }
    }

    /// Returns the latest reading. Waits for a fetch only at the start and when
    /// fetching had paused for long enough to make the reading too old.
    pub async fn latest(&self) -> Result<Latest, Unavailable> {
        self.last_asked.send_replace(Instant::now());
        let mut status = self.status.clone();
        let recent = |s: &Status| s.fetched_at.is_some_and(|at| at.elapsed() < self.max_age);
        status
            .wait_for(recent)
            .await
            .ok()
            .and_then(|status| status.latest.clone())
            .ok_or(Unavailable)
    }
}

async fn keep_fresh(
    source: HackerNews,
    topics: Topics,
    baseline: Arc<Mutex<BaselineStore>>,
    schedule: Schedule,
    status: watch::Sender<Status>,
    mut asked: watch::Receiver<Instant>,
) {
    let source = Arc::new(source);
    let topics = Arc::new(topics);
    loop {
        // A task of its own, so that a panic counts as a failed refresh. If it
        // ended this loop, no request would be answered again.
        let refreshed = tokio::spawn(refresh(source.clone(), topics.clone(), baseline.clone()))
            .await
            .inspect_err(|error| tracing::error!(%error, "refresh failed"))
            .unwrap_or(None);
        let wait = if refreshed.is_some() {
            schedule.after_success
        } else {
            schedule.after_failure
        };
        status.send_modify(|status| {
            status.fetched_at = Some(Instant::now());
            match refreshed {
                Some(reading) => {
                    status.latest = Some(Latest {
                        reading: Arc::new(reading),
                        stale: false,
                    });
                }
                None => {
                    if let Some(latest) = &mut status.latest {
                        latest.stale = true;
                    }
                }
            }
        });
        tokio::time::sleep(wait).await;
        // Pauses here while idle. An error means the service was dropped.
        let in_use = |at: &Instant| at.elapsed() < schedule.idle_after;
        if asked.wait_for(in_use).await.is_err() {
            return;
        }
    }
}

async fn refresh(
    source: Arc<HackerNews>,
    topics: Arc<Topics>,
    baseline: Arc<Mutex<BaselineStore>>,
) -> Option<Reading> {
    let posts = source
        .top_stories(STORIES)
        .await
        .inspect_err(|error| tracing::error!(%error, "could not fetch stories"))
        .ok()?;
    // Computing and writing to disk would hold up requests on this thread.
    let analysis = tokio::task::spawn_blocking(move || {
        let mut baseline = baseline.lock().unwrap_or_else(PoisonError::into_inner);
        let captured_at = Timestamp::now();
        let earlier = baseline.baseline(captured_at).cloned();
        let trend_since = earlier.as_ref().map(|s| s.captured_at);
        let pulse = topics.compute(&posts, &earlier.map(|s| s.mentions).unwrap_or_default());
        baseline.record(&pulse.baseline, captured_at);
        tracing::info!(
            posts = posts.len(),
            topics = pulse.topics.len(),
            "refreshed"
        );
        Reading {
            pulse,
            captured_at,
            trend_since,
        }
    });
    analysis
        .await
        .inspect_err(|error| tracing::error!(%error, "could not analyse stories"))
        .ok()
}
