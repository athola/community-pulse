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
use community_pulse::Topics;
use community_pulse_api::{CompareResponse, GraphResponse, PulseResponse};
use community_pulse_server::{HackerNews, PulseService, RateLimit, Schedule, Timeouts, router};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, oneshot};
use tokio::task::JoinHandle;

#[derive(Default)]
struct FakeHn {
    down: AtomicBool,
    /// Never answers.
    stuck: AtomicBool,
    stuck_requests: AtomicUsize,
    /// Adds this many spaces to the list, which stays valid.
    padding: AtomicUsize,
    /// Lists this many extra entries that the search does not know.
    unknown: AtomicUsize,
    /// Added to the points of each story, to tell a new fetch from an old one.
    bonus: AtomicUsize,
    list_requests: AtomicUsize,
    searches: AtomicUsize,
}

async fn list(State(hn): State<Arc<FakeHn>>) -> Result<String, StatusCode> {
    hn.list_requests.fetch_add(1, Ordering::SeqCst);
    if hn.down.load(Ordering::SeqCst) {
        return Err(StatusCode::BAD_GATEWAY);
    }
    if hn.stuck.load(Ordering::SeqCst) {
        hn.stuck_requests.fetch_add(1, Ordering::SeqCst);
        std::future::pending::<()>().await;
    }
    let unknown = hn.unknown.load(Ordering::SeqCst) as u64;
    let ids = json!((1..=7 + unknown).collect::<Vec<_>>()).to_string();
    Ok(" ".repeat(hn.padding.load(Ordering::SeqCst)) + &ids)
}

/// Finds the requested stories, in no useful order. Number 4 has no details,
/// number 5 is malformed, and the rest are not stories.
async fn search(
    State(hn): State<Arc<FakeHn>>,
    Query(query): Query<HashMap<String, String>>,
) -> Json<Value> {
    hn.searches.fetch_add(1, Ordering::SeqCst);
    let requested = |id: u64| query["tags"].contains(&format!("story_{id}"));
    let bonus = hn.bonus.load(Ordering::SeqCst) as u64;
    let story = |id: u64, title: &str, author: &str| json!({"objectID": id.to_string(), "title": title, "author": author, "points": id + bonus, "num_comments": 4});
    let hits: Vec<Value> = [
        (4, json!({"objectID": "4"})),
        (
            5,
            json!({"objectID": "5", "title": "Rust", "points": "many"}),
        ),
        (3, {
            let mut story = story(3, "Python on the cluster", "chris");
            story["story_text"] = "It runs on Kubernetes.".into();
            story
        }),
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
    hn: Arc<FakeHn>,
    dir: TempDir,
}

impl TestApp {
    async fn start() -> Self {
        Self::start_with(FakeHn::default(), Schedule::default(), 1_000).await
    }

    async fn start_with(hn: FakeHn, schedule: Schedule, rate_limit: u32) -> Self {
        Self::start_in(tempfile::tempdir().unwrap(), hn, schedule, rate_limit).await
    }

    async fn start_in(dir: TempDir, hn: FakeHn, schedule: Schedule, rate_limit: u32) -> Self {
        let hn = Arc::new(hn);
        let hn_url = serve(
            Router::new()
                .route("/topstories.json", get(list))
                .route("/search", get(search))
                .with_state(hn.clone())
                .into_make_service_with_connect_info(),
        )
        .await;
        std::fs::write(dir.path().join("index.html"), "<title>demo</title>").unwrap();
        let service = PulseService::start(
            HackerNews::with_base_urls(hn_url.clone(), hn_url).unwrap(),
            Topics::default(),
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
    assert_eq!(python.trend, None);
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
    let app = TestApp::start_in(dir, FakeHn::default(), Schedule::default(), 1_000).await;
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
    let app = TestApp::start_with(FakeHn::default(), RAPID, 1_000).await;
    let first: PulseResponse = app.json("/pulse/current").await;
    let later = app
        .current_where(|p| p.captured_at != first.captured_at)
        .await;
    assert_eq!(later.trend_since, None);
    assert!(later.topics.iter().all(|t| t.trend.is_none()));
}

#[tokio::test]
async fn refuses_a_front_page_that_is_mostly_missing_or_far_too_large() {
    let mostly_missing = FakeHn {
        unknown: 20.into(),
        ..FakeHn::default()
    };
    let flood = FakeHn {
        padding: (20 << 20).into(),
        ..FakeHn::default()
    };
    for hn in [mostly_missing, flood] {
        let app = TestApp::start_with(hn, Schedule::default(), 1_000).await;
        let response = app.get("/pulse/current").await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }
}

#[tokio::test]
async fn accepts_a_front_page_that_is_half_missing_or_large() {
    // Of these 8 entries the search knows 4.
    let half_missing = FakeHn {
        unknown: 1.into(),
        ..FakeHn::default()
    };
    let large = FakeHn {
        padding: (8 << 20).into(),
        ..FakeHn::default()
    };
    for hn in [half_missing, large] {
        let app = TestApp::start_with(hn, Schedule::default(), 1_000).await;
        let body: PulseResponse = app.json("/pulse/current").await;
        assert_eq!(body.total_count, 3);
    }
}

#[tokio::test]
async fn pauses_when_idle_and_catches_up_on_the_next_request() {
    let schedule = Schedule {
        idle_after: Duration::from_millis(200),
        max_age: Duration::from_millis(200),
        ..RAPID
    };
    let app = TestApp::start_with(FakeHn::default(), schedule, 1_000).await;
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
    let app = TestApp::start_with(FakeHn::default(), RAPID, 1_000).await;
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
    let app = TestApp::start_with(FakeHn::default(), RAPID, 100_000).await;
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
    let http = reqwest::Client::new();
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
async fn shutdown_lets_an_open_request_finish() {
    let arrived = Arc::new(Notify::new());
    let notify = arrived.clone();
    let slow = get(async move || {
        notify.notify_one();
        tokio::time::sleep(Duration::from_millis(200)).await;
        "done"
    });
    let app = Router::new().route("/slow", slow);
    let (address, stop, server) = start(app, Timeouts::default()).await;
    let reply = tokio::spawn(reqwest::get(format!("http://{address}/slow")));
    arrived.notified().await;
    stop.send(()).unwrap();
    server.await.unwrap();
    let reply = reply.await.unwrap().unwrap();
    assert_eq!(reply.text().await.unwrap(), "done");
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
