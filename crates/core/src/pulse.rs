//! Scoring and ranking.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use crate::graph::Graph;
use crate::model::{
    Baseline, Cluster, Edge, Post, Pulse, RankChange, RankComparison, SamplePost, Topic,
};
use crate::topics::{TopicDef, Topics};

/// Mention ratio at which its share of the score is maxed out.
const MENTION_RATIO_CAP: f64 = 3.0;
/// Trend of a topic whose baseline had no mentions.
const EMERGING_TREND: f64 = 2.0;
const SAMPLES_PER_TOPIC: usize = 3;
const MIN_CLUSTER_SIZE: usize = 3;

const SIGNIFICANT_RANK_CHANGE: i64 = 2;
const HIGH_MENTION_RATIO: f64 = 1.5;
const HIGH_CENTRALITY: f64 = 0.3;
const MANY_AUTHORS: u32 = 5;

/// A topic's posts and authors, before scoring.
struct Mentions<'a> {
    topic: &'a TopicDef,
    posts: Vec<&'a Post>,
    authors: HashSet<&'a str>,
}

pub(crate) fn compute(topics: &Topics, posts: &[Post], baseline: &Baseline) -> Pulse {
    let mut mentions: Vec<Mentions> = Vec::new();
    let mut index: HashMap<&str, usize> = HashMap::new();
    // Pairs of topics sharing a post, in first-seen order.
    let mut pairs: Vec<((usize, usize), u32)> = Vec::new();

    for post in posts {
        let mut in_post = Vec::new();
        for topic in topics.extract(&post.title, &post.content) {
            let i = *index.entry(&topic.slug).or_insert_with(|| {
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
    let all_mentions: usize = mentions.iter().map(|m| m.posts.len()).sum();
    let average_mentions = all_mentions as f64 / mentions.len() as f64;

    let mut topics: Vec<Topic> = mentions
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let on_graph = |scores: &[f64]| node_of.get(&i).map_or(0.0, |&node| scores[node]);
            let mention_count = m.posts.len() as u32;
            let mention_ratio = f64::from(mention_count) / average_mentions;
            let centrality = on_graph(&eigenvector);
            let mut by_score = m.posts.clone();
            by_score.sort_by_key(|p| Reverse(p.score));
            Topic {
                slug: m.topic.slug.clone(),
                label: m.topic.label.clone(),
                pulse_score: pulse_score(
                    mention_ratio,
                    centrality,
                    on_graph(&betweenness),
                    on_graph(&pagerank),
                    m.authors.len() as f64 / max_authors as f64,
                ),
                mention_ratio,
                // A baseline lists only the topics it saw, so a missing one had 0.
                trend: (!baseline.is_empty()).then(|| {
                    let previous = baseline.get(&m.topic.slug).copied().unwrap_or(0);
                    trend(mention_count, previous)
                }),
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

    let mut by_mentions: Vec<usize> = (0..topics.len()).collect();
    by_mentions.sort_by_key(|&i| Reverse(topics[i].mention_count));
    for (i, rank) in by_mentions.into_iter().zip(1..) {
        topics[i].mention_rank = rank;
    }
    topics.sort_by(|a, b| b.pulse_score.total_cmp(&a.pulse_score));
    for (topic, rank) in topics.iter_mut().zip(1..) {
        topic.pulse_rank = rank;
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
/// `mention_ratio`, which counts in full from 3 up.
fn pulse_score(
    mention_ratio: f64,
    eigenvector: f64,
    betweenness: f64,
    pagerank: f64,
    author_share: f64,
) -> f64 {
    // NaN fails the comparison, so it counts as 0.
    let unit = |x: f64| if x > 0.0 { x.min(1.0) } else { 0.0 };
    let score = 0.25 * unit(mention_ratio / MENTION_RATIO_CAP)
        + 0.25 * unit(eigenvector)
        + 0.20 * unit(betweenness)
        + 0.15 * unit(pagerank)
        + 0.15 * unit(author_share);
    (score * 1e4).round() / 1e4
}

fn trend(current: u32, previous: u32) -> f64 {
    if previous == 0 {
        EMERGING_TREND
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
                mention_ratio: members.clone().map(|t| t.mention_ratio).sum::<f64>()
                    / nodes.len() as f64,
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
    // Strong signals explain a gain. They never explain a loss.
    let gained = change > 0;
    if gained && topic.mention_ratio > HIGH_MENTION_RATIO {
        reasons.push(format!("high mention ratio ({:.1}x)", topic.mention_ratio));
    }
    if gained && topic.centrality > HIGH_CENTRALITY {
        reasons.push(format!("high centrality ({:.2})", topic.centrality));
    }
    if gained && topic.unique_authors > MANY_AUTHORS {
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

    fn compute(posts: &[Post], baseline: &Baseline) -> Pulse {
        Topics::default().compute(posts, baseline)
    }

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
    fn a_topic_missing_from_the_baseline_is_emerging() {
        let trend = |baseline: &Baseline| {
            compute(&posts(&["Rust news", "Rust again"]), baseline).topics[0].trend
        };
        assert_eq!(trend(&Baseline::new()), None);
        assert_eq!(trend(&Baseline::from([("python".into(), 4)])), Some(2.0));
        assert_eq!(trend(&Baseline::from([("rust".into(), 0)])), Some(2.0));
        assert_eq!(trend(&Baseline::from([("rust".into(), 4)])), Some(0.5));
    }

    #[test]
    fn separate_groups_do_not_erase_centrality() {
        let pulse = compute(
            &posts(&[
                "Rust and Python",
                "Python on Kubernetes",
                "Kubernetes security",
                "Startup on GitHub",
                "GitHub and Postgres",
            ]),
            &Baseline::new(),
        );
        let centrality = |slug| {
            pulse
                .topics
                .iter()
                .find(|t| t.slug == slug)
                .unwrap()
                .centrality
        };
        assert!((centrality("python") - 0.6015).abs() < 1e-3);
        assert!((centrality("rust") - 0.3717).abs() < 1e-3);
        assert!(centrality("open-source") < 1e-3);
    }

    #[test]
    fn mention_ratio_compares_with_the_average_topic() {
        let mut titles = vec!["Gardening notes"; 80];
        titles.extend(["Rust news", "Rust news", "Rust news", "Python news"]);
        let pulse = compute(&posts(&titles), &Baseline::new());
        let ratios: Vec<_> = pulse.topics.iter().map(|t| t.mention_ratio).collect();
        assert_eq!(ratios, [1.5, 0.5]);
    }

    #[test]
    fn cluster_mention_ratio_is_the_mean_of_its_topics() {
        let pulse = compute(
            &posts(&["Rust and Python", "Python on Kubernetes", "Python"]),
            &Baseline::new(),
        );
        // Every topic is a member, so the mean is 1 by definition.
        assert!((pulse.clusters[0].mention_ratio - 1.0).abs() < 1e-9);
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
            mention_ratio: 1.0,
            trend: None,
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

        // All strengths are given, each only above its threshold.
        let mut strong = topic("a", 1, 3, 0.7);
        strong.mention_ratio = 2.5;
        strong.unique_authors = MANY_AUTHORS + 1;
        let mut at_threshold = topic("b", 1, 3, HIGH_CENTRALITY);
        at_threshold.mention_ratio = HIGH_MENTION_RATIO;
        at_threshold.unique_authors = MANY_AUTHORS;
        let comparison = compare_rankings(&[strong, at_threshold]);
        assert_eq!(
            comparison.differences[0].reasons,
            [
                "high mention ratio (2.5x)".to_string(),
                "high centrality (0.70)".to_string(),
                format!("diverse authors ({})", MANY_AUTHORS + 1),
            ]
        );
        assert_eq!(
            comparison.differences[1].reasons,
            ["combined signal effect"]
        );

        // A strength must not be given as the reason for losing places.
        let loser = compare_rankings(&[topic("a", 3, 1, 0.7)]);
        assert_eq!(loser.differences[0].reasons, ["combined signal effect"]);

        let same = compare_rankings(&[topic("a", 1, 1, 0.0)]);
        assert!(!same.hypothesis_supported);
        assert!(same.differences.is_empty());
    }
}
