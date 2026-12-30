//! Reads the topics to look for from a file.

use std::error::Error;
use std::path::Path;

use community_pulse::{TopicDef, Topics};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    /// Whether to look for the built-in topics too.
    #[serde(default = "yes")]
    built_in: bool,
    topics: Vec<TopicDef>,
}

fn yes() -> bool {
    true
}

/// Reads a JSON file of topics. See `docs/server.md` for its format.
///
/// It is an error if a topic could never be found, because that is a mistake in
/// the file.
pub fn read_topics(path: &Path) -> Result<Topics, Box<dyn Error + Send + Sync>> {
    let read = || parse(&std::fs::read(path)?);
    read().map_err(|error| format!("{}: {error}", path.display()).into())
}

fn parse(json: &[u8]) -> Result<Topics, Box<dyn Error + Send + Sync>> {
    let file: File = serde_json::from_slice(json)?;
    let mut topics = if file.built_in {
        Topics::default()
    } else {
        Topics::empty()
    };
    for topic in file.topics {
        if topic.slug.trim().is_empty() || topic.label.trim().is_empty() {
            return Err("a topic needs a slug and a label".into());
        }
        if topic.keywords.is_empty() && topic.ambiguous.is_empty() {
            return Err(format!("topic {:?} has no words to look for", topic.slug).into());
        }
        // The library compares these with single words, so others never match.
        let word = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_alphanumeric() || c == '\'');
        let wrong = topic.ambiguous.iter().find_map(|sense| {
            [
                &sense.topic_before,
                &sense.other_before,
                &sense.other_after,
                &sense.topic_after,
            ]
            .into_iter()
            .flatten()
            .chain([&sense.word])
            .find(|w| !word(w.trim()))
        });
        if let Some(wrong) = wrong {
            return Err(format!("topic {:?}: {wrong:?} is not a single word", topic.slug).into());
        }
        topics = topics.with_topic(topic);
    }
    Ok(topics)
}

#[cfg(test)]
mod tests {
    use super::*;
    use community_pulse::{Baseline, Post};

    fn found(topics: &Topics, title: &str) -> Vec<String> {
        let post = Post {
            title: title.into(),
            ..Post::default()
        };
        let pulse = topics.compute(&[post], &Baseline::new());
        pulse.topics.into_iter().map(|t| t.slug).collect()
    }

    #[test]
    fn the_example_in_the_docs_works() {
        let docs = include_str!("../../../docs/server.md");
        let example = docs.split("```json\n").nth(1).unwrap();
        let topics = parse(example.split("```").next().unwrap().as_bytes()).unwrap();
        assert_eq!(found(&topics, "Rust and Zig"), ["rust", "zig"]);
        assert_eq!(found(&topics, "An app in Swift"), ["swift"]);
        assert!(found(&topics, "Taylor Swift on tour").is_empty());
    }

    #[test]
    fn can_leave_out_the_built_in_topics() {
        let json = r#"{"built_in": false, "topics": [{"slug": "tea", "label": "Tea", "keywords": ["tea"]}]}"#;
        let topics = parse(json.as_bytes()).unwrap();
        assert_eq!(found(&topics, "Rust and tea"), ["tea"]);
    }

    #[test]
    fn explains_mistakes() {
        for (json, message) in [
            (
                r#"{"topics": [{"slug": "", "label": "X", "keywords": ["x"]}]}"#,
                "slug",
            ),
            (r#"{"topics": [{"slug": "x", "label": "X"}]}"#, "no words"),
            (
                r#"{"topics": [{"slug": "x", "label": "X", "keyword": ["x"]}]}"#,
                "keyword",
            ),
            (
                r#"{"topics": [{"slug": "x", "label": "X", "ambiguous": [{"word": "a b"}]}]}"#,
                "single word",
            ),
        ] {
            let error = parse(json.as_bytes()).unwrap_err().to_string();
            assert!(error.contains(message), "{error}");
        }
        let missing = read_topics(Path::new("/nonexistent.json")).unwrap_err();
        assert!(missing.to_string().contains("/nonexistent.json"));
    }
}
