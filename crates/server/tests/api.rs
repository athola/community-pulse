//! Runs the real router against a local stand-in for the Hacker News API.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use axum::extract::connect_info::IntoMakeServiceWithConnectInfo;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use community_pulse::{GraphResponse, PulseResponse, RankComparison};
use community_pulse_server::{HackerNews, PulseService, RateLimit, Schedule, router};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::TcpListener;

#[derive(Default)]
struct FakeHn {
    down: AtomicBool,
    slow: AtomicBool,
    list_requests: AtomicUsize,
    searches: AtomicUsize,
}

async fn list(State(hn): State<Arc<FakeHn>>) -> Result<Json<Vec<u64>>, StatusCode> {
    hn.list_requests.fetch_add(1, Ordering::SeqCst);
    if hn.down.load(Ordering::SeqCst) {
        return Err(StatusCode::BAD_GATEWAY);
    }
    if hn.slow.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_millis(800)).await;
    }
    Ok(Json((1..=9).collect()))
}

/// Finds the requested stories, in no useful order. Number 4 has no details, and
/// the rest are not stories.
async fn search(
    State(hn): State<Arc<FakeHn>>,
    Query(query): Query<HashMap<String, String>>,
) -> Json<Value> {
    hn.searches.fetch_add(1, Ordering::SeqCst);
    let requested = |id: u64| query["tags"].contains(&format!("story_{id}"));
    let story = |id: u64, title: &str, author: &str| json!({"objectID": id.to_string(), "title": title, "author": author, "points": id, "num_comments": 4});
    let hits: Vec<Value> = [
        (4, json!({"objectID": "4"})),
        (3, story(3, "Python on Kubernetes", "chris")),
        (1, story(1, "Rust and Python packaging", "ada")),
        (2, story(2, "Rust extensions for Python", "brian")),
    ]
    .into_iter()
    .filter(|(id, _)| requested(*id))
    .map(|(_, story)| story)
    .collect();
    Json(json!({ "hits": hits }))
}

async fn serve(app: IntoMakeServiceWithConnectInfo<Router, SocketAddr>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

struct TestApp {
    url: String,
    hn: Arc<FakeHn>,
    dir: TempDir,
}

impl TestApp {
    async fn start() -> Self {
        Self::start_with(FakeHn::default(), Schedule::default(), 1_000).await
    }

    async fn start_with(hn: FakeHn, schedule: Schedule, rate_limit: u32) -> Self {
        let hn = Arc::new(hn);
        let hn_url = serve(
            Router::new()
                .route("/topstories.json", get(list))
                .route("/search", get(search))
                .with_state(hn.clone())
                .into_make_service_with_connect_info(),
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<title>demo</title>").unwrap();
        let service = PulseService::start(
            HackerNews::with_base_urls(hn_url.clone(), hn_url).unwrap(),
            dir.path().join("baseline.json"),
            schedule,
        );
        let limit = RateLimit::new(
            rate_limit.try_into().unwrap(),
            Some("x-client".parse().unwrap()),
        );
        let url = serve(router(service, limit, dir.path())).await;
        Self { url, hn, dir }
    }

    async fn get(&self, path: &str) -> reqwest::Response {
        reqwest::get(format!("{}{path}", self.url)).await.unwrap()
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
        self.get(path)
            .await
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap()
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
    let app = TestApp::start_with(down(), Schedule::default(), 1_000).await;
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
    assert_eq!(python.temporal_velocity, None);
    assert_eq!(python.sample_posts[0].id, "3");
    assert_eq!(
        python.sample_posts[0].url,
        "https://news.ycombinator.com/item?id=3"
    );
    assert!(app.dir.path().join("baseline.json").exists());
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

    let none: PulseResponse = app.json("/pulse/current?min_score=1").await;
    assert_eq!((none.topics.len(), none.total_count), (0, 0));

    let bad = app.get("/pulse/current?limit=-1").await;
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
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
    let body: RankComparison = app.json("/pulse/compare").await;
    assert_eq!(body.pulse_ranking, ["python", "rust", "cloud"]);
    assert_eq!(body.mention_ranking, ["python", "rust", "cloud"]);
    assert!(!body.hypothesis_supported);
}

#[tokio::test]
async fn pauses_when_idle_and_catches_up_on_the_next_request() {
    let schedule = Schedule {
        idle_after: Duration::from_millis(200),
        max_age: Duration::from_millis(200),
        ..RAPID
    };
    let app = TestApp::start_with(FakeHn::default(), schedule, 1_000).await;
    let before: PulseResponse = app.json("/pulse/current").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let fetches = app.hn.list_requests.load(Ordering::SeqCst);
    assert!(fetches > 1);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(app.hn.list_requests.load(Ordering::SeqCst), fetches);

    let asked_at = chrono::Utc::now();
    let after: PulseResponse = app.json("/pulse/current").await;
    assert!(before.captured_at < asked_at && after.captured_at >= asked_at);

    // An outage during the pause must not leave the request waiting.
    app.hn.down.store(true, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(600)).await;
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
    let app = TestApp::start_with(FakeHn::default(), RAPID, 1_000).await;
    app.get("/pulse/current").await;
    app.hn.slow.store(true, Ordering::SeqCst);
    let before = app.hn.list_requests.load(Ordering::SeqCst);
    // Two more fetches started, so at least the second one is a slow one.
    app.until(|| app.hn.list_requests.load(Ordering::SeqCst) >= before + 2)
        .await;

    let quick = tokio::time::timeout(Duration::from_millis(400), app.get("/pulse/current"));
    assert_eq!(quick.await.unwrap().status(), StatusCode::OK);
}

#[tokio::test]
async fn an_outage_marks_data_stale_until_it_ends() {
    let app = TestApp::start_with(FakeHn::default(), RAPID, 100_000).await;
    let first: PulseResponse = app.json("/pulse/current").await;
    assert_eq!(first.warning, None);

    app.hn.down.store(true, Ordering::SeqCst);
    let stale = app.current_where(|p| p.warning.is_some()).await;
    assert_eq!(stale.topics.len(), 3);

    app.hn.down.store(false, Ordering::SeqCst);
    let recovered = app.current_where(|p| p.warning.is_none()).await;
    assert!(recovered.captured_at > stale.captured_at);
}

#[tokio::test]
async fn reports_an_outage_and_does_not_hammer_the_source() {
    let app = TestApp::start_with(down(), Schedule::default(), 1_000).await;
    for _ in 0..2 {
        let response = app.get("/pulse/current").await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body: Value = response.json().await.unwrap();
        assert!(body["detail"].as_str().unwrap().contains("unavailable"));
    }
    assert_eq!(app.hn.list_requests.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn limits_each_client_on_pulse_endpoints_only() {
    let app = TestApp::start_with(FakeHn::default(), Schedule::default(), 4).await;
    let http = reqwest::Client::new();
    let get = async |path: &str, client: &str| {
        let request = http.get(format!("{}{path}", app.url));
        request.header("x-client", client).send().await.unwrap()
    };
    assert_eq!(get("/pulse/current", "192.0.2.1").await.status(), 200);
    assert_eq!(get("/pulse/graph", "192.0.2.1").await.status(), 200);

    let refused = get("/pulse/current", "192.0.2.1").await;
    assert_eq!(refused.status(), StatusCode::TOO_MANY_REQUESTS);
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
    let page = app.get("/").await.text().await.unwrap();
    assert_eq!(page, "<title>demo</title>");
    assert_eq!(app.get("/missing").await.status(), StatusCode::NOT_FOUND);
}
