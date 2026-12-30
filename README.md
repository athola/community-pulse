# Community Pulse

[![CI](https://github.com/athola/community-pulse/actions/workflows/ci.yml/badge.svg)](https://github.com/athola/community-pulse/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A Rust library that finds emerging topics in community posts, with an HTTP
server and a Leptos web demo that run it on Hacker News.

Topics are ranked by five signals, not by mention count alone:

| Signal | Weight | Rewards |
|--------|--------|---------|
| Velocity | 25% | More mentions than the average topic |
| Eigenvector centrality | 25% | Links to other important topics |
| Betweenness centrality | 20% | Bridging separate groups of topics |
| PageRank | 15% | Authority in the topic graph |
| Author spread | 15% | Many independent authors |

[Scoring notes](docs/math.md) give the formulas.

## Layout

| Crate | Purpose |
|-------|---------|
| [`crates/core`](crates/core) | The `community-pulse` library. No I/O; also runs in the browser. |
| [`crates/api`](crates/api) | Reply types shared by the server and the demo. |
| [`crates/server`](crates/server) | Axum server: fetches Hacker News, serves the API and the demo. |
| [`crates/web`](crates/web) | Leptos demo for desktop and phones. |

## Use the library

```toml
[dependencies]
community-pulse = { git = "https://github.com/athola/community-pulse", tag = "v0.2.0" }
```

```rust
use community_pulse::{Baseline, Post, compute};

let posts = vec![Post {
    id: "1".into(),
    title: "Rust bindings for Postgres".into(),
    author: "ada".into(),
    ..Post::default()
}];
let pulse = compute(&posts, &Baseline::new());

for topic in &pulse.topics {
    println!("{} {:.2}", topic.label, topic.pulse_score);
}
```

`Baseline` holds earlier mention counts by topic. Pass one to get
`temporal_velocity`, the change since then.

`compute` looks for ten topics: AI, Rust, Python, JavaScript, Go, databases,
cloud, security, startups and open source. Use `Topics` to add your own, or start
from `Topics::empty()` to use only yours:

```rust
use community_pulse::Topics;

let topics = Topics::default().with("zig", "Zig", ["zig", "ziglang*"]);
let pulse = topics.compute(&posts, &Baseline::new());
```

Keywords match whole words in any case. A final `*` allows any ending. For a word
with other meanings, use `with_topic` and give the words around it that tell
which is meant, as the library does for Go and Rust.

## Run the demo

With Docker:

```bash
docker build -t community-pulse .
docker run --rm -p 8000:8000 community-pulse
```

Or with [Rust](https://rustup.rs) and [Trunk](https://trunkrs.dev):

```bash
make run
```

Then open <http://localhost:8000>. To try it on a phone, use your computer's
address on the same network. The page can be added to the home screen.

## API

| Endpoint | Returns |
|----------|---------|
| `GET /health` | Health check |
| `GET /pulse/current?limit=20&offset=0&min_score=0` | Ranked topics |
| `GET /pulse/graph?min_edge_weight=2` | Topics, links with at least that many shared posts, and clusters formed by all links |
| `GET /pulse/compare` | Pulse ranking beside a plain mention ranking |

While in use, the server refreshes its result in the background every two
minutes, with one request to the Hacker News API and one to its
[search API](https://hn.algolia.com/api). It stops after 10 minutes without
visitors. Requests wait for a fetch, usually a second or two, only after a start
or such a pause. If Hacker News is down, the last result is served with a
`warning`, or `503` if there is none yet.

Replies hold `captured_at`, the time of the fetch. `temporal_velocity` compares a
topic's mentions with counts from up to about a day earlier, and `trend_since` is
the time of those counts. `temporal_velocity` and `trend_since` are `null` until
the server has an hour of history.

Each client may make 120 requests to the `/pulse` endpoints in any minute: 60 at
once, then one more each second. Beyond that it gets `429` with a `Retry-After`
header.

| Variable | Default | Purpose |
|----------|---------|---------|
| `PORT` | `8000` | Port to listen on |
| `WEB_DIR` | `crates/web/dist` | Built web demo |
| `TOPICS_PATH` | none | JSON file with more topics |
| `BASELINE_PATH` | `data/baseline.json` | Where mention counts of the last two days are kept |
| `RATE_LIMIT` | `120` | Most requests per client in any minute |
| `CLIENT_IP_HEADER` | none | Header holding the client's address |
| `RUST_LOG` | `info` | Log filter |

The server does not start if `PORT`, `TOPICS_PATH`, `RATE_LIMIT` or
`CLIENT_IP_HEADER` is not valid. The error names the setting.

Set `CLIENT_IP_HEADER` behind a reverse proxy, or all visitors share one limit.
Choose a header the proxy overwrites, such as `CF-Connecting-IP` on Cloudflare.
Clients can forge any other, including the start of `X-Forwarded-For`.

### Add topics

Set `TOPICS_PATH` to a file such as:

```json
{
  "topics": [
    { "slug": "zig", "label": "Zig", "keywords": ["zig", "ziglang*"] },
    {
      "slug": "swift",
      "label": "Swift",
      "keywords": ["swiftui", "swiftdata"],
      "ambiguous": [
        {
          "word": "swift",
          "topic_before": ["in", "using"],
          "other_before": ["taylor"],
          "other_after": ["response"],
          "topic_after": ["compiler", "package"],
          "otherwise": "topic_if_capitalized"
        }
      ]
    }
  ]
}
```

A topic with a built-in slug, such as `rust`, replaces the built-in one. Add
`"built_in": false` to use only the topics in the file. `otherwise` says what the
word means if its neighbours do not tell: `topic`, `topic_if_capitalized` or
`other`.

With Docker, mount the file:

```bash
docker run --rm -p 8000:8000 -v "$PWD/topics.json:/topics.json:ro" \
  -e TOPICS_PATH=/topics.json community-pulse
```

## Develop

```bash
make demo                # rank recent Hacker News stories with the library
make check               # lint and test
make ci                  # all that CI runs (also needs Trunk, cargo-audit and Docker)
make smoke               # check the server against the real Hacker News
make dev-api             # terminal 1
make dev-web             # terminal 2: live reload at http://localhost:8080
make hooks               # install git hooks (needs pre-commit)
```

`make help` lists every target.

## Deploy

[`render.yaml`](render.yaml) deploys the Docker image to
[Render](https://dashboard.render.com): choose New, then Blueprint, and select
this repository. It deploys once CI has passed. Render's free disk is temporary,
so trends start again an hour after each deploy, restart or wake-up from idling.
To keep them, add a persistent disk (a paid feature) and point `BASELINE_PATH` at
a file on it.

The blueprint reads client addresses from `CF-Connecting-IP`, which Render does
not document. If the log says "no client address in header", change
`CLIENT_IP_HEADER`.

To release, push a new version in `Cargo.toml` to `master`. Once CI passes, it
creates the tag and starts the [release workflow](.github/workflows/release.yml),
which publishes the Docker image and a GitHub release.

## License

[MIT](LICENSE)
