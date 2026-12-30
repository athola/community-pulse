# Server

How to use, configure and deploy [`crates/server`](../crates/server). The
[README](../README.md#run-the-demo) says how to start it.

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

## Settings

The server reads these environment variables:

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

## Add topics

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

## Deploy

[`render.yaml`](../render.yaml) deploys the Docker image to
[Render](https://dashboard.render.com): choose New, then Blueprint, and select
this repository. It deploys once CI has passed.

Render's free disk is temporary, so trends start again an hour after each deploy,
restart or wake-up from idling. To keep them, add a persistent disk (a paid
feature) and point `BASELINE_PATH` at a file on it.

The blueprint reads client addresses from `CF-Connecting-IP`, which Render does
not document. If the log says "no client address in header", change
`CLIENT_IP_HEADER`.
