//! Keyword-based topic extraction.

const MAX_TITLE_CHARS: usize = 1_000;
const MAX_CONTENT_CHARS: usize = 100_000;

pub(crate) struct TopicDef {
    pub slug: &'static str,
    pub label: &'static str,
    /// Lowercase substrings. Spaces are part of the pattern.
    patterns: &'static [&'static str],
}

const TOPICS: &[TopicDef] = &[
    TopicDef {
        slug: "ai",
        label: "AI / Machine Learning",
        patterns: &[
            "artificial intelligence",
            "ai ",
            " ai",
            "machine learning",
            "ml ",
            "llm",
            "gpt",
            "claude",
        ],
    },
    TopicDef {
        slug: "rust",
        label: "Rust",
        patterns: &["rust ", " rust", "rustlang", "cargo"],
    },
    TopicDef {
        slug: "python",
        label: "Python",
        patterns: &["python", "django", "fastapi", "flask"],
    },
    TopicDef {
        slug: "javascript",
        label: "JavaScript",
        patterns: &[
            "javascript",
            "typescript",
            "node.js",
            "nodejs",
            "react",
            "vue",
            "angular",
        ],
    },
    TopicDef {
        slug: "golang",
        label: "Go",
        patterns: &["golang", " go ", "go1."],
    },
    TopicDef {
        slug: "database",
        label: "Databases",
        patterns: &["postgres", "mysql", "sqlite", "mongodb", "redis"],
    },
    TopicDef {
        slug: "cloud",
        label: "Cloud / Infrastructure",
        patterns: &["aws", "azure", "gcp", "kubernetes", "k8s", "docker"],
    },
    TopicDef {
        slug: "security",
        label: "Security",
        patterns: &["security", "vulnerability", "cve-", "exploit", "breach"],
    },
    TopicDef {
        slug: "startup",
        label: "Startups",
        patterns: &[
            "startup",
            "founder",
            "yc ",
            "y combinator",
            "funding",
            "series a",
        ],
    },
    TopicDef {
        slug: "open-source",
        label: "Open Source",
        patterns: &["open source", "opensource", "github", "gitlab", "foss"],
    },
];

/// Topics mentioned in a post, each at most once.
pub(crate) fn extract(title: &str, content: &str) -> impl Iterator<Item = &'static TopicDef> {
    // Patterns such as " go " need a space at both ends of the text too.
    let text = format!(
        " {} {} ",
        truncate(title, MAX_TITLE_CHARS),
        truncate(content, MAX_CONTENT_CHARS)
    )
    .to_lowercase();
    TOPICS
        .iter()
        .filter(move |topic| topic.patterns.iter().any(|p| text.contains(p)))
}

fn truncate(text: &str, max_chars: usize) -> &str {
    text.char_indices()
        .nth(max_chars)
        .map_or(text, |(end, _)| &text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slugs(title: &str, content: &str) -> Vec<&'static str> {
        extract(title, content).map(|t| t.slug).collect()
    }

    #[test]
    fn matches_title_and_content_ignoring_case() {
        assert_eq!(slugs("PYTHON tips", "uses SQLite"), ["python", "database"]);
        assert!(slugs("", "").is_empty());
        assert!(slugs("Gardening notes", "").is_empty());
    }

    #[test]
    fn matches_whole_words_at_either_end() {
        assert_eq!(slugs("Go 1.30 released", ""), ["golang"]);
        assert_eq!(slugs("Why I moved to Go", ""), ["golang"]);
        assert_eq!(slugs("Weekend project", "written in Go"), ["golang"]);
    }

    #[test]
    fn counts_a_topic_once() {
        assert_eq!(slugs("Django and Flask in Python", "python"), ["python"]);
    }

    #[test]
    fn reads_long_content_but_caps_it() {
        let after = |n: usize| format!("{}python", "x".repeat(n));
        assert_eq!(slugs("", &after(5_000)), ["python"]);
        assert!(slugs("", &after(MAX_CONTENT_CHARS)).is_empty());
        assert!(slugs(&after(MAX_TITLE_CHARS), "").is_empty());
    }

    #[test]
    fn truncates_on_character_boundaries() {
        assert_eq!(truncate("héllo", 2), "hé");
        assert_eq!(truncate("日本", 5), "日本");
    }
}
