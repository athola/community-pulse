//! Uses the library as a caller with its own topics would.

use community_pulse::{Baseline, Otherwise, Post, Pulse, Sense, TopicDef, Topics, compute};

fn pulse(topics: &Topics, titles: &[&str]) -> Pulse {
    let posts: Vec<_> = titles
        .iter()
        .map(|title| Post {
            title: (*title).into(),
            ..Post::default()
        })
        .collect();
    topics.compute(&posts, &Baseline::new())
}

fn slugs(topics: &Topics, titles: &[&str]) -> Vec<String> {
    let pulse = pulse(topics, titles);
    pulse.topics.into_iter().map(|t| t.slug).collect()
}

#[test]
fn adds_a_topic_to_the_built_in_ones() {
    let topics = Topics::default().with("zig", "Zig", ["zig", "Ziglang*"]);
    let found = pulse(&topics, &["Rust and Zig", "ZIGLANG2 news", "A zigzag"]);
    let zig = found.topics.iter().find(|t| t.slug == "zig").unwrap();
    assert_eq!((zig.label.as_str(), zig.mention_count), ("Zig", 2));
    assert_eq!(found.edges[0].source, "rust");
    assert_eq!(found.edges[0].target, "zig");
}

#[test]
fn starts_from_an_empty_set() {
    let topics = Topics::empty().with("bread", "Bread", ["sourdough", "rye"]);
    assert_eq!(slugs(&topics, &["Rye in Rust", "Python"]), ["bread"]);
    assert!(slugs(&Topics::empty(), &["Rust"]).is_empty());
}

#[test]
fn a_repeated_slug_replaces_the_topic() {
    let topics = Topics::default().with("rust", "Corrosion", ["oxide"]);
    assert!(slugs(&topics, &["Learning Rust"]).is_empty());
    let found = pulse(&topics, &["Iron oxide"]);
    assert_eq!(found.topics.len(), 1);
    assert_eq!(found.topics[0].label, "Corrosion");
}

#[test]
fn blank_keywords_match_nothing() {
    let topics = Topics::empty().with("x", "X", ["", " ", "*", " tea "]);
    assert!(slugs(&topics, &["Coffee"]).is_empty());
    assert_eq!(slugs(&topics, &["Green tea"]), ["x"]);
}

#[test]
fn compute_uses_the_built_in_topics() {
    let posts = [Post {
        title: "Rust".into(),
        ..Post::default()
    }];
    let baseline = Baseline::new();
    assert_eq!(
        compute(&posts, &baseline),
        Topics::default().compute(&posts, &baseline)
    );
}

#[test]
fn neighbours_decide_what_a_custom_word_means() {
    let words = |list: &[&str]| list.iter().map(|&w| w.into()).collect();
    let swift = |otherwise| {
        Topics::empty().with_topic(TopicDef {
            slug: "swift".into(),
            label: "Swift".into(),
            keywords: words(&["SwiftUI"]),
            ambiguous: vec![Sense {
                word: " Swift".into(),
                topic_before: words(&["In"]),
                other_before: words(&["Taylor"]),
                other_after: words(&["Response"]),
                topic_after: words(&["Compiler"]),
                otherwise,
            }],
        })
    };
    let found = |topics: &Topics, title: &str| !slugs(topics, &[title]).is_empty();

    let topics = swift(Otherwise::default());
    for title in [
        "Swift 6.2",
        "an app in swift",
        "the swift compiler",
        "swiftui",
    ] {
        assert!(found(&topics, title), "{title}");
    }
    for title in ["Taylor Swift tour", "Swift response", "a swift end"] {
        assert!(!found(&topics, title), "{title}");
    }
    assert!(found(&swift(Otherwise::Topic), "a swift end"));
    assert!(!found(&swift(Otherwise::Other), "Swift"));
}
