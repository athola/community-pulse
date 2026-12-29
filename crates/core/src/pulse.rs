//! Scoring and ranking.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use crate::graph::Graph;
use crate::model::{
    Baseline, Cluster, Edge, Post, Pulse, RankChange, RankComparison, SamplePost, Topic,
};
use crate::topics::{self, TopicDef};

/// Velocity at which its share of the score is maxed out.
const VELOCITY_CAP: f64 = 3.0;
/// Temporal velocity of a topic whose baseline had no mentions.
const EMERGING_VELOCITY: f64 = 2.0;
const SAMPLES_PER_TOPIC: usize = 3;
const MIN_CLUSTER_SIZE: usize = 3;

const SIGNIFICANT_RANK_CHANGE: i64 = 2;
const HIGH_VELOCITY: f64 = 1.5;
const HIGH_CENTRALITY: f64 = 0.3;
const MANY_AUTHORS: u32 = 5;

/// A topic's posts and authors, before scoring.
struct Mentions<'a> {
    topic: &'static TopicDef,
    posts: Vec<&'a Post>,
    authors: HashSet<&'a str>,
}

/// Finds the topics in `posts` and ranks them by pulse score.
///
/// Ties keep the order in which topics first appear.
pub fn compute(posts: &[Post], baseline: &Baseline) -> Pulse {
    let mut mentions: Vec<Mentions> = Vec::new();
    let mut index: HashMap<&str, usize> = HashMap::new();
    // Pairs of topics sharing a post, in first-seen order.
    let mut pairs: Vec<((usize, usize), u32)> = Vec::new();

    for post in posts {
        let mut in_post = Vec::new();
        for topic in topics::extract(&post.title, &post.content) {
            let i = *index.entry(topic.slug).or_insert_with(|| {
                mentions.push(Mentions {
                    topic,
                    posts: Vec::new(),
                    authors: HashSet::new(),
                });
                mentions.len() - 1
            });
            mentions[i].posts.push(post);
            mentions[i].authors.insert(&post.author);
            in_post.push(i);
        }
        for (n, &a) in in_post.iter().enumerate() {
            for &b in &in_post[n + 1..] {
                let pair = (a.min(b), a.max(b));
                match pairs.iter_mut().find(|(p, _)| *p == pair) {
                    Some((_, shared)) => *shared += 1,
                    None => pairs.push((pair, 1)),
                }
            }
        }
    }

    // Topics that share no posts stay out of the graph and score 0 on it.
    let mut graph = Graph::default();
    let mut node_of: HashMap<usize, usize> = HashMap::new();
    for &((a, b), _) in &pairs {
        let [a, b] = [a, b].map(|i| *node_of.entry(i).or_insert_with(|| graph.add_node()));
        graph.add_edge(a, b);
    }
    let eigenvector = graph.eigenvector();
    let betweenness = graph.betweenness();
    let pagerank = graph.pagerank();

    let max_authors = posts
        .iter()
        .map(|p| p.author.as_str())
        .collect::<HashSet<_>>()
        .len();
    let average_mentions = (posts.len() as f64 / mentions.len().max(1) as f64).max(1.0);

    let mut topics: Vec<Topic> = mentions
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let on_graph = |scores: &[f64]| node_of.get(&i).map_or(0.0, |&node| scores[node]);
            let mention_count = m.posts.len() as u32;
            let velocity = f64::from(mention_count) / average_mentions;
            let centrality = on_graph(&eigenvector);
            let mut by_score = m.posts.clone();
            by_score.sort_by_key(|p| Reverse(p.score));
            Topic {
                slug: m.topic.slug.into(),
                label: m.topic.label.into(),
                pulse_score: pulse_score(
                    velocity,
                    centrality,
                    on_graph(&betweenness),
                    on_graph(&pagerank),
                    m.authors.len() as f64 / max_authors as f64,
                ),
                velocity,
                temporal_velocity: baseline
                    .get(m.topic.slug)
                    .map(|&previous| temporal_velocity(mention_count, previous)),
                centrality,
                mention_count,
                unique_authors: m.authors.len() as u32,
                pulse_rank: 0,
                mention_rank: 0,
                sample_posts: by_score
                    .into_iter()
                    .take(SAMPLES_PER_TOPIC)
                    .map(SamplePost::from)
                    .collect(),
            }
        })
        .collect();

    let clusters = clusters(&graph, &node_of, &topics);
    let mut edges: Vec<Edge> = pairs
        .iter()
        .map(|&((a, b), shared_posts)| {
            let (a, b) = (&topics[a].slug, &topics[b].slug);
            Edge {
                source: a.min(b).clone(),
                target: a.max(b).clone(),
                shared_posts,
            }
        })
        .collect();
    edges.sort_by_key(|e| Reverse(e.shared_posts));

    topics.sort_by_key(|t| Reverse(t.mention_count));
    let by_mentions: HashMap<String, u32> =
        topics.iter().map(|t| t.slug.clone()).zip(1..).collect();
    topics.sort_by_key(|t| index[t.slug.as_str()]);
    topics.sort_by(|a, b| b.pulse_score.total_cmp(&a.pulse_score));
    for (topic, rank) in topics.iter_mut().zip(1..) {
        topic.pulse_rank = rank;
        topic.mention_rank = by_mentions[&topic.slug];
    }

    Pulse {
        topics,
        edges,
        clusters,
    }
}

/// Combines the five signals into a score from 0 to 1, rounded to 4 decimals.
///
/// Every input is clamped to its valid range. All are fractions of 1 except
/// `velocity`, which counts in full from 3 up.
pub fn pulse_score(
    velocity: f64,
    eigenvector: f64,
    betweenness: f64,
    pagerank: f64,
    author_share: f64,
) -> f64 {
    // NaN fails the comparison, so it counts as 0.
    let unit = |x: f64| if x > 0.0 { x.min(1.0) } else { 0.0 };
    let score = 0.25 * unit(velocity / VELOCITY_CAP)
        + 0.25 * unit(eigenvector)
        + 0.20 * unit(betweenness)
        + 0.15 * unit(pagerank)
        + 0.15 * unit(author_share);
    (score * 1e4).round() / 1e4
}

fn temporal_velocity(current: u32, previous: u32) -> f64 {
    if previous == 0 {
        EMERGING_VELOCITY
    } else {
        f64::from(current) / f64::from(previous)
    }
}

fn clusters(graph: &Graph, node_of: &HashMap<usize, usize>, topics: &[Topic]) -> Vec<Cluster> {
    let topic_of: HashMap<usize, &Topic> = node_of.iter().map(|(&t, &n)| (n, &topics[t])).collect();
    graph
        .components()
        .into_iter()
        .filter(|nodes| nodes.len() >= MIN_CLUSTER_SIZE)
        .map(|nodes| {
            let members = nodes.iter().map(|n| topic_of[n]);
            Cluster {
                velocity: members.clone().map(|t| t.velocity).sum::<f64>() / nodes.len() as f64,
                topics: members.map(|t| t.slug.clone()).collect(),
            }
        })
        .collect()
}

/// Compares the pulse ranking with ranking by mentions alone.
///
/// This tests the project's hypothesis: if the two always agree, the graph and
/// diversity signals add nothing.
pub fn compare_rankings(topics: &[Topic]) -> RankComparison {
    let ranking = |rank: fn(&Topic) -> u32| {
        let mut sorted: Vec<&Topic> = topics.iter().collect();
        sorted.sort_by_key(|t| rank(t));
        sorted
            .into_iter()
            .map(|t| t.slug.clone())
            .collect::<Vec<_>>()
    };
    let pulse_ranking = ranking(|t| t.pulse_rank);
    let mention_ranking = ranking(|t| t.mention_rank);
    RankComparison {
        differences: topics.iter().filter_map(rank_change).collect(),
        hypothesis_supported: pulse_ranking != mention_ranking,
        pulse_ranking,
        mention_ranking,
    }
}

fn rank_change(topic: &Topic) -> Option<RankChange> {
    let change = i64::from(topic.mention_rank) - i64::from(topic.pulse_rank);
    if change.abs() < SIGNIFICANT_RANK_CHANGE {
        return None;
    }
    let mut reasons = Vec::new();
    if topic.velocity > HIGH_VELOCITY {
        reasons.push(format!("high velocity ({:.1}x)", topic.velocity));
    }
    if topic.centrality > HIGH_CENTRALITY {
        reasons.push(format!("high centrality ({:.2})", topic.centrality));
    }
    if topic.unique_authors > MANY_AUTHORS {
        reasons.push(format!("diverse authors ({})", topic.unique_authors));
    }
    if reasons.is_empty() {
        reasons.push("combined signal effect".into());
    }
    Some(RankChange {
        topic: topic.slug.clone(),
        pulse_rank: topic.pulse_rank,
        mention_rank: topic.mention_rank,
        change,
        reasons,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn posts(titles: &[&str]) -> Vec<Post> {
        titles
            .iter()
            .enumerate()
            .map(|(i, title)| Post {
                id: i.to_string(),
                title: (*title).into(),
                author: format!("user{i}"),
                ..Post::default()
            })
            .collect()
    }

    #[test]
    fn weights_sum_to_one() {
        assert_eq!(pulse_score(3.0, 1.0, 1.0, 1.0, 1.0), 1.0);
        assert_eq!(pulse_score(0.0, 0.0, 0.0, 0.0, 0.0), 0.0);
    }

    #[test]
    fn each_signal_has_its_weight() {
        assert_eq!(pulse_score(3.0, 0.0, 0.0, 0.0, 0.0), 0.25);
        assert_eq!(pulse_score(0.0, 1.0, 0.0, 0.0, 0.0), 0.25);
        assert_eq!(pulse_score(0.0, 0.0, 1.0, 0.0, 0.0), 0.2);
        assert_eq!(pulse_score(0.0, 0.0, 0.0, 1.0, 0.0), 0.15);
        assert_eq!(pulse_score(0.0, 0.0, 0.0, 0.0, 1.0), 0.15);
    }

    #[test]
    fn score_clamps_bad_inputs() {
        assert_eq!(pulse_score(99.0, 9.0, 9.0, 9.0, 9.0), 1.0);
        assert_eq!(pulse_score(-1.0, -1.0, -1.0, -1.0, -1.0), 0.0);
        assert_eq!(pulse_score(f64::NAN, 0.0, 0.0, 0.0, 0.0), 0.0);
        assert_eq!(pulse_score(f64::INFINITY, 0.0, 0.0, 0.0, 0.0), 0.25);
    }

    #[test]
    fn no_posts_give_an_empty_pulse() {
        assert_eq!(compute(&[], &Baseline::new()), Pulse::default());
    }

    #[test]
    fn clusters_are_connected_topics_only() {
        let pulse = compute(
            &posts(&[
                "Rust and Python packaging",
                "Python on Kubernetes",
                "Startup lessons on GitHub",
            ]),
            &Baseline::new(),
        );
        // Startups and Open Source are connected, but too few to be a cluster.
        assert_eq!(pulse.clusters.len(), 1);
        let mut members = pulse.clusters[0].topics.clone();
        members.sort_unstable();
        assert_eq!(members, ["cloud", "python", "rust"]);
    }

    #[test]
    fn strongest_edges_come_first() {
        let pulse = compute(
            &posts(&[
                "Rust and Python packaging",
                "Python on Kubernetes",
                "Kubernetes in Python",
            ]),
            &Baseline::new(),
        );
        assert_eq!(pulse.edges[0].shared_posts, 2);
        assert_eq!(pulse.edges[0].source, "cloud");
        assert_eq!(pulse.edges[1].shared_posts, 1);
    }

    #[test]
    fn comparison_explains_large_rank_changes() {
        let topic = |slug: &str, pulse_rank, mention_rank, centrality| Topic {
            slug: slug.into(),
            label: slug.into(),
            pulse_score: 0.5,
            velocity: 1.0,
            temporal_velocity: None,
            centrality,
            mention_count: 1,
            unique_authors: 1,
            pulse_rank,
            mention_rank,
            sample_posts: vec![],
        };
        let comparison = compare_rankings(&[
            topic("a", 1, 3, 0.7),
            topic("b", 2, 2, 0.0),
            topic("c", 3, 1, 0.0),
        ]);
        assert!(comparison.hypothesis_supported);
        assert_eq!(comparison.pulse_ranking, ["a", "b", "c"]);
        assert_eq!(comparison.mention_ranking, ["c", "b", "a"]);
        assert_eq!(comparison.differences.len(), 2);
        assert_eq!(comparison.differences[0].change, 2);
        assert_eq!(
            comparison.differences[0].reasons,
            ["high centrality (0.70)"]
        );
        assert_eq!(comparison.differences[1].change, -2);
        assert_eq!(
            comparison.differences[1].reasons,
            ["combined signal effect"]
        );

        let same = compare_rankings(&[topic("a", 1, 1, 0.0)]);
        assert!(!same.hypothesis_supported);
        assert!(same.differences.is_empty());
    }
}
