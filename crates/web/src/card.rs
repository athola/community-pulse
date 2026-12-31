//! Card with a topic's metrics and example posts.

use community_pulse::{Edge, Topic};
use jiff::Timestamp;
use leptos::prelude::*;

const SHOWN_POSTS: usize = 2;
/// Changes smaller than this count as no change.
const STABLE_PERCENT: f64 = 5.0;

/// Labels of the topics that share posts with `slug`, and how many posts.
pub fn linked(slug: &str, topics: &[Topic], edges: &[Edge]) -> Vec<(String, u32)> {
    let label = |slug: &str| Some(topics.iter().find(|t| t.slug == slug)?.label.clone());
    edges
        .iter()
        .filter_map(|edge| {
            let other = match slug {
                _ if edge.source == slug => &edge.target,
                _ if edge.target == slug => &edge.source,
                _ => return None,
            };
            Some((label(other)?, edge.shared_posts))
        })
        .collect()
}

#[component]
pub fn TopicCard(
    topic: Topic,
    /// From [`linked`].
    links: Vec<(String, u32)>,
    /// Time of the counts that the trend is measured against.
    since: Option<Timestamp>,
) -> impl IntoView {
    // With the date, because this can be a day or two ago.
    let since = since.map_or("Trend".into(), |at| {
        format!("Since {} UTC", at.strftime("%-d %b, %H:%M"))
    });
    let (ratio, ratio_class) = change(topic.mention_ratio);
    let (trend, trend_class) = describe_trend(topic.trend, topic.earlier_mentions);
    let people = count(topic.unique_authors.into(), "person", "people");
    let links: Vec<_> = links
        .iter()
        .map(|(label, posts)| format!("{label} ({posts})"))
        .collect();

    view! {
        <article class="card">
            <h2>{topic.label}</h2>
            <p class="muted">{people} " posting"</p>
            <dl>
                <div>
                    <dt>"Pulse"</dt>
                    <dd class="score">{percent(topic.pulse_score)}</dd>
                </div>
                <div>
                    <dt>{since}</dt>
                    <dd class=trend_class>{trend}</dd>
                </div>
                <div>
                    <dt>"vs. average topic"</dt>
                    <dd class=ratio_class>{ratio}</dd>
                </div>
            </dl>
            {(!links.is_empty())
                .then(|| view! { <p class="muted">"Shares posts with " {links.join(", ")}</p> })}
            <ul>
                {topic
                    .sample_posts
                    .into_iter()
                    .take(SHOWN_POSTS)
                    .map(|post| {
                        view! {
                            <li>
                                <a id=format!("post-{}-{}", topic.slug, post.id) href=post.url target="_blank" rel="noopener">
                                    <span>{post.title}</span>
                                    <small>
                                        {format!(
                                            "{}, {}",
                                            count(post.score, "point", "points"),
                                            count(post.comment_count.into(), "comment", "comments"),
                                        )}
                                    </small>
                                </a>
                            </li>
                        }
                    })
                    .collect_view()}
            </ul>
        </article>
    }
}

fn count(n: i64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn percent(fraction: f64) -> String {
    format!("{:.0}", fraction * 100.0)
}

/// Text and CSS class for a ratio where 1 means no change.
fn change(ratio: f64) -> (String, &'static str) {
    let difference = (ratio - 1.0) * 100.0;
    if difference.abs() < STABLE_PERCENT {
        ("Same".into(), "flat")
    } else if difference > 0.0 {
        (format!("▲ {difference:.0}%"), "up")
    } else {
        (format!("▼ {:.0}%", -difference), "down")
    }
}

fn describe_trend(trend: Option<f64>, earlier_mentions: Option<u32>) -> (String, &'static str) {
    match (trend, earlier_mentions) {
        // Its trend is 2, but it did not double.
        (Some(_), Some(0)) => ("New".into(), "up"),
        (Some(trend), _) => change(trend),
        (None, _) => ("No history yet".into(), "flat"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use community_pulse::{Baseline, Post, compute};

    #[test]
    fn counts_in_words() {
        assert_eq!(count(1, "point", "points"), "1 point");
        assert_eq!(count(0, "point", "points"), "0 points");
        assert_eq!(count(-1, "point", "points"), "-1 points");
    }

    #[test]
    fn finds_links_in_both_directions() {
        let posts = ["Rust and Python", "Python and Rust", "Python on AWS"];
        let posts = posts.map(|title| Post {
            title: title.into(),
            ..Post::default()
        });
        let pulse = compute(&posts, &Baseline::new());
        let linked = |slug| linked(slug, &pulse.topics, &pulse.edges);
        assert_eq!(linked("rust"), [("Python".into(), 2)]);
        assert_eq!(linked("python").len(), 2);
        assert!(linked("golang").is_empty());
    }

    #[test]
    fn describes_changes() {
        assert_eq!(change(1.5), ("▲ 50%".into(), "up"));
        assert_eq!(change(0.25), ("▼ 75%".into(), "down"));
        assert_eq!(change(1.04), ("Same".into(), "flat"));
        assert_eq!(change(0.96), ("Same".into(), "flat"));
        assert_eq!(percent(0.5684), "57");
        assert_eq!(describe_trend(Some(2.0), Some(0)), ("New".into(), "up"));
        assert_eq!(describe_trend(Some(2.0), Some(3)).0, "▲ 100%");
        assert_eq!(describe_trend(None, None).0, "No history yet");
    }
}
