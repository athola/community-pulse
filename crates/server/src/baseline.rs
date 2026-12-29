//! Keeps the mention counts that temporal velocity is measured against.

use std::fs;
use std::io;
use std::path::PathBuf;

use chrono::{DateTime, TimeDelta, Utc};
use community_pulse::{Baseline, Topic};
use serde::{Deserialize, Serialize};

const MIN_AGE: TimeDelta = TimeDelta::hours(1);

#[derive(Serialize, Deserialize)]
struct Snapshot {
    captured_at: DateTime<Utc>,
    mentions: Baseline,
}

pub struct BaselineStore {
    path: PathBuf,
    current: Option<Snapshot>,
}

impl BaselineStore {
    /// Opens the store. A missing or unreadable file means there is no baseline.
    pub fn open(path: PathBuf) -> Self {
        let current = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .inspect_err(|error| tracing::warn!(%error, ?path, "ignoring invalid baseline"))
                .ok(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => {
                tracing::warn!(%error, ?path, "could not read baseline");
                None
            }
        };
        Self { path, current }
    }

    pub fn mentions(&self) -> Baseline {
        self.current
            .as_ref()
            .map(|s| s.mentions.clone())
            .unwrap_or_default()
    }

    /// Replaces the baseline once it is an hour old.
    ///
    /// A failed write is logged, not returned: the baseline still works until
    /// the process restarts.
    pub fn update(&mut self, topics: &[Topic], now: DateTime<Utc>) {
        if topics.is_empty()
            || self
                .current
                .as_ref()
                .is_some_and(|s| now - s.captured_at < MIN_AGE)
        {
            return;
        }
        let snapshot = Snapshot {
            captured_at: now,
            mentions: topics
                .iter()
                .map(|t| (t.slug.clone(), t.mention_count))
                .collect(),
        };
        if let Err(error) = self.write(&snapshot) {
            tracing::warn!(%error, path = ?self.path, "could not save baseline");
        }
        self.current = Some(snapshot);
    }

    fn write(&self, snapshot: &Snapshot) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&self.path, serde_json::to_vec(snapshot)?)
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

    #[test]
    fn keeps_a_baseline_for_an_hour_and_across_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/baseline.json");
        let start = Utc::now();

        let mut store = BaselineStore::open(path.clone());
        assert!(store.mentions().is_empty());
        store.update(&topics(3), start);
        store.update(&topics(8), start + TimeDelta::minutes(59));
        assert_eq!(store.mentions()["rust"], 3);

        let mut reopened = BaselineStore::open(path);
        assert_eq!(reopened.mentions()["rust"], 3);
        reopened.update(&topics(8), start + TimeDelta::minutes(60));
        assert_eq!(reopened.mentions()["rust"], 8);
    }

    #[test]
    fn ignores_an_invalid_file_and_empty_updates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("baseline.json");
        fs::write(&path, "not json").unwrap();
        let mut store = BaselineStore::open(path);
        store.update(&[], Utc::now());
        assert!(store.mentions().is_empty());
    }
}
