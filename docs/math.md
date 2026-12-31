# Scoring

How [`crates/core`](../crates/core/src) turns posts into a ranking.

## Pulse score

```
score = 0.25 * min(mention_ratio / 3, 1)
      + 0.25 * eigenvector
      + 0.20 * betweenness
      + 0.15 * pagerank
      + 0.15 * author_share
```

Each term is clamped to [0, 1], so the score is too. It is rounded to 4
decimals. Topics with equal scores keep the order in which they first appear.

## Mention ratio and trend

```
mention_ratio = topic_mentions / (all_mentions / topics)
```

This compares a topic with the average topic in the same batch: at 2, it has
twice as many mentions. It is not growth over time. Posts that name no topic do
not count, and a post that names two counts for both. The cap at 3 stops one
dominant topic from filling the score on volume alone.

`trend` is growth over time: current mentions divided by the
baseline's. It is reported but does not affect the score. A topic that the
baseline does not mention gets 2. Without a baseline there is no value.

The server saves its counts every 30 minutes and compares with the latest that
are at least a day old, or the oldest it has until then. With less than an hour
of history it reports no trend. Counts over two days old are dropped.
`trend_since` gives the time of the counts used.

A day is long enough for counts to move. In 22 real snapshots from December 2025,
they changed by 1.5 stories per topic from one day to the next. In an hour they
hardly change, so a trend over minutes would nearly always read "no change".

Rebuilding yesterday's front page from the search API would give trends right
after a start, but it is not accurate enough. Tested on the same snapshots, for
topics with at least 4 mentions it told rising, steady and falling apart 70% of
the time. Comparing with each topic's usual count did so 75% of the time.

## Topic graph

Topics are nodes. Two topics are linked if at least one post mentions both.
Centrality ignores how many posts they share; that count is reported on the edge.
Topics with no links score 0 on all three measures.

### Eigenvector centrality

A topic scores highly when its neighbours do. Power iteration runs on `A + I`
from a vector of ones until the total change is below `n * 1e-6`, with the result
scaled to an L2 norm of 1. Plain `A` would never settle on bipartite graphs, such
as a star. If 1000 iterations are not enough, the last estimate is used.

In a graph of several separate groups, only the group with the largest
eigenvalue keeps a score well above 0. This takes a few hundred iterations when
two groups are similar.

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

## Finding topics

Topics are matched by whole words. The built-in ones are in
[`topics.rs`](../crates/core/src/topics.rs), and callers can add others with
`Topics`.

Some names are also ordinary words. Of the built-in ones, these are Go, Rust,
Cargo, React and Angular. For these,
[`sense.rs`](../crates/core/src/sense.rs) looks at the words on either side. The
first rule that applies decides:

1. A hyphenated word that is not the technology, as in "go**-to**".
2. A word before it that signals the technology, as in "written **in** go".
3. A word beside it that signals something else, as in "**Pokémon** Go" or "Go
   **wrong**".
4. A word or version after it that signals the technology, as in "cargo
   **build**" or "go **1.30**".
5. Otherwise a default: Rust counts, Go, React and Angular count if capitalized,
   and Cargo does not count.

A neighbouring word is strong evidence of meaning
([Yarowsky 1995](https://aclanthology.org/P95-1026)), but rules like these reduce
errors without removing them. On 159 "go" titles that were not used to write the
rules, 92% of matches were right (85% with capitalization alone) and 1 of 90
titles about the language was missed. Typical errors are title-case verbs, as in
"Where Did the Money Go?", and the board game.

[`senses.rs`](../crates/core/tests/senses.rs) checks this on labelled titles. To
improve a rule, add titles there first.
