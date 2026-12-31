//! Co-occurrence graph drawn as SVG.

use std::collections::HashMap;
use std::f64::consts::TAU;

use community_pulse::{Edge, Topic};
use jiff::Timestamp;
use leptos::prelude::*;

use crate::card::{TopicCard, linked};
use crate::layout::{MIN_GAP, layout};

const PHONE_SIZE: (f64, f64) = (360.0, 440.0);
const WIDE_SIZE: (f64, f64) = (960.0, 540.0);
/// Nodes accept taps this far from their centre. More would overlap.
const TAP_RADIUS: f64 = MIN_GAP / 2.0;
/// Half the average width of a letter at the size in `style.css`.
const HALF_LETTER: f64 = 3.7;
/// Topics with a higher centrality get a ring.
const RING_CENTRALITY: f64 = 0.5;

/// Pulse scores at which the color changes.
const MEDIUM: f64 = 0.3;
const HIGH: f64 = 0.5;
const HOT: f64 = 0.75;

/// Mention ratios above which the shape changes.
const DIAMOND: f64 = 1.3;
const HEXAGON: f64 = 1.8;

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
    let edges = StoredValue::new(edges);
    let linked = move |slug: &str| {
        topics.with_value(|topics| edges.with_value(|edges| linked(slug, topics, edges)))
    };

    let drawing = move || {
        let size = if phone.get() { PHONE_SIZE } else { WIDE_SIZE };
        let topics = topics.get_value();
        let pairs: Vec<_> = links.iter().map(|&(a, b, _)| (a, b)).collect();
        let at = layout(topics.len(), &pairs, size);

        let lines = links
            .iter()
            .map(|&(a, b, weight)| {
                view! {
                    <line
                        x1=at[a].0
                        y1=at[a].1
                        x2=at[b].0
                        y2=at[b].1
                        stroke-width=0.75 + 0.75 * f64::from(weight.min(8))
                    />
                }
            })
            .collect_view();
        // Labels are drawn after all nodes, so that no node covers one.
        let (nodes, labels): (Vec<_>, Vec<_>) = topics
            .into_iter()
            .zip(at)
            .map(|(topic, (x, y))| {
                let radius = 10.0 + 14.0 * topic.pulse_score;
                let label_x = label_shift(x, &topic.label, size.0);
                let links: Vec<_> = linked(&topic.slug).into_iter().map(|(l, _)| l).collect();
                let description = match &links[..] {
                    [] => topic.label.clone(),
                    links => format!("{}, shares posts with {}", topic.label, links.join(", ")),
                };
                let id = format!("topic-{}", topic.slug);
                let slug = StoredValue::new(topic.slug);
                let is_selected =
                    move || slug.with_value(|slug| selected.get().as_ref() == Some(slug));
                let toggle = move || {
                    let next = (!untrack(is_selected)).then(|| slug.get_value());
                    selected.set(next);
                };
                let node = view! {
                    <g
                        id=id
                        class=format!("node {}", heat(topic.pulse_score))
                        transform=format!("translate({x:.1} {y:.1})")
                        role="button"
                        tabindex="0"
                        aria-label=description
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
                        {(topic.centrality > RING_CENTRALITY)
                            .then(|| view! { <circle class="ring" r=radius + 5.0 /> })}
                        <path d=shape(topic.mention_ratio, radius) />
                    </g>
                };
                let label = view! {
                    <text x=x + label_x y=y + radius + 18.0 on:click=move |_| toggle()>
                        {topic.label}
                    </text>
                };
                (node, label)
            })
            .unzip();
        view! {
            <svg viewBox=format!("0 0 {} {}", size.0, size.1) role="group" aria-label="Topic graph">
                <g class="links">{lines}</g>
                {nodes}
                <g class="labels" aria-hidden="true">{labels}</g>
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
                Some(topic) => {
                    let links = linked(&topic.slug);
                    view! { <TopicCard topic links since /> }.into_any()
                }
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
    let symbol = |class: &'static str, mention_ratio: f64, text: String| {
        view! {
            <li>
                <svg viewBox="-10 -10 20 20" class=format!("node {class}") aria-hidden="true">
                    <path d=shape(mention_ratio, 8.0) />
                </svg>
                {text}
            </li>
        }
    };
    let [medium, high, hot] = [MEDIUM, HIGH, HOT].map(|score| score * 100.0);
    view! {
        <details class="legend">
            <summary>"Legend"</summary>
            <h3>"Color: pulse score"</h3>
            <ul>
                {symbol("low", 1.0, format!("Below {medium}"))}
                {symbol("medium", 1.0, format!("{medium} to {high}"))}
                {symbol("high", 1.0, format!("{high} to {hot}"))}
                {symbol("hot", 1.0, format!("{hot} and up"))}
            </ul>
            <h3>"Shape: mentions vs. average topic"</h3>
            <ul>
                {symbol("plain", 1.0, format!("Up to {DIAMOND}x"))}
                {symbol("plain", HEXAGON, format!("Over {DIAMOND}x"))}
                {symbol("plain", HEXAGON + 1.0, format!("Over {HEXAGON}x"))}
            </ul>
            <h3>"Dashed ring"</h3>
            <p>"Well connected to other important topics"</p>
        </details>
    }
}

fn heat(pulse_score: f64) -> &'static str {
    match pulse_score {
        ..MEDIUM => "low",
        MEDIUM..HIGH => "medium",
        HIGH..HOT => "high",
        _ => "hot",
    }
}

/// SVG path for a node: a circle, or a diamond or hexagon if it has many mentions.
fn shape(mention_ratio: f64, radius: f64) -> String {
    let sides = if mention_ratio > HEXAGON {
        6
    } else if mention_ratio > DIAMOND {
        4
    } else {
        return format!(
            "M{radius} 0A{radius} {radius} 0 1 1 -{radius} 0A{radius} {radius} 0 1 1 {radius} 0Z"
        );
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
        let bands = [0.0, 0.29, 0.3, 0.49, 0.5, 0.74, 0.75, 1.0].map(heat);
        assert_eq!(bands.join(" "), "low low medium medium high high hot hot");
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
        assert_eq!(shape(DIAMOND, 8.0), shape(1.0, 8.0));
        assert_eq!(shape(HEXAGON, 8.0), shape(1.5, 8.0));
    }

    #[test]
    fn corners_lie_around_the_centre_from_the_top() {
        let path = shape(1.5, 8.0).replace("-0.00", "0.00");
        assert_eq!(path, "M0.00 -8.00L8.00 0.00L0.00 8.00L-8.00 0.00Z");
    }
}
