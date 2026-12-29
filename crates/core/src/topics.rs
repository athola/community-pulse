//! Keyword-based topic extraction.

const MAX_TITLE_CHARS: usize = 1_000;
const MAX_CONTENT_CHARS: usize = 100_000;

pub(crate) struct TopicDef {
    pub slug: &'static str,
    pub label: &'static str,
    /// Matched as whole words. A trailing `*` allows any ending, and a keyword
    /// with a capital letter must match exactly, to tell "Go" from "go".
    keywords: &'static [&'static str],
}

const TOPICS: &[TopicDef] = &[
    TopicDef {
        slug: "ai",
        label: "AI / Machine Learning",
        keywords: &[
            "ai",
            "openai",
            "genai",
            "artificial intelligence",
            "machine learning",
            "ml",
            "llm*",
            "gpt*",
            "chatgpt*",
            "claude",
        ],
    },
    TopicDef {
        slug: "rust",
        label: "Rust",
        keywords: &[
            "rust",
            "rustlang",
            "rustc",
            "rustup",
            "crates.io",
            "cargo.toml",
        ],
    },
    TopicDef {
        slug: "python",
        label: "Python",
        keywords: &["python*", "django", "fastapi", "flask"],
    },
    TopicDef {
        slug: "javascript",
        label: "JavaScript",
        keywords: &[
            "javascript",
            "typescript",
            "node.js",
            "nodejs",
            "React",
            "react.js",
            "reactjs",
            "react native",
            "vue",
            "vue.js",
            "vuejs",
            "Angular",
            "angularjs",
        ],
    },
    TopicDef {
        slug: "golang",
        label: "Go",
        keywords: &["golang", "Go", "go1.*"],
    },
    TopicDef {
        slug: "database",
        label: "Databases",
        keywords: &["postgres*", "mysql", "sqlite*", "mongodb", "redis"],
    },
    TopicDef {
        slug: "cloud",
        label: "Cloud / Infrastructure",
        keywords: &["aws", "azure", "gcp", "kubernetes", "k8s", "docker*"],
    },
    TopicDef {
        slug: "security",
        label: "Security",
        keywords: &[
            "security",
            "cybersecurity",
            "infosec",
            "vulnerability",
            "vulnerabilities",
            "cve-*",
            "exploit*",
            "breach*",
        ],
    },
    TopicDef {
        slug: "startup",
        label: "Startups",
        keywords: &[
            "startup*",
            "founder",
            "founders",
            "cofounder*",
            "yc",
            "y combinator",
            "funding",
            "series a",
        ],
    },
    TopicDef {
        slug: "open-source",
        label: "Open Source",
        keywords: &[
            "open source",
            "open-source",
            "opensource",
            "github",
            "gitlab",
            "foss",
        ],
    },
];

/// Topics mentioned in a post, each at most once.
pub(crate) fn extract(title: &str, content: &str) -> impl Iterator<Item = &'static TopicDef> {
    let text = format!(
        "{}\n{}",
        truncate(title, MAX_TITLE_CHARS),
        truncate(content, MAX_CONTENT_CHARS)
    );
    let lowercase = text.to_lowercase();
    TOPICS.iter().filter(move |topic| {
        topic.keywords.iter().any(|keyword| {
            let exact_case = keyword.contains(char::is_uppercase);
            mentions(if exact_case { &text } else { &lowercase }, keyword)
        })
    })
}

fn mentions(text: &str, keyword: &str) -> bool {
    let (word, any_ending) = match keyword.strip_suffix('*') {
        Some(stem) => (stem, true),
        None => (keyword, false),
    };
    text.match_indices(word).any(|(start, _)| {
        let before = text[..start].chars().next_back();
        let after = text[start + word.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric)
            && (any_ending || !after.is_some_and(char::is_alphanumeric))
    })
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
    fn ignores_keywords_inside_other_words() {
        for title in [
            "I no longer trust the model",
            "Airstrikes on Cuba and a 0-click airdrop chain",
            "ASML statement on edited HTML pages",
            "Anti-piracy lawsuit tests old laws",
            "Biking around NYC",
            "The foundering of the ship",
            "A fossil redistribution reaction",
        ] {
            assert!(slugs(title, "").is_empty(), "{title}");
        }
    }

    #[test]
    fn ignores_ordinary_words_spelled_like_a_name() {
        assert!(slugs("Ready to go back", "I'd rather go home").is_empty());
        assert!(slugs("How cells react to heat", "").is_empty());
        assert!(slugs("Cargo ship runs aground", "angular momentum").is_empty());
    }

    #[test]
    fn allows_punctuation_plurals_and_versions() {
        for (title, slug) in [
            ("Rewritten in Rust, again", "rust"),
            ("(Rust-based) tools", "rust"),
            ("Non-AI front page", "ai"),
            ("What's next for OpenAI?", "ai"),
            ("LLMs compel us", "ai"),
            ("ChatGPT and friends", "ai"),
            ("Python3 is here", "python"),
            ("PostgreSQL 19", "database"),
            ("CVE-2026-1234", "security"),
            ("Critical vulnerabilities found", "security"),
            ("Cybersecurity incident", "security"),
            ("Advice for co-founders", "startup"),
            ("Acme (YC S26) is hiring", "startup"),
            ("An open-source editor", "open-source"),
            ("go1.30 notes", "golang"),
            ("React, five years on", "javascript"),
        ] {
            assert_eq!(slugs(title, ""), [slug], "{title}");
        }
    }

    #[test]
    fn counts_a_topic_once() {
        assert_eq!(slugs("Django and Flask in Python", "python"), ["python"]);
    }

    #[test]
    fn reads_long_content_but_caps_it() {
        let after = |n: usize| format!("{} python", "x".repeat(n - 1));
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
