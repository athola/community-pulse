# Community Pulse

[![CI](https://github.com/athola/community-pulse/actions/workflows/ci.yml/badge.svg)](https://github.com/athola/community-pulse/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A Rust library that finds emerging topics in community posts, with an HTTP
server and a Leptos web demo that run it on Hacker News.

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

To rank recent stories in the terminal instead, run `make demo`. Its source,
[`rank.rs`](crates/core/examples/rank.rs), is a short example of the library.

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

`Baseline` holds earlier mention counts by slug. Pass the `baseline` of an earlier
`Pulse` to get `trend`, the ratio of new mentions to old ones.

`compute` looks for ten topics: AI, Rust, Python, JavaScript, Go, databases,
cloud, security, startups and open source. Use `Topics` to add your own, or start
from `Topics::empty()` to use only yours:

```rust
use community_pulse::{Baseline, Post, Topics};

let topics = Topics::default().with("zig", "Zig", ["zig", "ziglang*"]);
let posts = [Post {
    title: "Zig 1.0".into(),
    ..Post::default()
}];
let pulse = topics.compute(&posts, &Baseline::new());
assert_eq!(pulse.topics[0].label, "Zig");
```

Keywords match whole words in any case. A final `*` allows any ending. For a
word with other meanings, use `with_topic` and give the words around it that
tell which is meant, as the library does for Go and Rust.

The server can also [take topics from a file](docs/server.md#add-topics).

## How topics are ranked

The score combines five signals, so the most mentioned topic is not always first:

| Signal | Weight | Rewards |
|--------|--------|---------|
| Mention ratio | 25% | More mentions than the average topic |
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
| [`crates/paste`](crates/paste) | Replaces an unmaintained dependency of Leptos. |

## Documentation

| Page | Covers |
|------|--------|
| [Server](docs/server.md) | API, settings, adding topics, deploying |
| [Scoring](docs/math.md) | Formulas, and how topics are found in posts |
| [Changelog](CHANGELOG.md) | What changed in each version |

## Develop

```bash
make check               # lint and test
make ci                  # all that CI runs (also needs Trunk, npm, Chrome, cargo-audit and Docker)
make browser-check       # check the web demo in Chrome (needs Trunk and npm)
make smoke               # check the server against the real Hacker News
make dev-api             # terminal 1
make dev-web             # terminal 2: live reload at http://localhost:8080
make hooks               # install git hooks (needs pre-commit)
```

`make help` lists every target.

To release, change the version in `Cargo.toml`, run `cargo check` to update
`Cargo.lock`, and update the changelog and the tag under
[Use the library](#use-the-library). Push this to `master`. Once CI passes, it
creates the tag and starts the [release workflow](.github/workflows/release.yml),
which publishes the Docker image and a GitHub release. If that fails, the next
push to `master` tries again.

## License

[MIT](LICENSE)
