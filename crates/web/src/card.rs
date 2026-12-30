//! Card with a topic's metrics and example posts.

use community_pulse::Topic;
use jiff::Timestamp;
use leptos::prelude::*;

const SHOWN_POSTS: usize = 2;
/// Changes smaller than this count as no change.
const STABLE_PERCENT: f64 = 5.0;

#[component]
pub fn TopicCard(
    topic: Topic,
    /// Time of the counts that the trend is measured against.
    since: Option<Timestamp>,
) -> impl IntoView {
    // With the date, because this can be a day or two ago.
    let since = since.map_or("trend".into(), |at| {
        format!("since {} UTC", at.strftime("%-d %b, %H:%M"))
    });
    let (popularity, popularity_class) = change(topic.velocity);
    let (trend, trend_class) = topic
        .temporal_velocity
        .map_or(("No history yet".into(), "flat"), change);
    let people = match topic.unique_authors {
        1 => "1 person posting".to_string(),
        n => format!("{n} people posting"),
    };

    view! {
        <article class="card">
            <h2>{topic.label}</h2>
            <p class="muted">{people}</p>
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
                    <dd class=popularity_class>{popularity}</dd>
                </div>
            </dl>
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
                                            "{} points, {} comments",
                                            post.score,
                                            post.comment_count,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_changes() {
        assert_eq!(change(1.5), ("▲ 50%".into(), "up"));
        assert_eq!(change(0.25), ("▼ 75%".into(), "down"));
        assert_eq!(change(1.04), ("Same".into(), "flat"));
        assert_eq!(change(0.96), ("Same".into(), "flat"));
        assert_eq!(percent(0.5684), "57");
    }
}
