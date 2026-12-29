//! Hacker News client.
//!
//! One request to the official API gives the front page in order, and one to
//! the Algolia search API gives all of its stories. The official API alone would
//! need a request for each story.
//! See <https://github.com/HackerNews/API> and <https://hn.algolia.com/api>.

use std::collections::HashMap;
use std::error::Error;
use std::time::Duration;

use community_pulse::Post;
use serde::Deserialize;
use serde::de::DeserializeOwned;

const LIST_API: &str = "https://hacker-news.firebaseio.com/v0";
const SEARCH_API: &str = "https://hn.algolia.com/api/v1";
const DISCUSSION_URL: &str = "https://news.ycombinator.com/item?id=";
const FIELDS: &str = "title,story_text,author,points,num_comments";
const TIMEOUT: Duration = Duration::from_secs(10);

pub struct HackerNews {
    http: reqwest::Client,
    list_api: String,
    search_api: String,
}

#[derive(Deserialize)]
struct SearchResult {
    hits: Vec<Story>,
}

#[derive(Deserialize)]
struct Story {
    #[serde(rename = "objectID")]
    id: String,
    title: Option<String>,
    story_text: Option<String>,
    author: Option<String>,
    points: Option<i64>,
    num_comments: Option<u32>,
}

impl HackerNews {
    pub fn new() -> reqwest::Result<Self> {
        Self::with_base_urls(LIST_API, SEARCH_API)
    }

    pub fn with_base_urls(
        list_api: impl Into<String>,
        search_api: impl Into<String>,
    ) -> reqwest::Result<Self> {
        Ok(Self {
            http: reqwest::Client::builder().timeout(TIMEOUT).build()?,
            list_api: list_api.into(),
            search_api: search_api.into(),
        })
    }

    /// Fetches the stories among the first `limit` entries of the front page.
    ///
    /// Entries the search does not return are skipped: jobs, removed stories and
    /// any too new to be indexed. It is an error if no story is found.
    pub async fn top_stories(
        &self,
        limit: usize,
    ) -> Result<Vec<Post>, Box<dyn Error + Send + Sync>> {
        let mut ids: Vec<u64> = self
            .get(&format!("{}/topstories.json", self.list_api))
            .await?;
        ids.truncate(limit);
        let tags: Vec<_> = ids.iter().map(|id| format!("story_{id}")).collect();
        let url = format!(
            "{}/search?tags=story,({})&hitsPerPage={limit}&attributesToRetrieve={FIELDS}&attributesToHighlight=",
            self.search_api,
            tags.join(","),
        );
        let result: SearchResult = self.get(&url).await?;
        let mut stories: HashMap<String, Story> = result
            .hits
            .into_iter()
            .map(|story| (story.id.clone(), story))
            .collect();
        let posts: Vec<Post> = ids
            .iter()
            .filter_map(|id| stories.remove(&id.to_string()))
            .map(post)
            .collect();
        if posts.is_empty() {
            return Err("the search returned none of the front page".into());
        }
        Ok(posts)
    }

    async fn get<T: DeserializeOwned>(&self, url: &str) -> reqwest::Result<T> {
        self.http
            .get(url)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await
    }
}

fn post(story: Story) -> Post {
    Post {
        url: format!("{DISCUSSION_URL}{}", story.id),
        id: story.id,
        title: story.title.unwrap_or_else(|| "Untitled".into()),
        content: story.story_text.unwrap_or_default(),
        author: story.author.unwrap_or_else(|| "anonymous".into()),
        score: story.points.unwrap_or_default(),
        comment_count: story.num_comments.unwrap_or_default(),
    }
}
