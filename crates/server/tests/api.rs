//! Runs the real router against a local stand-in for the Hacker News API.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use axum::extract::connect_info::IntoMakeServiceWithConnectInfo;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use community_pulse::Topics;
use community_pulse_api::{CompareResponse, GraphResponse, PulseResponse};
use community_pulse_server::{
    Failure, HackerNews, PulseService, RateLimit, Schedule, Timeouts, router,
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, oneshot};
use tokio::task::JoinHandle;

/// Stories on the stand-in's front page.
const STORIES: u64 = 100;

#[derive(Default)]
struct FakeHn {
    down: AtomicBool,
    /// Refuses requests and asks for a wait of 100 seconds.
    limited: AtomicBool,
    /// Never answers.
    stuck: AtomicBool,
    stuck_requests: AtomicUsize,
    /// Lists nothing.
    empty: AtomicBool,
    /// Adds this many spaces to the list, which stays valid.
    padding: AtomicUsize,
    /// The search does not know this many of the stories.
    unknown: AtomicUsize,
    /// Added to the points of each story, to tell a new fetch from an old one.
    bonus: AtomicUsize,
    list_requests: AtomicUsize,
    searches: AtomicUsize,
}

/// The front page, which is not in the order of the ids.
fn front_page() -> Vec<u64> {
    // 101 is prime, so this gives each number from 1 to 100 once.
    (1..=STORIES).map(|n| n * 37 % 101).collect()
}

async fn list(State(hn): State<Arc<FakeHn>>) -> Response {
    hn.list_requests.fetch_add(1, Ordering::SeqCst);
    if hn.down.load(Ordering::SeqCst) {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    if hn.limited.load(Ordering::SeqCst) {
        return (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "100")]).into_response();
    }
    if hn.stuck.load(Ordering::SeqCst) {
        hn.stuck_requests.fetch_add(1, Ordering::SeqCst);
        std::future::pending::<()>().await;
    }
    if hn.empty.load(Ordering::SeqCst) {
        return "[]".into_response();
    }
    // The real list has up to 500 entries.
    let ids: Vec<_> = front_page().into_iter().chain(1001..=1400).collect();
    (" ".repeat(hn.padding.load(Ordering::SeqCst)) + &json!(ids).to_string()).into_response()
}

/// Number 4 has no title or author, number 5 has points that are not a number, and
/// the others are fine. Only the first three are about known topics.
fn story(id: u64, bonus: u64) -> Value {
    let mut story = json!({
        "objectID": id.to_string(),
        "title": "Gardening notes",
        "author": format!("gardener{id}"),
        "points": id + bonus,
        "num_comments": 4,
        "created_at": "2026-01-01T00:00:00Z",
    });
    match id {
        1 => story["title"] = "Rust and Python packaging".into(),
        2 => story["title"] = "Rust extensions for Python".into(),
        3 => {
            story["title"] = "Python on the cluster".into();
            story["story_text"] = "It runs on <i>Kubernetes</i>.".into();
        }
        4 => story = json!({"objectID": "4", "points": 4}),
        5 => story["points"] = "many".into(),
        _ => {}
    }
    story
}

/// Follows the documented parameters of the real API, with its defaults.
async fn search(
    State(hn): State<Arc<FakeHn>>,
    Query(query): Query<HashMap<String, String>>,
) -> Json<Value> {
    hn.searches.fetch_add(1, Ordering::SeqCst);
    // Without the parentheses, a story would need all the tags.
    let alternatives = query["tags"]
        .strip_prefix("story,(")
        .and_then(|tags| tags.strip_suffix(")"))
        .unwrap_or_default();
    let mut ids: Vec<u64> = alternatives
        .split(',')
        .filter_map(|tag| tag.strip_prefix("story_")?.parse().ok())
        .filter(|&id| id <= STORIES - hn.unknown.load(Ordering::SeqCst) as u64)
        .collect();
    ids.sort_unstable();
    let page_size = query.get("hitsPerPage").map_or(20, |n| n.parse().unwrap());
    let wanted: Vec<_> = query["attributesToRetrieve"].split(',').collect();
    let bonus = hn.bonus.load(Ordering::SeqCst) as u64;
    let hits: Vec<Value> = ids
        .into_iter()
        .take(page_size)
        .map(|id| {
            let mut story = story(id, bonus);
            let fields = story.as_object_mut().unwrap();
            fields.retain(|name, _| name == "objectID" || wanted.contains(&name.as_str()));
            story
        })
        .collect();
    Json(json!({ "hits": hits }))
}

async fn start_hacker_news(hn: Arc<FakeHn>, timeout: Duration) -> HackerNews {
    let app = Router::new()
        .route("/v0/topstories.json", get(list))
        .route("/api/v1/search", get(search))
        .with_state(hn);
    let url = serve(app.into_make_service_with_connect_info()).await;
    HackerNews::with_base_urls(format!("{url}/v0"), format!("{url}/api/v1"), timeout).unwrap()
}

/// A client that fails instead of waiting forever.
fn client() -> reqwest::Client {
    let client = reqwest::Client::builder().no_proxy();
    client.timeout(Duration::from_secs(20)).build().unwrap()
}

async fn serve(app: IntoMakeServiceWithConnectInfo<Router, SocketAddr>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let forever = std::future::pending();
    tokio::spawn(community_pulse_server::serve(
        listener,
        app,
        Timeouts::default(),
        forever,
    ));
    url
}

struct TestApp {
    url: String,
    http: reqwest::Client,
    hn: Arc<FakeHn>,
    dir: TempDir,
}

impl TestApp {
    async fn start() -> Self {
        Self::start_with(FakeHn::default(), Schedule::default()).await
    }

    async fn start_with(hn: FakeHn, schedule: Schedule) -> Self {
        Self::start_in(tempfile::tempdir().unwrap(), hn, schedule, u32::MAX).await
    }

    async fn start_in(dir: TempDir, hn: FakeHn, schedule: Schedule, rate_limit: u32) -> Self {
        let hn = Arc::new(hn);
        let source = start_hacker_news(hn.clone(), Duration::from_secs(10)).await;
        std::fs::write(dir.path().join("index.html"), "<title>demo</title>").unwrap();
        let service = PulseService::start(
            source,
            Topics::default(),
            dir.path().join("baseline.json"),
            schedule,
        );
        let limit = RateLimit::new(
            rate_limit.try_into().unwrap(),
            Some("x-client".parse().unwrap()),
        );
        let url = serve(router(service, limit, dir.path())).await;
        Self {
            url,
            http: client(),
            hn,
            dir,
        }
    }

    async fn get(&self, path: &str) -> reqwest::Response {
        let request = self.http.get(format!("{}{path}", self.url));
        request.send().await.unwrap()
    }

    async fn until(&self, done: impl Fn() -> bool) {
        for _ in 0..500 {
            if done() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("condition not met within 5 seconds");
    }

    /// Waits for half a second without a fetch, ten times the usual interval.
    async fn until_idle(&self) {
        let fetches = || self.hn.list_requests.load(Ordering::SeqCst);
        for _ in 0..20 {
            let before = fetches();
            tokio::time::sleep(Duration::from_millis(500)).await;
            if fetches() == before {
                return;
            }
        }
        panic!("still fetching after 10 seconds");
    }

    async fn current_where(&self, wanted: impl Fn(&PulseResponse) -> bool) -> PulseResponse {
        for _ in 0..500 {
            let body = self.json("/pulse/current").await;
            if wanted(&body) {
                return body;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("no such response within 5 seconds");
    }

    async fn json<T: serde::de::DeserializeOwned>(&self, path: &str) -> T {
        let response = self.get(path).await;
        let status = response.status();
        let text = response.text().await.unwrap();
        assert!(status.is_success(), "{path}: {status}: {text}");
        serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path}: {error}: {text}"))
    }

    /// Asks for `path` and returns the explanation of the error.
    async fn problem(&self, path: &str, status: StatusCode) -> String {
        let response = self.get(path).await;
        assert_eq!(response.status(), status, "{path}");
        let body: Value = response.json().await.unwrap();
        body["detail"].as_str().unwrap().into()
    }
}

fn down() -> FakeHn {
    FakeHn {
        down: true.into(),
        ..FakeHn::default()
    }
}

/// Refreshes often enough to see it happen within a test.
const RAPID: Schedule = Schedule {
    after_success: Duration::from_millis(50),
    after_failure: Duration::from_millis(50),
    idle_after: Duration::from_secs(60),
    max_age: Duration::from_secs(60),
};

#[tokio::test]
async fn health_does_not_depend_on_hacker_news() {
    let app = TestApp::start_with(down(), Schedule::default()).await;
    let body: Value = app.json("/health").await;
    assert_eq!(body, json!({"status": "healthy"}));
}

#[tokio::test]
async fn current_ranks_live_stories_and_skips_the_rest() {
    let app = TestApp::start().await;
    let body: PulseResponse = app.json("/pulse/current").await;

    let slugs: Vec<_> = body.topics.iter().map(|t| t.slug.as_str()).collect();
    assert_eq!(slugs, ["python", "rust", "cloud"]);
    assert_eq!(body.total_count, 3);
    assert_eq!(body.warning, None);
    let python = &body.topics[0];
    assert_eq!((python.mention_count, python.unique_authors), (3, 3));
    assert_eq!(python.trend, None);
    assert_eq!(python.sample_posts[0].id, "3");
    assert_eq!(
        python.sample_posts[0].url,
        "https://news.ycombinator.com/item?id=3"
    );
    let saved = app.dir.path().join("baseline.json");
    app.until(|| saved.exists()).await;
    // Topics that nobody mentioned are saved too, to tell them from new ones.
    let saved: Value = serde_json::from_slice(&std::fs::read(saved).unwrap()).unwrap();
    assert_eq!(saved[0]["mentions"]["python"], 3);
    assert_eq!(saved[0]["mentions"]["golang"], 0);
}

#[tokio::test]
async fn current_filters_and_pages() {
    let app = TestApp::start().await;
    let page: PulseResponse = app.json("/pulse/current?limit=1&offset=1").await;
    assert_eq!(page.topics.len(), 1);
    assert_eq!(page.topics[0].slug, "rust");
    assert_eq!(page.total_count, 3);

    let past_end: PulseResponse = app.json("/pulse/current?offset=99").await;
    assert!(past_end.topics.is_empty());

    for (path, reason) in [
        ("/pulse/current?limit=-1", "limit"),
        ("/pulse/current?min_score=2", "min_score"),
        ("/pulse/current?min_score=-0.1", "min_score"),
        ("/pulse/current?min_score=NaN", "min_score"),
        ("/pulse/graph?min_edge_weight=x", "min_edge_weight"),
    ] {
        let detail = app.problem(path, StatusCode::BAD_REQUEST).await;
        assert!(detail.contains(reason), "{path}: {detail}");
    }
}

#[tokio::test]
async fn min_score_keeps_topics_with_exactly_that_score() {
    let app = TestApp::start().await;
    let all: PulseResponse = app.json("/pulse/current").await;
    let score = all.topics[1].pulse_score;
    for (min_score, count) in [(0.0, 3), (score, 2), (score + 1e-4, 1), (1.0, 0)] {
        let path = format!("/pulse/current?min_score={min_score}");
        let page: PulseResponse = app.json(&path).await;
        assert_eq!(page.topics, all.topics[..count], "{path}");
        assert_eq!(page.total_count, count, "{path}");
    }
}

#[tokio::test]
async fn a_page_has_20_topics_by_default_and_at_most_100() {
    let hn = start_hacker_news(Arc::default(), Duration::from_secs(10)).await;
    let topics = (0..150).fold(Topics::empty(), |topics, n| {
        topics.with(format!("t{n}"), "Gardening", ["gardening"])
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("baseline.json");
    let service = PulseService::start(hn, topics, path, Schedule::default());
    let limit = RateLimit::new(u32::MAX.try_into().unwrap(), None);
    let url = serve(router(service, limit, dir.path())).await;
    for (query, count) in [("", 20), ("?limit=100", 100), ("?limit=101", 100)] {
        let reply = client().get(format!("{url}/pulse/current{query}"));
        let page: PulseResponse = reply.send().await.unwrap().json().await.unwrap();
        assert_eq!(
            (page.topics.len(), page.total_count),
            (count, 150),
            "{query}"
        );
    }
}

#[tokio::test]
async fn compresses_replies() {
    let app = TestApp::start().await;
    let request = app.http.get(format!("{}/pulse/current", app.url));
    let reply = request
        .header("accept-encoding", "gzip")
        .send()
        .await
        .unwrap();
    assert_eq!(reply.headers()["content-encoding"], "gzip");
}

#[tokio::test]
async fn top_stories_come_in_the_order_of_the_front_page() {
    let hn = Arc::new(FakeHn::default());
    let source = start_hacker_news(hn.clone(), Duration::from_secs(10)).await;
    let page = source.top_stories(100).await.unwrap();
    assert!(page.complete);
    let ids: Vec<u64> = page.posts.iter().map(|p| p.id.parse().unwrap()).collect();
    let mut expected = front_page();
    // These two are malformed.
    expected.retain(|id| ![4, 5].contains(id));
    assert_eq!(ids, expected);
    let post = page.posts.iter().find(|p| p.id == "3").unwrap();
    assert_eq!(post.content, "It runs on Kubernetes.");
    assert_eq!((post.score, post.comment_count), (3, 4));

    // Large, but not too large.
    hn.padding.store(8 << 20, Ordering::SeqCst);
    let few = source.top_stories(10).await.unwrap();
    assert_eq!(few.posts.len(), 10);
}

#[tokio::test]
async fn a_failed_fetch_tells_why() {
    let limited = Failure::Limited {
        retry_after: Some(Duration::from_secs(100)),
    };
    let on = || AtomicBool::new(true);
    for (hn, failure) in [
        (
            FakeHn {
                down: on(),
                ..FakeHn::default()
            },
            Failure::Unreachable,
        ),
        (
            FakeHn {
                stuck: on(),
                ..FakeHn::default()
            },
            Failure::Unreachable,
        ),
        (
            FakeHn {
                limited: on(),
                ..FakeHn::default()
            },
            limited,
        ),
        (
            FakeHn {
                empty: on(),
                ..FakeHn::default()
            },
            Failure::Unexpected,
        ),
        // Leaves 49 stories, as two are malformed.
        (
            FakeHn {
                unknown: 49.into(),
                ..FakeHn::default()
            },
            Failure::Unexpected,
        ),
        (
            FakeHn {
                padding: (20 << 20).into(),
                ..FakeHn::default()
            },
            Failure::Unexpected,
        ),
    ] {
        let source = start_hacker_news(Arc::new(hn), Duration::from_secs(2)).await;
        let result = tokio::time::timeout(Duration::from_secs(10), source.top_stories(100)).await;
        let error = result.expect("no time limit").unwrap_err();
        assert_eq!(error.failure, failure, "{error}");
    }
}

#[tokio::test]
async fn graph_filters_edges_by_weight() {
    let app = TestApp::start().await;
    let strong: GraphResponse = app.json("/pulse/graph").await;
    assert_eq!(strong.nodes.len(), 3);
    assert_eq!(strong.edges.len(), 1);
    assert_eq!(strong.edges[0].shared_posts, 2);
    assert_eq!(strong.clusters.len(), 1);

    let all: GraphResponse = app.json("/pulse/graph?min_edge_weight=1").await;
    assert_eq!(all.edges.len(), 2);
}

#[tokio::test]
async fn compare_lists_both_rankings() {
    let app = TestApp::start().await;
    let body: CompareResponse = app.json("/pulse/compare").await;
    assert_eq!(body.comparison.pulse_ranking, ["python", "rust", "cloud"]);
    assert_eq!(body.comparison.mention_ranking, ["python", "rust", "cloud"]);
    assert!(!body.comparison.rankings_differ);
    assert_eq!(body.warning, None);
    let current: PulseResponse = app.json("/pulse/current").await;
    assert_eq!(body.captured_at, current.captured_at);
}

/// Other programs read these names, so changing one is a breaking change.
#[tokio::test]
async fn replies_keep_their_field_names() {
    let names = |value: &Value| {
        let fields = value.as_object().unwrap().keys().cloned();
        fields.collect::<Vec<_>>().join(" ")
    };
    let app = TestApp::start().await;
    let current: Value = app.json("/pulse/current").await;
    assert_eq!(
        names(&current),
        "captured_at topics total_count trend_since warning"
    );
    let topic = &current["topics"][0];
    assert_eq!(
        names(topic),
        "centrality earlier_mentions label mention_count mention_rank mention_ratio pulse_rank pulse_score \
         sample_posts slug trend unique_authors"
    );
    assert_eq!(
        names(&topic["sample_posts"][0]),
        "comment_count id score title url"
    );

    let graph: Value = app.json("/pulse/graph?min_edge_weight=1").await;
    assert_eq!(
        names(&graph),
        "captured_at clusters edges nodes trend_since warning"
    );
    assert_eq!(names(&graph["edges"][0]), "shared_posts source target");
    assert_eq!(names(&graph["clusters"][0]), "topics");

    let compare: Value = app.json("/pulse/compare").await;
    assert_eq!(
        names(&compare),
        "captured_at differences mention_ranking pulse_ranking rankings_differ warning"
    );
}

#[tokio::test]
async fn trends_are_measured_against_the_saved_baseline() {
    let dir = tempfile::tempdir().unwrap();
    let since = jiff::Timestamp::now() - jiff::SignedDuration::from_mins(70);
    let saved = json!([{"captured_at": since, "mentions": {"python": 2}}]);
    std::fs::write(dir.path().join("baseline.json"), saved.to_string()).unwrap();
    let app = TestApp::start_in(dir, FakeHn::default(), Schedule::default(), u32::MAX).await;
    let body: PulseResponse = app.json("/pulse/current").await;
    let trends: Vec<_> = body.topics.iter().map(|t| t.trend).collect();
    // Nothing is known about topics that are not in the file.
    assert_eq!(trends, [Some(1.5), None, None]);
    assert_eq!(body.trend_since, Some(since));
    let graph: GraphResponse = app.json("/pulse/graph").await;
    assert_eq!(graph.trend_since, Some(since));
}

#[tokio::test]
async fn there_are_no_trends_until_there_is_enough_history() {
    let app = TestApp::start_with(FakeHn::default(), RAPID).await;
    let first: PulseResponse = app.json("/pulse/current").await;
    let later = app
        .current_where(|p| p.captured_at != first.captured_at)
        .await;
    assert_eq!(later.trend_since, None);
    assert!(later.topics.iter().all(|t| t.trend.is_none()));
}

#[tokio::test]
async fn an_incomplete_front_page_is_reported_and_not_kept_for_trends() {
    for (unknown, complete) in [(0, true), (8, true), (9, false), (48, false)] {
        let hn = FakeHn {
            unknown: unknown.into(),
            ..FakeHn::default()
        };
        let app = TestApp::start_with(hn, RAPID).await;
        let body: PulseResponse = app.json("/pulse/current").await;
        assert_eq!(body.total_count, 3);
        assert_eq!(
            body.warning.is_none(),
            complete,
            "{unknown}: {:?}",
            body.warning
        );
        // The history is saved after the reply, and before the second fetch ends.
        app.until(|| app.hn.list_requests.load(Ordering::SeqCst) > 5)
            .await;
        let saved = app.dir.path().join("baseline.json").exists();
        assert_eq!(saved, complete, "{unknown}");
    }
}

#[tokio::test]
async fn errors_name_the_cause_and_tell_when_to_ask_again() {
    let limited = FakeHn {
        limited: true.into(),
        ..FakeHn::default()
    };
    let empty = FakeHn {
        empty: true.into(),
        ..FakeHn::default()
    };
    for (hn, detail, wait) in [
        (down(), "could not be reached", 15),
        (limited, "too many", 100),
        (empty, "unexpected reply", 15),
    ] {
        let app = TestApp::start_with(hn, Schedule::default()).await;
        let reply = app.get("/pulse/current").await;
        assert_eq!(reply.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(reply.headers()["retry-after"], wait.to_string());
        let body: Value = reply.json().await.unwrap();
        assert!(body["detail"].as_str().unwrap().contains(detail), "{body}");
    }
}

#[tokio::test]
async fn pauses_when_idle_and_catches_up_on_the_next_request() {
    let schedule = Schedule {
        idle_after: Duration::from_millis(200),
        max_age: Duration::from_millis(200),
        ..RAPID
    };
    let app = TestApp::start_with(FakeHn::default(), schedule).await;
    app.get("/pulse/current").await;
    app.until_idle().await;

    app.hn.bonus.store(100, Ordering::SeqCst);
    let after: PulseResponse = app.json("/pulse/current").await;
    assert_eq!(after.topics[0].sample_posts[0].score, 103);

    // An outage during the pause must not leave the request waiting.
    app.hn.down.store(true, Ordering::SeqCst);
    app.until_idle().await;
    let stale: PulseResponse = app.json("/pulse/current").await;
    assert!(stale.warning.is_some());
}

#[tokio::test]
async fn simultaneous_requests_share_one_fetch() {
    let app = TestApp::start().await;
    tokio::join!(
        app.get("/pulse/current"),
        app.get("/pulse/graph"),
        app.get("/pulse/compare"),
        app.get("/pulse/current"),
    );
    assert_eq!(app.hn.list_requests.load(Ordering::SeqCst), 1);
    assert_eq!(app.hn.searches.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn requests_do_not_wait_for_a_refresh() {
    let app = TestApp::start_with(FakeHn::default(), RAPID).await;
    app.get("/pulse/current").await;
    app.hn.stuck.store(true, Ordering::SeqCst);
    app.until(|| app.hn.stuck_requests.load(Ordering::SeqCst) == 1)
        .await;

    // Sooner than the fetch gives up, which takes 10 seconds.
    let reply = tokio::time::timeout(Duration::from_secs(5), app.get("/pulse/current"));
    assert_eq!(reply.await.unwrap().status(), StatusCode::OK);
}

#[tokio::test]
async fn an_outage_marks_data_stale_until_it_ends() {
    let app = TestApp::start_with(FakeHn::default(), RAPID).await;
    let first: PulseResponse = app.json("/pulse/current").await;
    assert_eq!(first.warning, None);

    app.hn.down.store(true, Ordering::SeqCst);
    let stale = app.current_where(|p| p.warning.is_some()).await;
    assert_eq!(stale.topics.len(), 3);
    let graph: GraphResponse = app.json("/pulse/graph").await;
    assert_eq!(graph.warning, stale.warning);
    let compare: CompareResponse = app.json("/pulse/compare").await;
    assert_eq!(compare.warning, stale.warning);

    app.hn.bonus.store(100, Ordering::SeqCst);
    app.hn.down.store(false, Ordering::SeqCst);
    let recovered = app.current_where(|p| p.warning.is_none()).await;
    assert_eq!(recovered.topics[0].sample_posts[0].score, 103);
}

#[tokio::test]
async fn reports_an_outage_and_does_not_hammer_the_source() {
    let app = TestApp::start_with(down(), Schedule::default()).await;
    for _ in 0..2 {
        app.problem("/pulse/current", StatusCode::SERVICE_UNAVAILABLE)
            .await;
    }
    assert_eq!(app.hn.list_requests.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn limits_each_client_on_pulse_endpoints_only() {
    let app = TestApp::start_in(
        tempfile::tempdir().unwrap(),
        FakeHn::default(),
        Schedule::default(),
        4,
    )
    .await;
    let http = client();
    let get = async |path: &str, client: &str| {
        let request = http.get(format!("{}{path}", app.url));
        request.header("x-client", client).send().await.unwrap()
    };
    assert_eq!(get("/pulse/current", "192.0.2.1").await.status(), 200);
    assert_eq!(get("/pulse/graph", "192.0.2.1").await.status(), 200);

    let refused = get("/pulse/current", "192.0.2.1").await;
    assert_eq!(refused.status(), StatusCode::TOO_MANY_REQUESTS);
    for path in ["/pulse/graph", "/pulse/compare"] {
        assert_eq!(get(path, "192.0.2.1").await.status(), 429, "{path}");
    }
    let wait: u64 = refused.headers()["retry-after"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=60).contains(&wait));

    assert_eq!(get("/pulse/current", "192.0.2.2").await.status(), 200);
    assert_eq!(get("/health", "192.0.2.1").await.status(), 200);
    assert_eq!(get("/", "192.0.2.1").await.status(), 200);
}

#[tokio::test]
async fn serves_the_web_demo_at_the_root() {
    let app = TestApp::start().await;
    let page = app.get("/").await;
    // The page names files that change with each release.
    assert_eq!(page.headers()["cache-control"], "no-cache");
    assert_eq!(page.text().await.unwrap(), "<title>demo</title>");
    assert_eq!(app.get("/missing").await.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn sends_files_that_were_compressed_in_advance() {
    let app = TestApp::start().await;
    std::fs::write(app.dir.path().join("app.wasm"), "plain").unwrap();
    std::fs::write(app.dir.path().join("app.wasm.gz"), "zipped").unwrap();
    let http = client();
    let url = format!("{}/app.wasm", app.url);
    let zipped = http.get(&url).header("accept-encoding", "gzip");
    let zipped = zipped.send().await.unwrap();
    assert_eq!(zipped.headers()["content-encoding"], "gzip");
    assert_eq!(zipped.headers()["content-type"], "application/wasm");
    assert_eq!(zipped.text().await.unwrap(), "zipped");
    let plain = http.get(&url).send().await.unwrap();
    assert_eq!(plain.text().await.unwrap(), "plain");
}

/// Serves one route that never answers, until told to stop.
async fn start_stuck(timeouts: Timeouts) -> (SocketAddr, oneshot::Sender<()>, JoinHandle<()>) {
    let app = Router::new().route("/stuck", get(std::future::pending::<()>));
    start(app, timeouts).await
}

/// Serves `app` until told to stop.
async fn start(
    app: Router,
    timeouts: Timeouts,
) -> (SocketAddr, oneshot::Sender<()>, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (stop, stopped) = oneshot::channel::<()>();
    let server = tokio::spawn(community_pulse_server::serve(
        listener,
        app.into_make_service_with_connect_info(),
        timeouts,
        async { _ = stopped.await },
    ));
    (address, stop, server)
}

#[tokio::test]
async fn drops_connections_that_do_not_send_a_request() {
    let timeouts = Timeouts {
        request: Duration::from_millis(100),
        ..Timeouts::default()
    };
    let (address, _stop, _server) = start_stuck(timeouts).await;
    for sent in ["", "GET /stuck HTTP/1.1\r\nhost: x\r\n"] {
        let mut connection = TcpStream::connect(address).await.unwrap();
        connection.write_all(sent.as_bytes()).await.unwrap();
        let mut reply = Vec::new();
        let closed = connection.read_to_end(&mut reply);
        let closed = tokio::time::timeout(Duration::from_secs(5), closed).await;
        assert!(closed.is_ok(), "still open after {sent:?}");
    }
}

#[tokio::test]
async fn shutdown_lets_an_open_request_finish_but_takes_no_new_one() {
    let (arrived, finish) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let done = Arc::new(AtomicBool::new(false));
    let (arrive, finished, set_done) = (arrived.clone(), finish.clone(), done.clone());
    let slow = get(async move || {
        arrive.notify_one();
        finished.notified().await;
        set_done.store(true, Ordering::SeqCst);
        "done"
    });
    let app = Router::new().route("/slow", slow);
    let (address, stop, server) = start(app, Timeouts::default()).await;
    let reply = tokio::spawn(client().get(format!("http://{address}/slow")).send());
    arrived.notified().await;
    stop.send(()).unwrap();
    // The listener closes soon after.
    let refused = async {
        while TcpStream::connect(address).await.is_ok() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(4), refused)
        .await
        .expect("still accepts connections");
    finish.notify_one();
    server.await.unwrap();
    // Checked here because the program ends at this point.
    assert!(done.load(Ordering::SeqCst), "did not wait for the request");
    let reply = reply.await.unwrap().unwrap();
    assert_eq!(reply.text().await.unwrap(), "done");
}

/// Reads nothing for `pause` and then the rest. Returns whether all of it came.
#[cfg(target_os = "linux")]
async fn read_after(pause: Duration, send: Duration) -> bool {
    const SIZE: usize = 50 << 20;
    let app = Router::new().route("/large", get(async || vec![b'x'; SIZE]));
    let timeouts = Timeouts {
        send,
        ..Timeouts::default()
    };
    let (address, _stop, _server) = start(app, timeouts).await;
    let mut connection = TcpStream::connect(address).await.unwrap();
    let request = b"GET /large HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n";
    connection.write_all(request).await.unwrap();
    tokio::time::sleep(pause).await;
    let mut reply = Vec::new();
    _ = connection.read_to_end(&mut reply).await;
    reply.len() > SIZE
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn drops_clients_that_do_not_read_the_reply() {
    let (pause, short) = (Duration::from_secs(4), Duration::from_millis(500));
    let (dropped, kept) = tokio::join!(
        read_after(pause, short),
        read_after(pause, Timeouts::default().send)
    );
    assert!(!dropped, "a stalled client was kept");
    assert!(kept, "a slow client was dropped");
}

#[tokio::test]
async fn shutdown_does_not_wait_forever_for_open_requests() {
    let timeouts = Timeouts {
        shutdown: Duration::from_millis(100),
        ..Timeouts::default()
    };
    let (address, stop, server) = start_stuck(timeouts).await;
    let mut connection = TcpStream::connect(address).await.unwrap();
    let request = b"GET /stuck HTTP/1.1\r\nhost: x\r\n\r\n";
    connection.write_all(request).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    stop.send(()).unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(5), server).await;
    ended.expect("still running").unwrap();
}
