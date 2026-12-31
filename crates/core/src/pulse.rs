//! Scoring and ranking.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use crate::graph::Graph;
use crate::model::{
    Baseline, Cluster, Edge, Post, Pulse, RankChange, RankComparison, Reason, SamplePost, Topic,
};
use crate::topics::{TopicDef, Topics};

/// Mention ratio at which its share of the score is maxed out.
const MENTION_RATIO_CAP: f64 = 3.0;
/// Trend of a topic that had no mentions before.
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

/// Two topics, by position in the list of mentions, and how many posts they share.
type Pair = ((usize, usize), u32);

pub(crate) fn compute(topics: &Topics, posts: &[Post], earlier: &Baseline) -> Pulse {
    let (mentions, pairs) = find_mentions(topics, posts);
    let mut baseline: Baseline = topics.slugs().map(|slug| (slug.into(), 0)).collect();
    for m in &mentions {
        baseline.insert(m.topic.slug.clone(), m.posts.len() as u32);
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

    let all_authors: HashSet<_> = posts.iter().map(|p| p.author.as_str()).collect();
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
            let earlier_mentions = earlier.get(&m.topic.slug).copied();
            Topic {
                slug: m.topic.slug.clone(),
                label: m.topic.label.clone(),
                pulse_score: pulse_score(
                    mention_ratio,
                    centrality,
                    on_graph(&betweenness),
                    on_graph(&pagerank),
                    m.authors.len() as f64 / all_authors.len() as f64,
                ),
                mention_ratio,
                trend: earlier_mentions.map(|earlier| trend(mention_count, earlier)),
                earlier_mentions,
                centrality,
                mention_count,
                unique_authors: m.authors.len() as u32,
                pulse_rank: 0,
                mention_rank: 0,
                sample_posts: samples(&m.posts),
            }
        })
        .collect();

    let edges = edges(&pairs, &topics);
    let clusters = clusters(&graph, &node_of, &topics);
    rank(&mut topics);
    Pulse {
        topics,
        edges,
        clusters,
        baseline,
    }
}

/// The topics found, and the pairs that share posts, both in first-seen order.
fn find_mentions<'a>(topics: &'a Topics, posts: &'a [Post]) -> (Vec<Mentions<'a>>, Vec<Pair>) {
    let mut mentions: Vec<Mentions> = Vec::new();
    let mut index: HashMap<&str, usize> = HashMap::new();
    let mut pairs: Vec<Pair> = Vec::new();
    let mut pair_index: HashMap<(usize, usize), usize> = HashMap::new();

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
                let i = *pair_index.entry(pair).or_insert_with(|| {
                    pairs.push((pair, 0));
                    pairs.len() - 1
                });
                pairs[i].1 += 1;
            }
        }
    }
    (mentions, pairs)
}

fn samples(posts: &[&Post]) -> Vec<SamplePost> {
    let mut by_score = posts.to_vec();
    by_score.sort_by_key(|p| Reverse(p.score));
    by_score
        .into_iter()
        .take(SAMPLES_PER_TOPIC)
        .map(|post| SamplePost {
            id: post.id.clone(),
            title: post.title.clone(),
            url: post.url.clone(),
            score: post.score,
            comment_count: post.comment_count,
        })
        .collect()
}

fn edges(pairs: &[Pair], topics: &[Topic]) -> Vec<Edge> {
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
    edges
}

/// Sorts by pulse score and sets both ranks.
fn rank(topics: &mut [Topic]) {
    topics.sort_by(|a, b| b.pulse_score.total_cmp(&a.pulse_score));
    for (topic, rank) in topics.iter_mut().zip(1..) {
        topic.pulse_rank = rank;
    }
    // After the sort above, so that equal counts do not make the rankings differ.
    let mut by_mentions: Vec<&mut Topic> = topics.iter_mut().collect();
    by_mentions.sort_by_key(|t| Reverse(t.mention_count));
    for (topic, rank) in by_mentions.into_iter().zip(1..) {
        topic.mention_rank = rank;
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

fn trend(current: u32, earlier: u32) -> f64 {
    if earlier == 0 {
        EMERGING_TREND
    } else {
        f64::from(current) / f64::from(earlier)
    }
}

fn clusters(graph: &Graph, node_of: &HashMap<usize, usize>, topics: &[Topic]) -> Vec<Cluster> {
    let topic_of: HashMap<usize, &Topic> = node_of.iter().map(|(&t, &n)| (n, &topics[t])).collect();
    graph
        .components()
        .into_iter()
        .filter(|nodes| nodes.len() >= MIN_CLUSTER_SIZE)
        .map(|nodes| Cluster {
            topics: nodes.iter().map(|n| topic_of[n].slug.clone()).collect(),
        })
        .collect()
}

/// Compares the pulse ranking with ranking by mentions alone.
///
/// If the two always agree, the graph and diversity signals add nothing.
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
        rankings_differ: pulse_ranking != mention_ranking,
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
        reasons.push(Reason::HighMentionRatio);
    }
    if gained && topic.centrality > HIGH_CENTRALITY {
        reasons.push(Reason::HighCentrality);
    }
    if gained && topic.unique_authors > MANY_AUTHORS {
        reasons.push(Reason::ManyAuthors);
    }
    if reasons.is_empty() {
        reasons.push(Reason::CombinedSignals);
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
    fn scores_have_four_decimals() {
        // 0.25 / 3 = 0.08333... and 0.25 * 2 / 3 = 0.16666...
        assert_eq!(pulse_score(1.0, 0.0, 0.0, 0.0, 0.0), 0.0833);
        assert_eq!(pulse_score(2.0, 0.0, 0.0, 0.0, 0.0), 0.1667);
    }

    #[test]
    fn no_posts_give_an_empty_pulse() {
        let pulse = compute(&[], &Baseline::new());
        assert!(pulse.topics.is_empty() && pulse.edges.is_empty() && pulse.clusters.is_empty());
        // Nobody mentioned them, which is worth knowing next time.
        assert_eq!(pulse.baseline.len(), 10);
        assert!(pulse.baseline.values().all(|&count| count == 0));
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
    fn trends_need_an_earlier_count() {
        let trend = |baseline: &Baseline| {
            let topic = compute(&posts(&["Rust news", "Rust again"]), baseline).topics[0].clone();
            (topic.earlier_mentions, topic.trend)
        };
        // Not looked for before, so nothing is known.
        assert_eq!(trend(&Baseline::new()), (None, None));
        assert_eq!(trend(&Baseline::from([("python".into(), 4)])), (None, None));
        let rust = |count| trend(&Baseline::from([("rust".into(), count)]));
        assert_eq!(rust(0), (Some(0), Some(2.0)));
        assert_eq!(rust(4), (Some(4), Some(0.5)));
    }

    #[test]
    fn the_next_baseline_lists_every_topic() {
        let first = compute(&posts(&["Rust news", "Rust again"]), &Baseline::new());
        assert_eq!((first.baseline["rust"], first.baseline["python"]), (2, 0));
        let second = compute(&posts(&["Rust and Python"]), &first.baseline);
        let trends: Baseline = second
            .topics
            .iter()
            .map(|t| (t.slug.clone(), (t.trend.unwrap() * 10.0) as u32))
            .collect();
        assert_eq!((trends["rust"], trends["python"]), (5, 20));
    }

    #[test]
    fn equal_counts_do_not_make_the_rankings_differ() {
        // In any order: Python and Security come first here, but score less.
        let mut posts = posts(&["Python tips", "Security news", "Rust and Postgres"]);
        for _ in 0..3 {
            posts.rotate_left(1);
            let comparison = compare_rankings(&compute(&posts, &Baseline::new()).topics);
            assert!(!comparison.rankings_differ, "{comparison:?}");
            assert_eq!(comparison.pulse_ranking, comparison.mention_ranking);
        }
    }

    #[test]
    fn equal_scores_keep_the_order_of_appearance() {
        let slugs = |titles: &[&str]| {
            let topics = compute(&posts(titles), &Baseline::new()).topics;
            topics.into_iter().map(|t| t.slug).collect::<Vec<_>>()
        };
        assert_eq!(
            slugs(&["Python", "Security", "Rust"]),
            ["python", "security", "rust"]
        );
        assert_eq!(
            slugs(&["Rust", "Security", "Python"]),
            ["rust", "security", "python"]
        );
    }

    #[test]
    fn samples_are_the_best_posts_in_full() {
        let mut posts = posts(&["Rust 0", "Rust 1", "Rust 2", "Rust 3"]);
        for (post, score) in posts.iter_mut().zip([5, 9, 7, 6]) {
            post.score = score;
            post.url = format!("https://example.com/{}", post.id);
            post.comment_count = 40 + score as u32;
        }
        let samples = &compute(&posts, &Baseline::new()).topics[0].sample_posts;
        assert_eq!(
            samples.iter().map(|p| p.score).collect::<Vec<_>>(),
            [9, 7, 6]
        );
        let best = SamplePost {
            id: "1".into(),
            title: "Rust 1".into(),
            url: "https://example.com/1".into(),
            score: 9,
            comment_count: 49,
        };
        assert_eq!(samples[0], best);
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
        // Of a chain of 4. The smaller group fades to nothing.
        assert!((centrality("python") - 0.601_501).abs() < 1e-5);
        assert!((centrality("rust") - 0.371_748).abs() < 1e-5);
        assert!(centrality("open-source") < 1e-4);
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

    fn topic(slug: &str, pulse_rank: u32, mention_rank: u32) -> Topic {
        Topic {
            slug: slug.into(),
            label: slug.to_uppercase(),
            pulse_score: 0.5,
            mention_ratio: 1.0,
            trend: None,
            earlier_mentions: None,
            centrality: 0.0,
            mention_count: 1,
            unique_authors: 1,
            pulse_rank,
            mention_rank,
            sample_posts: vec![],
        }
    }

    #[test]
    fn comparison_lists_changes_of_two_places_or_more() {
        let topics = [
            topic("a", 1, 3),
            topic("b", 2, 1),
            topic("c", 3, 5),
            topic("d", 5, 3),
        ];
        let comparison = compare_rankings(&topics);
        assert!(comparison.rankings_differ);
        assert_eq!(comparison.pulse_ranking, ["a", "b", "c", "d"]);
        assert_eq!(comparison.mention_ranking, ["b", "a", "d", "c"]);
        let changes: Vec<_> = comparison
            .differences
            .iter()
            .map(|d| (d.topic.as_str(), d.pulse_rank, d.mention_rank, d.change))
            .collect();
        assert_eq!(changes, [("a", 1, 3, 2), ("c", 3, 5, 2), ("d", 5, 3, -2)]);

        // One place is a difference, but not one worth listing.
        let close = compare_rankings(&[topic("a", 1, 2), topic("b", 2, 1)]);
        assert!(close.rankings_differ && close.differences.is_empty());
        let same = compare_rankings(&[topic("a", 1, 1)]);
        assert!(!same.rankings_differ && same.differences.is_empty());
    }

    #[test]
    fn comparison_gives_every_strength_as_a_reason() {
        let with = |mention_ratio, centrality, unique_authors, pulse_rank, mention_rank| {
            let topic = Topic {
                mention_ratio,
                centrality,
                unique_authors,
                ..topic("a", pulse_rank, mention_rank)
            };
            compare_rankings(&[topic]).differences.remove(0).reasons
        };
        assert_eq!(
            with(1.6, 0.31, 6, 1, 3),
            [
                Reason::HighMentionRatio,
                Reason::HighCentrality,
                Reason::ManyAuthors
            ]
        );
        // Each only above its limit, and never for losing places.
        assert_eq!(with(1.5, 0.3, 5, 1, 3), [Reason::CombinedSignals]);
        assert_eq!(with(1.6, 0.31, 6, 3, 1), [Reason::CombinedSignals]);
    }
}
