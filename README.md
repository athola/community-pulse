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
| [`crates/server`](crates/server) | Axum server: fetches Hacker News, serves the API and the demo. |
| [`crates/web`](crates/web) | Leptos demo for desktop and phones. |

## Use the library

```toml
[dependencies]
community-pulse = { git = "https://github.com/athola/community-pulse" }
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
| `GET /pulse/graph?min_edge_weight=2` | Topics, the links between them, and clusters |
| `GET /pulse/compare` | Pulse ranking beside a plain mention ranking |

Results refresh at most every two minutes. If Hacker News is down, the last
result is served with a `warning`, or `503` if there is none yet.

| Variable | Default | Purpose |
|----------|---------|---------|
| `PORT` | `8000` | Port to listen on |
| `WEB_DIR` | `crates/web/dist` | Built web demo |
| `BASELINE_PATH` | `data/baseline.json` | Where earlier mention counts are kept |
| `RUST_LOG` | `info` | Log filter |

## Develop

```bash
make check               # lint and test, as CI does
make dev-api             # terminal 1
make dev-web             # terminal 2: live reload at http://localhost:8080
make hooks               # install git hooks (needs pre-commit)
```

`make help` lists every target.

## Deploy

[`render.yaml`](render.yaml) deploys the Docker image to
[Render](https://dashboard.render.com): choose New, then Blueprint, and select
this repository. Render's free disk is temporary, so each deploy starts a new
baseline.

Pushing a new version in `Cargo.toml` to `master` creates a tag. A tag builds
the Docker image and a GitHub release.

## License

[MIT](LICENSE)
