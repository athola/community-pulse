//! Co-occurrence graph drawn as SVG.

use std::collections::HashMap;
use std::f64::consts::TAU;

use community_pulse::{Edge, Topic};
use jiff::Timestamp;
use leptos::prelude::*;

use crate::card::TopicCard;
use crate::layout::layout;

const PHONE_SIZE: (f64, f64) = (360.0, 440.0);
const WIDE_SIZE: (f64, f64) = (960.0, 540.0);
const MARGIN: f64 = 48.0;
/// Nodes accept taps this far from their centre, for a 44 px target on phones.
const TAP_RADIUS: f64 = 23.0;
/// Half the width of a wide letter at the size in `style.css`.
const HALF_LETTER: f64 = 3.7;
const HIGH_CENTRALITY: f64 = 0.5;

const ABOVE_AVERAGE: f64 = 1.3;
const FAR_ABOVE_AVERAGE: f64 = 1.8;

#[component]
pub fn TopicGraph(
    topics: Vec<Topic>,
    edges: Vec<Edge>,
    since: Option<Timestamp>,
    phone: RwSignal<bool>,
    /// Slug of the open topic. The caller owns it so it outlives a refresh.
    selected: RwSignal<Option<String>>,
) -> impl IntoView {
    let index: HashMap<&str, usize> = topics
        .iter()
        .enumerate()
        .map(|(i, t)| (t.slug.as_str(), i))
        .collect();
    let links: Vec<(usize, usize, u32)> = edges
        .iter()
        .filter_map(|e| {
            let source = *index.get(e.source.as_str())?;
            let target = *index.get(e.target.as_str())?;
            Some((source, target, e.shared_posts))
        })
        .collect();
    let topics = StoredValue::new(topics);

    let drawing = move || {
        let size = if phone.get() { PHONE_SIZE } else { WIDE_SIZE };
        let topics = topics.get_value();
        let pairs: Vec<_> = links.iter().map(|&(a, b, _)| (a, b)).collect();
        let at = layout(topics.len(), &pairs, size, MARGIN);

        let lines = links
            .iter()
            .map(|&(a, b, weight)| {
                view! {
                    <line
                        x1=at[a].0
                        y1=at[a].1
                        x2=at[b].0
                        y2=at[b].1
                        stroke-width=f64::from(weight.min(8)).mul_add(0.75, 0.75)
                    />
                }
            })
            .collect_view();
        let nodes = topics
            .into_iter()
            .zip(at)
            .map(|(topic, (x, y))| {
                let radius = 10.0 + 14.0 * topic.pulse_score;
                let label = topic.label.clone();
                let label_x = label_shift(x, &label, size.0);
                let id = format!("topic-{}", topic.slug);
                let slug = StoredValue::new(topic.slug);
                let is_selected =
                    move || slug.with_value(|slug| selected.get().as_ref() == Some(slug));
                let toggle = move || {
                    let next = (!untrack(is_selected)).then(|| slug.get_value());
                    selected.set(next);
                };
                view! {
                    <g
                        id=id
                        class=format!("node {}", heat(topic.pulse_score))
                        transform=format!("translate({x:.1} {y:.1})")
                        role="button"
                        tabindex="0"
                        aria-label=label
                        aria-pressed=move || is_selected().to_string()
                        on:click=move |_| toggle()
                        on:keydown=move |event| {
                            if matches!(event.key().as_str(), "Enter" | " ") {
                                event.prevent_default();
                                toggle();
                            }
                        }
                    >
                        <circle class="tap" r=TAP_RADIUS.max(radius) />
                        {(topic.centrality > HIGH_CENTRALITY)
                            .then(|| view! { <circle class="ring" r=radius + 5.0 /> })}
                        <path d=shape(topic.mention_ratio, radius) />
                        <text x=label_x y=radius + 18.0>{topic.label}</text>
                    </g>
                }
            })
            .collect_view();
        view! {
            <svg viewBox=format!("0 0 {} {}", size.0, size.1) role="group" aria-label="Topic graph">
                <g class="links">{lines}</g>
                {nodes}
            </svg>
        }
    };

    let selected_topic = move || {
        let slug = selected.get()?;
        topics.with_value(|all| all.iter().find(|t| t.slug == slug).cloned())
    };

    view! {
        <section class="graph">
            {drawing}
            {move || match selected_topic() {
                Some(topic) => view! { <TopicCard topic since /> }.into_any(),
                None => {
                    view! {
                        <p class="muted hint">
                            "Select a topic for details. Lines join topics that share posts."
                        </p>
                    }
                        .into_any()
                }
            }}
        </section>
    }
}

/// How far to move a label centred on `x` so that it stays within `width`.
fn label_shift(x: f64, label: &str, width: f64) -> f64 {
    let half = (label.chars().count() as f64 * HALF_LETTER).min(width / 2.0);
    x.clamp(half, width - half) - x
}

/// Kept apart from the graph, so that a refresh does not close it.
#[component]
pub fn Legend() -> impl IntoView {
    let symbol = |class: &'static str, mention_ratio: f64, text: &'static str| {
        view! {
            <li>
                <svg viewBox="-10 -10 20 20" class=format!("node {class}") aria-hidden="true">
                    <path d=shape(mention_ratio, 8.0) />
                </svg>
                {text}
            </li>
        }
    };
    view! {
        <details class="legend">
            <summary>"Legend"</summary>
            <h3>"Color: pulse score"</h3>
            <ul>
                {symbol("low", 1.0, "Below 30")} {symbol("medium", 1.0, "30 to 50")}
                {symbol("high", 1.0, "50 to 75")} {symbol("hot", 1.0, "75 and up")}
            </ul>
            <h3>"Shape: mentions vs. average topic"</h3>
            <ul>
                {symbol("plain", 1.0, "Up to 1.3x")} {symbol("plain", 1.5, "Over 1.3x")}
                {symbol("plain", 2.0, "Over 1.8x")}
            </ul>
            <h3>"Dashed ring"</h3>
            <p>"Well connected to other important topics"</p>
        </details>
    }
}

fn heat(pulse_score: f64) -> &'static str {
    match pulse_score {
        s if s < 0.3 => "low",
        s if s < 0.5 => "medium",
        s if s < 0.75 => "high",
        _ => "hot",
    }
}

/// SVG path for a node: a circle, or a diamond or hexagon if it has many mentions.
fn shape(mention_ratio: f64, radius: f64) -> String {
    let sides = match mention_ratio {
        v if v > FAR_ABOVE_AVERAGE => 6,
        v if v > ABOVE_AVERAGE => 4,
        _ => {
            return format!(
                "M{r} 0A{r} {r} 0 1 1 -{r} 0A{r} {r} 0 1 1 {r} 0Z",
                r = radius
            );
        }
    };
    let corners: Vec<String> = (0..sides)
        .map(|i| {
            let (sin, cos) = (f64::from(i) / f64::from(sides) * TAU).sin_cos();
            format!("{:.2} {:.2}", radius * sin, -radius * cos)
        })
        .collect();
    format!("M{}Z", corners.join("L"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heat_follows_score_bands() {
        let bands = [0.0, 0.3, 0.5, 0.75].map(heat);
        assert_eq!(bands, ["low", "medium", "high", "hot"]);
    }

    #[test]
    fn long_labels_move_away_from_the_edges() {
        let label = "Cloud / Infrastructure";
        let shift = |x| label_shift(x, label, 360.0);
        assert_eq!(shift(180.0), 0.0);
        assert!((shift(48.0) - 33.4).abs() < 0.1);
        assert!((shift(312.0) + 33.4).abs() < 0.1);
        assert_eq!(label_shift(48.0, "Rust", 360.0), 0.0);
        // A label wider than the drawing is centred.
        assert_eq!(label_shift(10.0, label, 40.0), 10.0);
    }

    #[test]
    fn topics_with_many_mentions_get_corners() {
        assert!(shape(1.0, 8.0).contains('A'));
        assert_eq!(shape(1.5, 8.0).matches('L').count(), 3);
        assert_eq!(shape(2.0, 8.0).matches('L').count(), 5);
        // The legend says "over", so the limit itself does not count.
        assert_eq!(shape(ABOVE_AVERAGE, 8.0), shape(1.0, 8.0));
        assert_eq!(shape(FAR_ABOVE_AVERAGE, 8.0), shape(1.5, 8.0));
    }

    #[test]
    fn corners_lie_around_the_centre_from_the_top() {
        let path = shape(1.5, 8.0).replace("-0.00", "0.00");
        assert_eq!(path, "M0.00 -8.00L8.00 0.00L0.00 8.00L-8.00 0.00Z");
    }
}
