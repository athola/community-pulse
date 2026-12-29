# Scoring

How [`crates/core`](../crates/core/src) turns posts into a ranking.

## Pulse score

```
score = 0.25 * min(velocity / 3, 1)
      + 0.25 * eigenvector
      + 0.20 * betweenness
      + 0.15 * pagerank
      + 0.15 * author_share
```

Each term is clamped to [0, 1], so the score is too. It is rounded to 4
decimals. Topics with equal scores keep the order in which they first appear.

## Velocity

```
velocity = topic_mentions / max(posts / topics, 1)
```

This compares a topic with the average topic in the same batch. It is relative
popularity, not growth over time. The cap at 3 stops one dominant topic from
filling the score on volume alone.

`temporal_velocity` is growth over time: current mentions divided by the
baseline's. It is reported but does not affect the score. A topic whose baseline
is zero gets 2. The server replaces its baseline once it is an hour old.

## Topic graph

Topics are nodes. Two topics are linked if at least one post mentions both.
Centrality ignores how many posts they share; that count is reported on the edge.
Topics with no links score 0 on all three measures.

### Eigenvector centrality

A topic scores highly when its neighbours do. Power iteration runs on `A + I`
from a vector of ones until the total change is below `n * 1e-6`, with the result
scaled to an L2 norm of 1. Plain `A` would never settle on bipartite graphs, such
as a star. If 100 iterations are not enough, all scores are 0.

In a graph of several separate groups, only the group with the largest
eigenvalue keeps a score above 0.

### Betweenness centrality

```
betweenness(v) = sum over s, t of (paths(s, t) through v / paths(s, t)) / ((n - 1)(n - 2) / 2)
```

Paths are shortest paths, found with Brandes' algorithm. The result is 1 when
every path between other topics passes through `v`.

### PageRank

```
rank(u) = 0.15 / n + 0.85 * sum over neighbours v of rank(v) / degree(v)
```

Links count in both directions. Ranks sum to 1, so in a graph of 10 topics this
term adds little to any single score.

## Author share

```
author_share = topic_authors / all_authors
```

A topic raised by many people outranks one pushed by a few.

## Clusters

A cluster is a connected component of at least 3 topics.

## Known limits

Topics are matched by whole words from a fixed list in
[`topics.rs`](../crates/core/src/topics.rs). Matching does not consider meaning:
a post about rust on a car counts as Rust, and a title such as "Let It Go"
counts as Go. "Go" and "React" need their capital letter, so "written in go" is
missed.
