//! Hacker News client. API reference: <https://github.com/HackerNews/API>

use std::time::Duration;

use community_pulse::Post;
use futures_util::{StreamExt, stream};
use serde::Deserialize;
use serde::de::DeserializeOwned;

const API_BASE: &str = "https://hacker-news.firebaseio.com/v0";
const DISCUSSION_URL: &str = "https://news.ycombinator.com/item?id=";
const TIMEOUT: Duration = Duration::from_secs(10);
const CONCURRENT_REQUESTS: usize = 20;

pub struct HackerNews {
    http: reqwest::Client,
    base_url: String,
}

#[derive(Deserialize)]
struct Item {
    id: u64,
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    deleted: bool,
    #[serde(default)]
    dead: bool,
    title: Option<String>,
    text: Option<String>,
    by: Option<String>,
    #[serde(default)]
    score: i64,
    #[serde(default)]
    descendants: u32,
}

impl HackerNews {
    pub fn new() -> reqwest::Result<Self> {
        Self::with_base_url(API_BASE)
    }

    pub fn with_base_url(base_url: impl Into<String>) -> reqwest::Result<Self> {
        Ok(Self {
            http: reqwest::Client::builder().timeout(TIMEOUT).build()?,
            base_url: base_url.into(),
        })
    }

    /// Fetches the stories among the first `limit` entries of the front page.
    ///
    /// Stories that fail to load are skipped. It is an error if all of them do.
    pub async fn top_stories(&self, limit: usize) -> reqwest::Result<Vec<Post>> {
        let ids: Vec<u64> = self.get("topstories").await?;
        let items: Vec<_> = stream::iter(ids.into_iter().take(limit))
            .map(|id| async move { self.get::<Option<Item>>(&format!("item/{id}")).await })
            .buffered(CONCURRENT_REQUESTS)
            .collect()
            .await;

        let mut posts = Vec::with_capacity(items.len());
        let mut failed = 0;
        let mut last_error = None;
        for item in items {
            match item {
                Ok(item) => posts.extend(item.and_then(story)),
                Err(error) => {
                    failed += 1;
                    last_error = Some(error);
                }
            }
        }
        if let Some(error) = last_error {
            if posts.is_empty() {
                return Err(error);
            }
            tracing::warn!(failed, %error, "some stories could not be fetched");
        }
        Ok(posts)
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> reqwest::Result<T> {
        self.http
            .get(format!("{}/{path}.json", self.base_url))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await
    }
}

fn story(item: Item) -> Option<Post> {
    if item.deleted || item.dead || item.kind.as_deref() != Some("story") {
        return None;
    }
    Some(Post {
        url: format!("{DISCUSSION_URL}{}", item.id),
        id: item.id.to_string(),
        title: item.title.unwrap_or_else(|| "Untitled".into()),
        content: item.text.unwrap_or_default(),
        author: item.by.unwrap_or_else(|| "anonymous".into()),
        score: item.score,
        comment_count: item.descendants,
    })
}
