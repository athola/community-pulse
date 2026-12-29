//! Runs the real router against a local stand-in for the Hacker News API.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use community_pulse::{GraphResponse, PulseResponse, RankComparison};
use community_pulse_server::{HackerNews, PulseService, router};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::TcpListener;

#[derive(Default)]
struct FakeHn {
    down: AtomicBool,
    slow: AtomicBool,
    list_requests: AtomicUsize,
}

async fn list(State(hn): State<Arc<FakeHn>>) -> Result<Json<Vec<u64>>, StatusCode> {
    hn.list_requests.fetch_add(1, Ordering::SeqCst);
    if hn.down.load(Ordering::SeqCst) {
        return Err(StatusCode::BAD_GATEWAY);
    }
    if hn.slow.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    Ok(Json((1..=9).collect()))
}

async fn item(Path(file): Path<String>) -> Result<Json<Value>, StatusCode> {
    let id: u64 = file.trim_end_matches(".json").parse().unwrap();
    let story = |title: &str, by: &str| json!({"id": id, "type": "story", "title": title, "by": by, "score": id, "descendants": 4});
    Ok(Json(match id {
        1 => story("Rust and Python packaging", "ada"),
        2 => story("Rust extensions for Python", "brian"),
        3 => story("Python on Kubernetes", "chris"),
        4 => json!({"id": 4, "type": "story"}),
        5 => json!({"id": 5, "type": "job", "title": "Rust job"}),
        6 => json!({"id": 6, "type": "story", "title": "Rust", "dead": true}),
        7 => json!({"id": 7, "deleted": true}),
        8 => Value::Null,
        _ => return Err(StatusCode::INTERNAL_SERVER_ERROR),
    }))
}

async fn serve(app: Router) -> String {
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
        let hn = Arc::new(FakeHn::default());
        let hn_url = serve(
            Router::new()
                .route("/topstories.json", get(list))
                .route("/item/{file}", get(item))
                .with_state(hn.clone()),
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<title>demo</title>").unwrap();
        let service = PulseService::new(
            HackerNews::with_base_url(hn_url).unwrap(),
            dir.path().join("baseline.json"),
        );
        let url = serve(router(Arc::new(service), dir.path())).await;
        Self { url, hn, dir }
    }

    async fn get(&self, path: &str) -> reqwest::Response {
        reqwest::get(format!("{}{path}", self.url)).await.unwrap()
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

#[tokio::test]
async fn health_does_not_depend_on_hacker_news() {
    let app = TestApp::start().await;
    app.hn.down.store(true, Ordering::SeqCst);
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
async fn simultaneous_requests_share_one_fetch() {
    let app = TestApp::start().await;
    tokio::join!(
        app.get("/pulse/current"),
        app.get("/pulse/graph"),
        app.get("/pulse/compare"),
        app.get("/pulse/current"),
    );
    assert_eq!(app.hn.list_requests.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_disconnected_client_does_not_abort_the_refresh() {
    let app = TestApp::start().await;
    app.hn.slow.store(true, Ordering::SeqCst);
    let hurried = tokio::time::timeout(Duration::from_millis(100), app.get("/pulse/current"));
    assert!(hurried.await.is_err());

    assert_eq!(app.get("/pulse/current").await.status(), StatusCode::OK);
    assert_eq!(app.hn.list_requests.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn reports_an_outage_and_does_not_hammer_the_source() {
    let app = TestApp::start().await;
    app.hn.down.store(true, Ordering::SeqCst);
    for _ in 0..2 {
        let response = app.get("/pulse/current").await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body: Value = response.json().await.unwrap();
        assert!(body["detail"].as_str().unwrap().contains("unavailable"));
    }
    assert_eq!(app.hn.list_requests.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn serves_the_web_demo_at_the_root() {
    let app = TestApp::start().await;
    let page = app.get("/").await.text().await.unwrap();
    assert_eq!(page, "<title>demo</title>");
    assert_eq!(app.get("/missing").await.status(), StatusCode::NOT_FOUND);
}
