//! Scores the word-sense rules on real Hacker News titles, labelled by hand.

use std::collections::BTreeMap;

use community_pulse::{Baseline, Post, compute};

/// For each ambiguous word: titles, and whether each is about the technology.
type Titles = BTreeMap<String, Vec<(String, bool)>>;

fn has_topic(title: &str, slug: &str) -> bool {
    let post = Post {
        id: "1".into(),
        title: title.into(),
        content: String::new(),
        author: "a".into(),
        url: String::new(),
        score: 1,
        comment_count: 0,
    };
    let pulse = compute(&[post], &Baseline::new());
    pulse.topics.iter().any(|t| t.slug == slug)
}

#[test]
fn tells_technologies_from_ordinary_words() {
    let titles: Titles =
        serde_json::from_str(include_str!("fixtures/ambiguous_titles.json")).unwrap();
    // The lowest precision and recall to accept. Rules cannot reach 1.0.
    let cases = [
        ("go", "golang", 0.90, 0.95),
        ("cargo", "rust", 1.0, 0.70),
        ("react", "javascript", 1.0, 1.0),
        ("angular", "javascript", 1.0, 1.0),
    ];
    for (word, slug, min_precision, min_recall) in cases {
        let (mut hits, mut found, mut relevant) = (0, 0, 0);
        for (title, about_tech) in &titles[word] {
            let matched = has_topic(title, slug);
            hits += u32::from(matched && *about_tech);
            found += u32::from(matched);
            relevant += u32::from(*about_tech);
        }
        let precision = f64::from(hits) / f64::from(found);
        let recall = f64::from(hits) / f64::from(relevant);
        assert!(
            precision >= min_precision,
            "{word}: precision {precision:.3}"
        );
        assert!(recall >= min_recall, "{word}: recall {recall:.3}");
    }
}
