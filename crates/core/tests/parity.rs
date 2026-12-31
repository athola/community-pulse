//! Holds the Rust port to output recorded from the original Python service.
//!
//! `python_parity.json` was made by running the analysis of version 0.1.7 on
//! invented posts, before that code was removed. It cannot be made again without
//! it, so change this test and not the file.
//!
//! The mention ratio, which Python called velocity, differs on purpose. Python
//! divided mentions by posts per topic, so posts about no topic lowered it.

use std::collections::BTreeMap;

use community_pulse::{Baseline, Post, compute};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    posts: Vec<Post>,
    previous: Baseline,
    topics: Vec<ExpectedTopic>,
    edges: Vec<ExpectedEdge>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExpectedTopic {
    slug: String,
    label: String,
    pulse_score: f64,
    velocity: f64,
    temporal_velocity: Option<f64>,
    centrality: f64,
    mention_count: u32,
    unique_authors: u32,
    pulse_rank: u32,
    mention_rank: u32,
    samples: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExpectedEdge {
    a: String,
    b: String,
    shared_posts: u32,
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn matches_python_reference() {
    let cases: BTreeMap<String, Case> =
        serde_json::from_str(include_str!("fixtures/python_parity.json")).unwrap();
    assert_eq!(cases.len(), 8);

    for (name, case) in cases {
        let pulse = compute(&case.posts, &case.previous);

        assert_eq!(pulse.topics.len(), case.topics.len(), "{name}: topic count");
        for want in &case.topics {
            let at = format!("{name}/{}", want.slug);
            let got = pulse.topics.iter().find(|t| t.slug == want.slug);
            let got = got.unwrap_or_else(|| panic!("{at}: missing"));
            assert_eq!(got.label, want.label, "{at}: label");
            // All but the mention ratio's term must agree, within rounding.
            let others = |score: f64, ratio: f64| score - 0.25 * (ratio / 3.0).min(1.0);
            let got_others = others(got.pulse_score, got.mention_ratio);
            let want_others = others(want.pulse_score, want.velocity);
            assert!(
                (got_others - want_others).abs() < 1.01e-4,
                "{at}: score without mention ratio {got_others} != {want_others}"
            );
            assert!(
                close(got.centrality, want.centrality),
                "{at}: centrality {} != {}",
                got.centrality,
                want.centrality
            );
            assert_eq!(got.trend, want.temporal_velocity, "{at}: trend");
            assert_eq!(got.mention_count, want.mention_count, "{at}: mentions");
            assert_eq!(got.unique_authors, want.unique_authors, "{at}: authors");
            // Python ranked equal counts and scores in order of appearance.
            let ties = |same: fn(&ExpectedTopic, &ExpectedTopic) -> bool| {
                case.topics.iter().filter(|other| same(other, want)).count() > 1
            };
            if !ties(|a, b| a.mention_count == b.mention_count) {
                assert_eq!(got.mention_rank, want.mention_rank, "{at}: mention rank");
            }
            assert_eq!(got.pulse_rank, want.pulse_rank, "{at}: pulse rank");
            let samples: Vec<_> = got.sample_posts.iter().map(|p| p.id.clone()).collect();
            assert_eq!(samples, want.samples, "{at}: samples");
        }

        let mut got: Vec<_> = pulse
            .edges
            .iter()
            .map(|e| (e.source.as_str(), e.target.as_str(), e.shared_posts))
            .collect();
        let mut want: Vec<_> = case
            .edges
            .iter()
            .map(|e| (e.a.as_str(), e.b.as_str(), e.shared_posts))
            .collect();
        got.sort_unstable();
        want.sort_unstable();
        assert_eq!(got, want, "{name}: edges");
    }
}
