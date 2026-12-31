//! Keeps recent mention counts, which trends are measured against.
//!
//! Counts hardly move within an hour but clearly do within a day, so a day is the
//! aim. That needs several snapshots. With a single one, all trends would start
//! again from nothing at each replacement.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use community_pulse::Baseline;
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

impl Snapshot {
    /// Negative if the snapshot is from the future.
    fn age(&self, now: Timestamp) -> SignedDuration {
        now.duration_since(self.captured_at)
    }
}

/// Snapshots, oldest first.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct History {
    snapshots: Vec<Snapshot>,
}

impl History {
    /// Reads a saved history. A missing or unreadable file means there is none.
    pub fn load(path: &Path) -> Self {
        let history: Self = match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .inspect_err(|error| tracing::warn!(%error, ?path, "ignoring invalid baseline"))
                .unwrap_or_default(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::default(),
            Err(error) => {
                tracing::warn!(%error, ?path, "could not read baseline");
                Self::default()
            }
        };
        let newest = history.snapshots.last().map(|s| s.captured_at.to_string());
        let snapshots = history.snapshots.len();
        tracing::info!(?path, snapshots, newest, "loaded baseline");
        history
    }

    /// Writes to a second file first, so that a failure cannot damage the history
    /// that is already saved.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let mut file = create_temporary(path)?;
        file.write_all(&serde_json::to_vec(self)?)?;
        file.sync_all()?;
        fs::rename(temporary(path), path)
    }

    /// The counts to compare with: the latest that are at least a day old, or else
    /// the oldest there are, if those are at least an hour old.
    pub fn baseline(&self, now: Timestamp) -> Option<&Snapshot> {
        let mut usable = self.snapshots.iter().filter(|s| s.age(now) <= MAX_AGE);
        let oldest = usable.clone().next();
        usable
            .rfind(|s| s.age(now) >= COMPARE_AFTER)
            .or(oldest.filter(|s| s.age(now) >= MIN_AGE))
    }

    /// Records the counts and returns whether that changed the history.
    ///
    /// Does nothing if no topic was mentioned, or if the last snapshot is less
    /// than half an hour old.
    pub fn record(&mut self, mentions: &Baseline, now: Timestamp) -> bool {
        // Those from the future are left by a clock that was wrong. They would
        // stop the recording until that time comes.
        self.snapshots.retain(|s| s.age(now) > -SPACING);
        let recent = |s: &Snapshot| s.age(now) < SPACING;
        if mentions.values().all(|&count| count == 0) || self.snapshots.last().is_some_and(recent) {
            return false;
        }
        // Those before the current baseline will not be needed again.
        let since = self.baseline(now).map(|s| s.captured_at);
        self.snapshots
            .retain(|s| s.age(now) <= MAX_AGE && since.is_none_or(|since| s.captured_at >= since));
        self.snapshots.push(Snapshot {
            captured_at: now,
            mentions: mentions.clone(),
        });
        true
    }
}

/// Tells at the start, not after the first save, if the path cannot be used.
pub fn check_writable(path: &Path) {
    let result = create_temporary(path).and_then(|_| fs::remove_file(temporary(path)));
    if let Err(error) = result {
        tracing::warn!(%error, ?path, "trends will start again after a restart: cannot write baseline");
    }
}

fn create_temporary(path: &Path) -> io::Result<fs::File> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::File::create(temporary(path))
}

fn temporary(path: &Path) -> PathBuf {
    path.with_added_extension("tmp")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In minutes.
    const DAY: i64 = 24 * 60;

    fn mentions(rust: u32) -> Baseline {
        [("rust".into(), rust), ("security".into(), 0)].into()
    }

    fn minute(n: i64) -> Timestamp {
        Timestamp::UNIX_EPOCH + SignedDuration::from_mins(n)
    }

    /// Mentions of Rust in the baseline at a time.
    fn rust(history: &History, now: i64) -> Option<u32> {
        history.baseline(minute(now)).map(|s| s.mentions["rust"])
    }

    #[test]
    fn the_baseline_goes_back_from_an_hour_to_a_day() {
        let mut history = History::default();
        // A refresh every 2 minutes, for 3 days. The count tells the time.
        for now in (0..3 * DAY).step_by(2) {
            let age = rust(&history, now).map(|count| now - i64::from(count - 1));
            match now {
                0..60 => assert_eq!(age, None, "at {now}"),
                60..DAY => assert_eq!(age, Some(now)),
                _ => assert!((DAY..DAY + 30).contains(&age.unwrap()), "{age:?} at {now}"),
            }
            history.record(&mentions(now as u32 + 1), minute(now));
            assert!(history.snapshots.len() <= 50);
        }
    }

    #[test]
    fn records_every_half_hour_and_only_if_there_is_something() {
        let mut history = History::default();
        assert!(!history.record(&mentions(0), minute(0)));
        assert!(!history.record(&Baseline::new(), minute(0)));
        assert!(history.record(&mentions(3), minute(0)));
        assert!(!history.record(&mentions(4), minute(29)));
        assert!(history.record(&mentions(5), minute(30)));
        assert_eq!(history.baseline(minute(60)).unwrap().mentions, mentions(3));
    }

    #[test]
    fn forgets_counts_older_than_two_days() {
        let mut history = History::default();
        history.record(&mentions(3), minute(0));
        assert_eq!(rust(&history, 2 * DAY), Some(3));
        assert_eq!(rust(&history, 2 * DAY + 1), None);
        history.record(&mentions(4), minute(2 * DAY + 1));
        assert_eq!(history.snapshots.len(), 1);
    }

    #[test]
    fn a_clock_that_ran_ahead_does_not_stop_the_recording() {
        for ahead in [31, DAY, 365 * DAY] {
            let mut history = History::default();
            history.record(&mentions(4), minute(ahead));
            assert_eq!(rust(&history, 0), None);
            assert!(history.record(&mentions(5), minute(0)), "{ahead}");
            assert_eq!(rust(&history, 60), Some(5), "{ahead}");
        }
    }

    #[test]
    fn survives_a_restart_and_a_failed_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/baseline.json");
        let mut history = History::load(&path);
        history.record(&mentions(3), minute(0));
        history.save(&path).unwrap();
        assert_eq!(rust(&History::load(&path), 60), Some(3));

        // A folder in place of the second file makes the next write fail.
        fs::create_dir(temporary(&path)).unwrap();
        history.record(&mentions(4), minute(30));
        history.save(&path).unwrap_err();
        assert_eq!(History::load(&path).snapshots.len(), 1);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_no_history() {
        let dir = tempfile::tempdir().unwrap();
        assert!(History::load(dir.path()).snapshots.is_empty());
        let path = dir.path().join("baseline.json");
        fs::write(&path, "not json").unwrap();
        assert!(History::load(&path).snapshots.is_empty());
        check_writable(&path);
        assert_eq!(fs::read(&path).unwrap(), b"not json");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
