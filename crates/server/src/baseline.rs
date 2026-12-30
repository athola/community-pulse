//! Keeps recent mention counts, which trends are measured against.
//!
//! Comparing with counts from about an hour ago needs several snapshots. With a
//! single one, all trends would start again from nothing at each replacement.

use std::fs;
use std::io;
use std::path::PathBuf;

use community_pulse::{Baseline, Topic};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

/// How far back to compare, once there is that much history.
const COMPARE_AFTER: SignedDuration = SignedDuration::from_hours(1);
/// Time between snapshots.
const SPACING: SignedDuration = SignedDuration::from_mins(10);
/// Older counts say little about what is emerging now.
const MAX_AGE: SignedDuration = SignedDuration::from_hours(24);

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

    /// The counts to compare with: the latest that are at least an hour old, or
    /// else the oldest there are.
    pub fn baseline(&mut self, now: Timestamp) -> Option<&Snapshot> {
        // Also drops times far in the future, left by a clock that was wrong.
        self.snapshots
            .retain(|s| now.duration_since(s.captured_at).abs() <= MAX_AGE);
        let old_enough = |s: &&Snapshot| now.duration_since(s.captured_at) >= COMPARE_AFTER;
        self.snapshots
            .iter()
            .rfind(old_enough)
            .or(self.snapshots.first())
    }

    /// Records the counts, unless the last snapshot is less than 10 minutes old.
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

    fn topics(rust_posts: usize) -> Vec<Topic> {
        let post = Post {
            title: "Rust news".into(),
            ..Post::default()
        };
        compute(&vec![post; rust_posts], &Baseline::new()).topics
    }

    fn minute(n: i64) -> Timestamp {
        Timestamp::UNIX_EPOCH + SignedDuration::from_mins(n)
    }

    /// Mentions of Rust in the baseline at a time.
    fn rust(store: &mut BaselineStore, now: i64) -> Option<u32> {
        store.baseline(minute(now)).map(|s| s.mentions["rust"])
    }

    #[test]
    fn the_baseline_stays_about_an_hour_behind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/baseline.json");
        let mut store = BaselineStore::open(path.clone());
        assert_eq!(rust(&mut store, 0), None);
        // A refresh every 2 minutes, for 5 hours. The count tells the time.
        for now in (0..300).step_by(2) {
            if now > 0 {
                let age = now - i64::from(rust(&mut store, now).unwrap() - 1);
                let expected = if now < 60 { now..=now } else { 60..=69 };
                assert!(expected.contains(&age), "{age} minutes old at {now}");
            }
            store.record(&topics(now as usize + 1), minute(now));
            assert!(store.snapshots.len() <= 8);
        }
        // Survives a restart.
        let expected = rust(&mut store, 300);
        assert_eq!(rust(&mut BaselineStore::open(path), 300), expected);
    }

    #[test]
    fn forgets_counts_from_another_day() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = BaselineStore::open(dir.path().join("baseline.json"));
        store.record(&topics(3), minute(0));
        assert_eq!(rust(&mut store, 24 * 60), Some(3));
        assert_eq!(rust(&mut store, 24 * 60 + 1), None);
        // A clock that was a year ahead does not stop the recording for a year.
        store.record(&topics(4), minute(365 * 24 * 60));
        assert_eq!(rust(&mut store, 0), None);
        store.record(&topics(5), minute(0));
        assert_eq!(rust(&mut store, 1), Some(5));
    }

    #[test]
    fn ignores_an_invalid_file_and_empty_updates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("baseline.json");
        fs::write(&path, "not json").unwrap();
        let mut store = BaselineStore::open(path);
        store.record(&[], minute(0));
        assert_eq!(rust(&mut store, 0), None);
    }
}
