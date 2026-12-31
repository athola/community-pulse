//! Hacker News client.
//!
//! One request to the official API gives the front page in order, and one to
//! the Algolia search API gives all of its stories. The official API alone would
//! need a request for each story.
//! See <https://github.com/HackerNews/API> and <https://hn.algolia.com/api>.

use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::time::Duration;

use community_pulse::Post;
use reqwest::StatusCode;
use reqwest::header::RETRY_AFTER;
use serde::Deserialize;
use serde::de::DeserializeOwned;

const LIST_API: &str = "https://hacker-news.firebaseio.com/v0";
const SEARCH_API: &str = "https://hn.algolia.com/api/v1";
const DISCUSSION_URL: &str = "https://news.ycombinator.com/item?id=";
const FIELDS: &str = "title,story_text,author,points,num_comments";
const TIMEOUT: Duration = Duration::from_secs(10);
/// A real reply is well under 1 MiB.
const MAX_REPLY_BYTES: usize = 16 << 20;
/// A page with a smaller share of its stories is reported as incomplete. In
/// practice only one or two are missing, usually job adverts.
const COMPLETE_PERCENT: usize = 90;

pub struct HackerNews {
    http: reqwest::Client,
    list_api: String,
    search_api: String,
}

/// The stories of the front page, in its order.
#[derive(Clone, Debug)]
pub struct FrontPage {
    pub posts: Vec<Post>,
    /// Whether nearly all stories were found.
    pub complete: bool,
}

/// What kind of problem stopped a fetch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// There was no reply, or one that reports an outage.
    Unreachable,
    /// Hacker News refused the request because there were too many.
    Limited { retry_after: Option<Duration> },
    /// The reply was not as documented, or most stories were missing.
    Unexpected,
    /// The fault is in this server.
    Internal,
}

#[derive(Debug)]
pub struct FetchError {
    pub failure: Failure,
    message: String,
    source: Option<Box<dyn Error + Send + Sync>>,
}

#[cfg(test)]
impl FetchError {
    pub fn for_test(failure: Failure) -> Self {
        Self {
            failure,
            message: "made for a test".into(),
            source: None,
        }
    }
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl Error for FetchError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.source.as_ref().map(|source| &**source as _)
    }
}

#[derive(Deserialize)]
struct SearchResult {
    /// Parsed one by one, so that a malformed story does not spoil the rest.
    hits: Vec<serde_json::Value>,
}

/// A story without a title or an author is malformed. Invented values would
/// replace good data with nonsense if the API ever renamed a field.
#[derive(Deserialize)]
struct Story {
    #[serde(rename = "objectID")]
    id: String,
    title: String,
    author: String,
    story_text: Option<String>,
    points: Option<i64>,
    num_comments: Option<u32>,
}

impl HackerNews {
    pub fn new() -> reqwest::Result<Self> {
        Self::with_base_urls(LIST_API, SEARCH_API, TIMEOUT)
    }

    /// `timeout` applies to each of the two requests.
    pub fn with_base_urls(
        list_api: impl Into<String>,
        search_api: impl Into<String>,
        timeout: Duration,
    ) -> reqwest::Result<Self> {
        Ok(Self {
            http: reqwest::Client::builder().timeout(timeout).build()?,
            list_api: list_api.into(),
            search_api: search_api.into(),
        })
    }

    /// Fetches the stories among the first `limit` entries of the front page.
    ///
    /// Entries the search does not return are skipped: jobs, removed stories and
    /// any too new to be indexed. It is an error if most are missing, because the
    /// ranking would then say little about the front page.
    pub async fn top_stories(&self, limit: usize) -> Result<FrontPage, FetchError> {
        let url = format!("{}/topstories.json", self.list_api);
        let mut ids: Vec<u64> = self.get("list API", &url).await?;
        ids.truncate(limit);
        let tags: Vec<_> = ids.iter().map(|id| format!("story_{id}")).collect();
        let url = format!(
            "{}/search?tags=story,({})&hitsPerPage={limit}&attributesToRetrieve={FIELDS}&attributesToHighlight=",
            self.search_api,
            tags.join(","),
        );
        let result: SearchResult = self.get("search API", &url).await?;
        let mut stories: HashMap<String, Story> = result
            .hits
            .into_iter()
            .filter_map(|hit| {
                let id = hit["objectID"].as_str().unwrap_or_default().to_owned();
                Story::deserialize(hit)
                    .inspect_err(|error| tracing::warn!(id, %error, "skipping a malformed story"))
                    .ok()
            })
            .map(|story| (story.id.clone(), story))
            .collect();
        let posts: Vec<Post> = ids
            .iter()
            .filter_map(|id| stories.remove(&id.to_string()))
            .map(post)
            .collect();
        let found = posts.len();
        if found == 0 || found * 2 < limit {
            return Err(FetchError {
                failure: Failure::Unexpected,
                message: format!("found only {found} of {limit} stories"),
                source: None,
            });
        }
        let complete = found * 100 >= limit * COMPLETE_PERCENT;
        if !complete {
            tracing::warn!(found, limit, "many stories are missing");
        }
        Ok(FrontPage { posts, complete })
    }

    async fn get<T: DeserializeOwned>(&self, api: &str, url: &str) -> Result<T, FetchError> {
        // The URL can name 100 stories, which is too long for a log.
        let unreachable = |error: reqwest::Error| FetchError {
            failure: Failure::Unreachable,
            message: format!("no reply from the Hacker News {api}"),
            source: Some(error.without_url().into()),
        };
        let mut response = self.http.get(url).send().await.map_err(unreachable)?;
        let status = response.status();
        if !status.is_success() {
            let retry_after = response.headers().get(RETRY_AFTER);
            let seconds = retry_after.and_then(|value| value.to_str().ok()?.parse().ok());
            return Err(FetchError {
                failure: match status {
                    StatusCode::TOO_MANY_REQUESTS => Failure::Limited {
                        retry_after: seconds.map(Duration::from_secs),
                    },
                    _ if status.is_server_error() => Failure::Unreachable,
                    _ => Failure::Unexpected,
                },
                message: format!("the Hacker News {api} replied with {status}"),
                source: None,
            });
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(unreachable)? {
            if body.len() + chunk.len() > MAX_REPLY_BYTES {
                return Err(FetchError {
                    failure: Failure::Unexpected,
                    message: format!("the reply of the Hacker News {api} is too large"),
                    source: None,
                });
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body).map_err(|error| FetchError {
            failure: Failure::Unexpected,
            message: format!("could not read the reply of the Hacker News {api}"),
            source: Some(error.into()),
        })
    }
}

fn post(story: Story) -> Post {
    Post {
        url: format!("{DISCUSSION_URL}{}", story.id),
        id: story.id,
        title: story.title,
        content: plain_text(&story.story_text.unwrap_or_default()),
        author: story.author,
        score: story.points.unwrap_or_default(),
        comment_count: story.num_comments.unwrap_or_default(),
    }
}

/// Removes the tags and entities of a story's text. Titles have none.
fn plain_text(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find(['<', '&']) {
        text.push_str(&rest[..start]);
        rest = &rest[start..];
        if rest.starts_with('<') {
            let Some(end) = rest.find('>') else { break };
            if rest[1..end].eq_ignore_ascii_case("p") {
                text.push('\n');
            }
            rest = &rest[end + 1..];
        } else {
            // The longest one in use is "&#x1F600;".
            let end = rest.bytes().take(10).position(|b| b == b';');
            let decoded = end.and_then(|end| Some((entity(&rest[1..end])?, end)));
            let (character, end) = decoded.unwrap_or(('&', 0));
            text.push(character);
            rest = &rest[end + 1..];
        }
    }
    text + rest
}

fn entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "nbsp" => Some(' '),
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16),
                None => number.parse(),
            };
            char::from_u32(code.ok()?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn story_text_loses_its_markup() {
        for (html, text) in [
            ("Let&#x27;s Go!", "Let's Go!"),
            ("written in <i>go</i>, fast", "written in go, fast"),
            ("Pokémon<p>Go", "Pokémon\nGo"),
            (
                r#"<a href="https:&#x2F;&#x2F;go.dev" rel="nofollow">go.dev</a>"#,
                "go.dev",
            ),
            (
                "a &lt;b&gt; &amp;amp; &quot;c&quot; &#39;d&#39;",
                "a <b> &amp; \"c\" 'd'",
            ),
            ("AT&T; R&D &; &#xD800; &é;", "AT&T; R&D &; &#xD800; &é;"),
            ("x &", "x &"),
            ("1 < 2", "1 < 2"),
            ("", ""),
        ] {
            assert_eq!(plain_text(html), text, "{html}");
        }
    }
}
