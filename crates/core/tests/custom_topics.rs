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

#[test]
fn a_built_in_topic_can_be_extended() {
    let topics = Topics::default();
    let mut javascript = topics.get("javascript").unwrap().clone();
    javascript.keywords.push("Svelte".into());
    let topics = topics.with_topic(javascript);
    for title in ["Svelte 9", "TypeScript 8", "Learning React"] {
        assert_eq!(slugs(&topics, &[title]), ["javascript"], "{title}");
    }
    assert_eq!(
        topics,
        topics.clone().with_topic(topics.get("ai").unwrap().clone())
    );
    assert_eq!(topics.get("cobol"), None);
    assert_eq!(topics.slugs().next(), Some("ai"));
}

#[test]
fn apostrophes_may_be_straight_or_curly() {
    let sense = |word: &str, before: &str| Sense {
        word: word.into(),
        topic_before: vec![before.into()],
        otherwise: Otherwise::Other,
        ..Sense::default()
    };
    let topics = Topics::empty()
        .with("tls", "TLS", ["let's encrypt"])
        .with_topic(TopicDef {
            slug: "ratings".into(),
            label: "Ratings".into(),
            ambiguous: vec![
                sense("Moody’s", "agency"),
                sense("fitch", "S&P's"),
                sense("fitch", "don’t"),
            ],
            ..TopicDef::default()
        });
    for title in ["Let's Encrypt", "Let’s Encrypt"] {
        assert_eq!(slugs(&topics, &[title]), ["tls"], "{title}");
    }
    for title in [
        "Agency Moody's",
        "Agency Moody’s",
        "Don't Fitch",
        "don’t fitch",
    ] {
        assert_eq!(slugs(&topics, &[title]), ["ratings"], "{title}");
    }
}

#[test]
fn validation_finds_what_could_never_match() {
    let valid = TopicDef {
        slug: "c-2".into(),
        label: "C".into(),
        keywords: vec!["C++".into(), " .NET ".into(), "post*".into()],
        ambiguous: vec![Sense {
            word: "Moody's".into(),
            topic_before: vec!["don’t".into(), " in ".into()],
            ..Sense::default()
        }],
    };
    assert_eq!(valid.validate(), Ok(()));

    let error = |change: &dyn Fn(&mut TopicDef)| {
        let mut topic = valid.clone();
        change(&mut topic);
        topic.validate().unwrap_err().to_string()
    };
    for slug in ["", "Rust", "rust ", "open source"] {
        assert!(
            error(&|t| t.slug = slug.into()).contains("slug"),
            "{slug:?}"
        );
    }
    assert!(error(&|t| t.label = " ".into()).contains("label"));
    assert!(error(&|t| (t.keywords, t.ambiguous) = Default::default()).contains("no words"));
    for keyword in ["", " ", "*", "**", "+", "a*b"] {
        let message = error(&|t| t.keywords.push(keyword.into()));
        assert!(
            message.contains(&format!("{keyword:?} matches nothing")),
            "{message}"
        );
    }
    for word in ["", " ", "a b", "node.js", "'", "+"] {
        let message = error(&|t| t.ambiguous[0].word = word.into());
        assert!(
            message.contains(&format!("{word:?} is not a single word")),
            "{message}"
        );
        for list in 0..4 {
            let message = error(&|t| {
                let sense = &mut t.ambiguous[0];
                let lists = [
                    &mut sense.topic_before,
                    &mut sense.other_before,
                    &mut sense.other_after,
                    &mut sense.topic_after,
                ];
                lists.into_iter().nth(list).unwrap().push(word.into());
            });
            assert!(message.contains("single word"), "{word:?} in list {list}");
        }
    }
}

#[test]
fn json_may_leave_out_what_has_a_default() {
    let post: Post =
        serde_json::from_str(r#"{"id": "1", "title": "Rust", "author": "ada"}"#).unwrap();
    assert_eq!((post.score, post.comment_count), (0, 0));
    assert!(serde_json::from_str::<Post>(r#"{"id": "1", "title": "Rust"}"#).is_err());
    let sense: Sense = serde_json::from_str(r#"{"word": "swift"}"#).unwrap();
    assert_eq!(sense.otherwise, Otherwise::TopicIfCapitalized);
    let missing = serde_json::from_str::<Sense>(r#"{"topic_before": ["in"]}"#).unwrap_err();
    assert!(missing.to_string().contains("word"));
}
