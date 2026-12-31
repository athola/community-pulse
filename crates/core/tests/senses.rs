//! Scores the word-sense rules on real Hacker News titles, labelled by hand.

use std::collections::BTreeMap;

use community_pulse::{Baseline, Post, compute};

/// For each ambiguous word: titles, and whether each is about the technology.
type Titles = BTreeMap<String, Vec<(String, bool)>>;

fn has_topic(title: &str, slug: &str) -> bool {
    let post = Post {
        id: "1".into(),
        title: title.into(),
        author: "a".into(),
        ..Post::default()
    };
    let pulse = compute(&[post], &Baseline::new());
    pulse.topics.iter().any(|t| t.slug == slug)
}

/// Checks each word's precision and recall against the lowest to accept.
fn check(titles: &str, cases: &[(&str, &str, f64, f64)]) {
    let titles: Titles = serde_json::from_str(titles).unwrap();
    assert_eq!(titles.len(), cases.len(), "a word has no limits");
    for &(word, slug, min_precision, min_recall) in cases {
        let (mut hits, mut wrong, mut missed) = (0, vec![], vec![]);
        for (title, about_tech) in &titles[word] {
            match (has_topic(title, slug), *about_tech) {
                (true, true) => hits += 1,
                (true, false) => wrong.push(title),
                (false, true) => missed.push(title),
                (false, false) => {}
            }
        }
        let share = |others: usize| f64::from(hits) / (f64::from(hits) + others as f64);
        let (precision, recall) = (share(wrong.len()), share(missed.len()));
        assert!(
            precision >= min_precision && recall >= min_recall,
            "{word}: precision {precision:.3}, recall {recall:.3}\n\
             wrongly matched: {wrong:#?}\nmissed: {missed:#?}"
        );
    }
}

/// The rules were written while looking at these, so they flatter the rules.
#[test]
fn tells_technologies_from_ordinary_words() {
    check(
        include_str!("fixtures/ambiguous_titles.json"),
        &[
            ("go", "golang", 0.90, 0.95),
            ("cargo", "rust", 1.0, 0.70),
            ("react", "javascript", 1.0, 1.0),
            ("angular", "javascript", 1.0, 1.0),
        ],
    );
}

/// These were collected after the rules were written. Don't tune the rules on
/// them; collect new ones instead. The titles where Rust is not the language are
/// too rare to appear in a sample, so they come from searches such as "rust belt".
#[test]
fn also_works_on_titles_not_used_to_write_the_rules() {
    check(
        include_str!("fixtures/unseen_titles.json"),
        &[
            ("angular", "javascript", 1.0, 1.0),
            ("cargo", "rust", 1.0, 0.80),
            ("react", "javascript", 0.95, 1.0),
            ("rust", "rust", 0.75, 1.0),
        ],
    );
}
