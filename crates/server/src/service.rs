//! Keeps a current pulse in memory while anyone is asking for it.

use std::error::Error;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use community_pulse::{Pulse, Topics};
use jiff::Timestamp;
use tokio::sync::watch;
use tokio::task::{JoinHandle, spawn_blocking};
use tokio::time::Instant;

use crate::baseline::{self, History};
use crate::hn::{Failure, FetchError, FrontPage, HackerNews};

const STORIES: usize = 100;
/// The longest wait that Hacker News can ask for.
const MAX_WAIT: Duration = Duration::from_secs(60 * 60);

/// A computed pulse and when its posts were fetched.
#[derive(Debug)]
pub(crate) struct Reading {
    pub pulse: Pulse,
    pub captured_at: Timestamp,
    /// Time of the counts that trends are measured against.
    pub trend_since: Option<Timestamp>,
    /// Whether nearly all stories were found.
    pub complete: bool,
}

/// The latest reading, and why the last attempt to renew it failed, if it did.
#[derive(Clone, Debug)]
pub(crate) struct Latest {
    pub reading: Arc<Reading>,
    pub failure: Option<Failure>,
}

/// No reading has ever succeeded.
#[derive(Clone, Debug)]
pub(crate) struct Unavailable {
    pub failure: Failure,
    /// Time until the next attempt.
    pub retry_after: Duration,
}

/// When to fetch again.
#[derive(Clone, Copy, Debug)]
pub struct Schedule {
    pub after_success: Duration,
    /// Hacker News can ask for a longer wait.
    pub after_failure: Duration,
    /// Fetching pauses once nobody has asked for this long.
    pub idle_after: Duration,
    /// A request waits for a fetch if the last one is older than this. Must be
    /// longer than `after_success`, so that it only happens after a pause.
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

impl Schedule {
    /// Time from a fetch to the next one.
    fn wait(&self, failure: Option<Failure>) -> Duration {
        match failure {
            None => self.after_success,
            Some(Failure::Limited { retry_after }) => retry_after
                .unwrap_or(self.after_success)
                .clamp(self.after_failure, MAX_WAIT.max(self.after_failure)),
            Some(_) => self.after_failure,
        }
    }
}

#[derive(Default)]
struct Status {
    reading: Option<Arc<Reading>>,
    /// Why the last fetch failed, if it did.
    failure: Option<Failure>,
    /// Unset until the first fetch has ended.
    next_fetch: Option<Instant>,
    /// Requests get the status as it is until then, and later wait for a fetch.
    fresh_until: Option<Instant>,
}

/// A handle to the latest reading. No fetch starts once all clones are dropped.
#[derive(Clone)]
pub struct PulseService {
    status: watch::Receiver<Status>,
    last_asked: watch::Sender<Instant>,
}

impl PulseService {
    /// Starts fetching at once. Must be called within a Tokio runtime.
    ///
    /// Panics if `schedule.max_age` is not longer than `schedule.after_success`.
    pub fn start(
        source: HackerNews,
        topics: Topics,
        baseline_path: PathBuf,
        schedule: Schedule,
    ) -> Self {
        let source = Arc::new(source);
        let fetch = move || {
            let source = source.clone();
            async move { source.top_stories(STORIES).await }
        };
        Self::start_with(fetch, topics, baseline_path, schedule)
    }

    fn start_with<F>(
        fetch: impl Fn() -> F + Send + 'static,
        topics: Topics,
        baseline_path: PathBuf,
        schedule: Schedule,
    ) -> Self
    where
        F: Future<Output = Result<FrontPage, FetchError>> + Send + 'static,
    {
        assert!(
            schedule.max_age > schedule.after_success,
            "requests would wait for every fetch"
        );
        let (status_sender, status) = watch::channel(Status::default());
        let (last_asked, asked) = watch::channel(Instant::now());
        let analyst = Arc::new(Analyst {
            topics,
            history: Mutex::new(History::load(&baseline_path)),
        });
        baseline::check_writable(&baseline_path);
        let saver = Saver {
            path: baseline_path,
            running: None,
        };
        tokio::spawn(keep_fresh(
            fetch,
            analyst,
            saver,
            schedule,
            status_sender,
            asked,
        ));
        Self { status, last_asked }
    }

    /// Whether readings are still renewed. If not, only a restart helps.
    pub(crate) fn is_running(&self) -> bool {
        self.status.has_changed().is_ok()
    }

    /// Returns the latest reading. Waits for a fetch only at the start and when
    /// fetching had paused for long enough to make the reading too old.
    pub(crate) async fn latest(&self) -> Result<Latest, Unavailable> {
        self.last_asked.send_replace(Instant::now());
        let mut status = self.status.clone();
        let fresh = |s: &Status| s.fresh_until.is_some_and(|until| Instant::now() < until);
        let Ok(status) = status.wait_for(fresh).await else {
            return Err(Unavailable {
                failure: Failure::Internal,
                retry_after: MAX_WAIT,
            });
        };
        let wait = |next: Instant| next.saturating_duration_since(Instant::now());
        match &status.reading {
            Some(reading) => Ok(Latest {
                reading: reading.clone(),
                failure: status.failure,
            }),
            None => Err(Unavailable {
                failure: status.failure.unwrap_or(Failure::Internal),
                retry_after: status.next_fetch.map_or(Duration::ZERO, wait),
            }),
        }
    }
}

/// Turns posts into readings.
struct Analyst {
    topics: Topics,
    history: Mutex<History>,
}

impl Analyst {
    /// Also returns the history if it has to be saved.
    fn analyse(&self, page: &FrontPage) -> (Reading, Option<History>) {
        let captured_at = Timestamp::now();
        let mut history = self.history.lock().unwrap_or_else(PoisonError::into_inner);
        let earlier = history.baseline(captured_at);
        let trend_since = earlier.map(|s| s.captured_at);
        let none = Default::default();
        let mentions = earlier.map_or(&none, |s| &s.mentions);
        let pulse = self.topics.compute(&page.posts, mentions);
        // Counts of half a page would later make every topic seem to rise.
        let changed = page.complete && history.record(&pulse.baseline, captured_at);
        tracing::info!(
            posts = page.posts.len(),
            topics = pulse.topics.len(),
            "refreshed"
        );
        let reading = Reading {
            pulse,
            captured_at,
            trend_since,
            complete: page.complete,
        };
        (reading, changed.then(|| history.clone()))
    }
}

/// Saves the history without holding anything up, even if the disk hangs.
struct Saver {
    path: PathBuf,
    running: Option<JoinHandle<()>>,
}

impl Saver {
    fn save(&mut self, history: History) {
        if self
            .running
            .as_ref()
            .is_some_and(|task| !task.is_finished())
        {
            tracing::warn!(path = ?self.path, "still saving the previous baseline");
            return;
        }
        let path = self.path.clone();
        // A failure is only logged: the history works until the next restart.
        self.running = Some(spawn_blocking(move || {
            if let Err(error) = history.save(&path) {
                tracing::warn!(%error, ?path, "could not save baseline");
            }
        }));
    }
}

async fn keep_fresh<F>(
    fetch: impl Fn() -> F,
    analyst: Arc<Analyst>,
    mut saver: Saver,
    schedule: Schedule,
    status: watch::Sender<Status>,
    mut asked: watch::Receiver<Instant>,
) where
    F: Future<Output = Result<FrontPage, FetchError>> + Send + 'static,
{
    loop {
        // A task of its own, so that a panic counts as a failed refresh. If it
        // ended this loop, there would never be another reading.
        let refreshed = tokio::spawn(refresh(fetch(), analyst.clone()))
            .await
            .unwrap_or_else(|error| {
                tracing::error!(%error, "refresh failed");
                Err(Failure::Internal)
            });
        let wait = schedule.wait(refreshed.as_ref().err().copied());
        let mut unsaved = None;
        status.send_modify(|status| {
            let now = Instant::now();
            status.next_fetch = Some(now + wait);
            status.fresh_until = Some(now + schedule.max_age.max(wait));
            status.failure = refreshed.as_ref().err().copied();
            if let Ok((reading, history)) = refreshed {
                status.reading = Some(Arc::new(reading));
                unsaved = history;
            }
        });
        if let Some(history) = unsaved {
            saver.save(history);
        }
        tokio::time::sleep(wait).await;
        // Pauses here while idle. The channel closes when the service is dropped.
        let in_use = |at: &Instant| at.elapsed() < schedule.idle_after;
        if asked.wait_for(in_use).await.is_err() || asked.has_changed().is_err() {
            return;
        }
    }
}

async fn refresh(
    page: impl Future<Output = Result<FrontPage, FetchError>>,
    analyst: Arc<Analyst>,
) -> Result<(Reading, Option<History>), Failure> {
    let page = page.await.map_err(|error| {
        tracing::error!(
            error = &error as &(dyn Error + 'static),
            "could not fetch stories"
        );
        error.failure
    })?;
    // Computing would hold up requests on this thread.
    spawn_blocking(move || analyst.analyse(&page))
        .await
        .map_err(|error| {
            tracing::error!(%error, "could not analyse stories");
            Failure::Internal
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use community_pulse::Post;

    const SECOND: Duration = Duration::from_secs(1);

    fn page() -> FrontPage {
        FrontPage {
            posts: vec![Post {
                title: "Rust".into(),
                ..Post::default()
            }],
            complete: true,
        }
    }

    /// Runs the service against a source that takes no time, and returns the
    /// seconds at which it fetched. `reply` gets the number of the fetch.
    fn start(
        schedule: Schedule,
        reply: impl Fn(usize) -> Result<FrontPage, FetchError> + Clone + Send + Sync + 'static,
    ) -> (PulseService, Arc<Mutex<Vec<u64>>>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let started = Instant::now();
        let fetches = Arc::new(Mutex::new(Vec::new()));
        let log = fetches.clone();
        let fetch = move || {
            let (log, reply) = (log.clone(), reply.clone());
            async move {
                let number = {
                    let mut log = log.lock().unwrap();
                    log.push(started.elapsed().as_secs());
                    log.len()
                };
                reply(number)
            }
        };
        let path = dir.path().join("baseline.json");
        let service = PulseService::start_with(fetch, Topics::default(), path, schedule);
        (service, fetches, dir)
    }

    #[tokio::test(start_paused = true)]
    async fn keeps_to_the_schedule_and_survives_a_panic() {
        let (service, fetches, _dir) = start(Schedule::default(), |number| {
            assert_ne!(number, 2, "a panic for this test");
            Ok(page())
        });
        assert_eq!(service.latest().await.unwrap().failure, None);

        tokio::time::sleep(125 * SECOND).await;
        let latest = service.latest().await.unwrap();
        assert_eq!(latest.failure, Some(Failure::Internal));
        assert_eq!(latest.reading.pulse.topics.len(), 1);

        // Pauses 10 minutes after the last request, which was at 125 seconds.
        tokio::time::sleep(1_875 * SECOND).await;
        let expected = [0, 120, 135, 255, 375, 495, 615];
        assert_eq!(*fetches.lock().unwrap(), expected);

        // The next request starts a fetch and waits for it.
        assert_eq!(service.latest().await.unwrap().failure, None);
        assert_eq!(fetches.lock().unwrap()[7..], [2_000]);
        assert!(service.is_running());
    }

    #[tokio::test(start_paused = true)]
    async fn waits_as_long_as_hacker_news_asks() {
        for (retry_after, second) in [
            (Some(400), 400),
            (None, 120),
            (Some(0), 15),
            (Some(1_000_000), 3_600),
        ] {
            let (service, fetches, _dir) = start(
                Schedule {
                    idle_after: 10_000 * SECOND,
                    ..Schedule::default()
                },
                move |_| {
                    Err(FetchError::for_test(Failure::Limited {
                        retry_after: retry_after.map(Duration::from_secs),
                    }))
                },
            );
            let unavailable = service.latest().await.unwrap_err();
            assert_eq!(unavailable.retry_after, second * SECOND);
            // Requests in the meantime are answered at once.
            tokio::time::sleep((second - 1) * SECOND).await;
            assert_eq!(service.latest().await.unwrap_err().retry_after, SECOND);
            tokio::time::sleep(2 * SECOND).await;
            assert_eq!(*fetches.lock().unwrap(), [0, u64::from(second)]);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn stops_when_the_last_handle_is_dropped() {
        let (service, fetches, _dir) = start(Schedule::default(), |_| Ok(page()));
        service.latest().await.unwrap();
        drop(service);
        tokio::time::sleep(1_000 * SECOND).await;
        assert_eq!(*fetches.lock().unwrap(), [0]);
    }

    #[tokio::test]
    #[should_panic = "requests would wait for every fetch"]
    async fn refuses_a_schedule_that_makes_requests_wait() {
        let schedule = Schedule {
            max_age: Schedule::default().after_success,
            ..Schedule::default()
        };
        start(schedule, |_| Ok(page()));
    }
}
