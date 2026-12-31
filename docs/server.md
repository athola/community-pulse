# Server

How to use, configure and deploy [`crates/server`](../crates/server). The
[README](../README.md#run-the-demo) says how to start it.

## API

| Endpoint | Returns |
|----------|---------|
| `GET /health` | `200` while the server works, `503` if it needs a restart |
| `GET /pulse/current?limit=20&offset=0&min_score=0` | Ranked topics |
| `GET /pulse/graph?min_edge_weight=2` | Topics, links with at least that many shared posts, and clusters formed by all links |
| `GET /pulse/compare` | Pulse ranking beside a plain mention ranking |

The values shown are the defaults. `limit` is at most 100, and larger values are
lowered to that. `min_score` is from 0 to 1.

While in use, the server refreshes its result in the background every two
minutes, with one request to the Hacker News API and one to its
[search API](https://hn.algolia.com/api). It analyses the first 100 stories of the
front page. It stops after 10 minutes without visitors. Requests wait for a fetch,
usually a second or two, only after a start or such a pause.

A refresh that fails is repeated after 15 seconds, or later if Hacker News asks
for that. Until one works, the last result is served with a `warning` that names
the cause. A `warning` also appears if more than 10 of the 100 stories are
missing.

### Replies

All three replies have:

| Field | Meaning |
|-------|---------|
| `captured_at` | Time of the fetch |
| `trend_since` | Time of the counts behind `trend`, or `null`. Not in `/pulse/compare` |
| `warning` | What is wrong with the data, or `null` |

`/pulse/current` adds `topics` and `total_count`, the number of topics before
`limit` and `offset`. `/pulse/graph` adds:

- `nodes`: all topics.
- `edges`: `source`, `target` and `shared_posts`. An edge has no direction.
- `clusters`: groups of at least three linked topics, each with `topics`.

`/pulse/compare` adds `pulse_ranking` and `mention_ranking`, `rankings_differ`,
and `differences`: topics that are at least two places apart, each with `topic`,
`change`, `mention_rank`, `pulse_rank` and `reasons`. Reasons are
`high_mention_ratio`, `high_centrality`, `many_authors` and `combined_signals`.

Topics are named by slug in edges, clusters, rankings and differences. A topic
in full has:

| Field | Meaning |
|-------|---------|
| `slug`, `label` | Name for programs and for people |
| `pulse_score` | [Score](math.md) from 0 to 1 |
| `pulse_rank`, `mention_rank` | Place by score and by mentions, from 1 |
| `mention_count`, `unique_authors` | Posts about the topic, and their authors |
| `mention_ratio` | Mentions relative to the average topic, which has 1 |
| `earlier_mentions`, `trend` | See below. `null` if unknown |
| `centrality` | Eigenvector centrality among the linked topics |
| `sample_posts` | Up to three, with `id`, `title`, `url`, `score` and `comment_count` |

`trend` is a topic's mentions divided by `earlier_mentions`, an earlier count: the
latest that is at least a day old (at most two), or until then the oldest there
is. It is 2 for a topic that had none. It is `null` until the server has an hour
of history, and for a topic that it did not look for at that time.

### Errors

Errors are JSON with the reason in `detail`: `400` for an invalid parameter, `429`
over the rate limit, `500` if the server itself failed, and `503` if there is no
data yet. All but `400` have a `Retry-After` header.

No client can make more than 120 requests to the `/pulse` endpoints in any minute:
60 at once, then one more each second. Steady use therefore gets 60 a minute.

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

A blank value counts as unset. The server does not start if `PORT`, `TOPICS_PATH`,
`RATE_LIMIT`, `CLIENT_IP_HEADER` or `RUST_LOG` is not valid. The error names the
setting. The log shows the values in use.

The Docker image sets `WEB_DIR=/app/web` and `BASELINE_PATH=/tmp/baseline.json`,
so the history goes with the container. To keep it, mount a folder that user 65532
can write to:

```bash
mkdir -p data && sudo chown 65532 data
docker run --rm -p 8000:8000 -v "$PWD/data:/data" \
  -e BASELINE_PATH=/data/baseline.json community-pulse
```

Mount the folder and not the file, because the server replaces the file.

Set `CLIENT_IP_HEADER` behind a reverse proxy, or all visitors share one limit.
Choose a header the proxy overwrites, such as `CF-Connecting-IP` on Cloudflare.
Clients can forge any other. The header must hold one address and nothing else. A
list, as in `X-Forwarded-For`, or an address with a port is not read, and those
visitors share the limit of the proxy.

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

A topic with a built-in slug replaces the built-in one. These are `ai`, `cloud`,
`database`, `golang`, `javascript`, `open-source`, `python`, `rust`, `security`
and `startup`. Note that Go is `golang`. Add `"built_in": false` to use only the
topics in the file. `otherwise` says what the word means if its neighbours do not
tell: `topic`, `topic_if_capitalized` (the default) or `other`.

The server does not start if a topic in the file could never be found.

On a phone, circles in the graph of the web demo begin to overlap at about 20 to
30 topics.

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
not document. If the log says "no client address in the header", change
`CLIENT_IP_HEADER`.
