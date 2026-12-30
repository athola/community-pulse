//! Keeps recent mention counts, which trends are measured against.
//!
//! Counts hardly move within an hour but clearly do within a day, so a day is the
//! aim. That needs several snapshots. With a single one, all trends would start
//! again from nothing at each replacement.

use std::fs;
use std::io;
use std::path::PathBuf;

use community_pulse::{Baseline, Topic};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

/// How far back to compare, once there is that much history.
const COMPARE_AFTER: SignedDuration = SignedDuration::from_hours(24);
/// With less history than this there is no baseline. Nearly all counts would be
/// the same, which would look like a finding.
const MIN_AGE: SignedDuration = SignedDuration::from_hours(1);
/// Time between snapshots.
const SPACING: SignedDuration = SignedDuration::from_mins(30);
/// Older counts say little about what is emerging now.
const MAX_AGE: SignedDuration = SignedDuration::from_hours(48);

#[derive(Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub captured_at: Timestamp,
    pub mentions: Baseline,
}

pub struct BaselineStore {
    path: PathBuf,
    /// Oldest first.
    snapshots: Vec<Snapshot>,
}

impl BaselineStore {
    /// Opens the store. A missing or unreadable file means there is no history.
    pub fn open(path: PathBuf) -> Self {
        let snapshots = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .inspect_err(|error| tracing::warn!(%error, ?path, "ignoring invalid baseline"))
                .unwrap_or_default(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => {
                tracing::warn!(%error, ?path, "could not read baseline");
                Vec::new()
            }
        };
        Self { path, snapshots }
    }

    /// The counts to compare with: the latest that are at least a day old, or else
    /// the oldest there are, if those are at least an hour old.
    pub fn baseline(&mut self, now: Timestamp) -> Option<&Snapshot> {
        // Also drops times far in the future, left by a clock that was wrong.
        self.snapshots
            .retain(|s| now.duration_since(s.captured_at).abs() <= MAX_AGE);
        let age = |s: &Snapshot| now.duration_since(s.captured_at);
        self.snapshots
            .iter()
            .rfind(|s| age(s) >= COMPARE_AFTER)
            .or(self.snapshots.first().filter(|s| age(s) >= MIN_AGE))
    }

    /// Records the counts, unless the last snapshot is less than half an hour old.
    ///
    /// A failed write is logged, not returned: the history still works until the
    /// process restarts.
    pub fn record(&mut self, topics: &[Topic], now: Timestamp) {
        let recent = |s: &Snapshot| now.duration_since(s.captured_at) < SPACING;
        if topics.is_empty() || self.snapshots.last().is_some_and(recent) {
            return;
        }
        // Those before the current baseline will not be needed again.
        if let Some(since) = self.baseline(now).map(|s| s.captured_at) {
            self.snapshots.retain(|s| s.captured_at >= since);
        }
        self.snapshots.push(Snapshot {
            captured_at: now,
            mentions: topics
                .iter()
                .map(|t| (t.slug.clone(), t.mention_count))
                .collect(),
        });
        if let Err(error) = self.write() {
            tracing::warn!(%error, path = ?self.path, "could not save baseline");
        }
    }

    fn write(&self) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&self.path, serde_json::to_vec(&self.snapshots)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use community_pulse::{Post, compute};

    /// In minutes.
    const DAY: i64 = 24 * 60;

    fn topics(rust_mentions: u32) -> Vec<Topic> {
        let post = Post {
            title: "Rust news".into(),
            ..Post::default()
        };
        let mut topics = compute(&[post], &Baseline::new()).topics;
        topics[0].mention_count = rust_mentions;
        topics
    }

    fn minute(n: i64) -> Timestamp {
        Timestamp::UNIX_EPOCH + SignedDuration::from_mins(n)
    }

    /// Mentions of Rust in the baseline at a time.
    fn rust(store: &mut BaselineStore, now: i64) -> Option<u32> {
        store.baseline(minute(now)).map(|s| s.mentions["rust"])
    }

    #[test]
    fn the_baseline_goes_back_from_an_hour_to_a_day() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/baseline.json");
        let mut store = BaselineStore::open(path.clone());
        // A refresh every 2 minutes, for 3 days. The count tells the time.
        for now in (0..3 * DAY).step_by(2) {
            let age = rust(&mut store, now).map(|count| now - i64::from(count - 1));
            match now {
                0..60 => assert_eq!(age, None, "at {now}"),
                60..DAY => assert_eq!(age, Some(now)),
                _ => assert!((DAY..DAY + 30).contains(&age.unwrap()), "{age:?} at {now}"),
            }
            store.record(&topics(now as u32 + 1), minute(now));
            assert!(store.snapshots.len() <= 50);
        }
        // Survives a restart.
        let expected = rust(&mut store, 3 * DAY);
        assert!(expected.is_some());
        assert_eq!(rust(&mut BaselineStore::open(path), 3 * DAY), expected);
    }

    #[test]
    fn forgets_counts_older_than_two_days() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = BaselineStore::open(dir.path().join("baseline.json"));
        store.record(&topics(3), minute(0));
        assert_eq!(rust(&mut store, 2 * DAY), Some(3));
        assert_eq!(rust(&mut store, 2 * DAY + 1), None);
        // A clock that was a year ahead does not stop the recording for a year.
        store.record(&topics(4), minute(365 * DAY));
        assert_eq!(rust(&mut store, 0), None);
        store.record(&topics(5), minute(0));
        assert_eq!(rust(&mut store, 60), Some(5));
    }

    #[test]
    fn works_in_memory_if_the_file_cannot_be_read_or_written() {
        let dir = tempfile::tempdir().unwrap();
        // A folder in place of the file.
        let mut store = BaselineStore::open(dir.path().into());
        store.record(&topics(3), minute(0));
        assert_eq!(rust(&mut store, 60), Some(3));
    }

    #[test]
    fn ignores_an_invalid_file_and_empty_updates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("baseline.json");
        fs::write(&path, "not json").unwrap();
        let mut store = BaselineStore::open(path);
        store.record(&[], minute(0));
        assert_eq!(rust(&mut store, 60), None);
    }
}
