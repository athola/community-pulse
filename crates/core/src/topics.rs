//! Keyword-based topic extraction.

use crate::sense::{Otherwise, Sense};

const MAX_TITLE_CHARS: usize = 1_000;
const MAX_CONTENT_CHARS: usize = 100_000;

pub(crate) struct TopicDef {
    pub slug: &'static str,
    pub label: &'static str,
    /// Matched as whole words, in lowercase. A trailing `*` allows any ending.
    keywords: &'static [&'static str],
    /// Words that name this topic only in some contexts.
    ambiguous: &'static [Sense],
}

const GO: &[Sense] = &[Sense {
    word: "go",
    tech_before: &["in", "from", "using", "for", "pure"],
    other_before: &[
        "pokemon", "pokémon", "let", "did", "it", "we", "you", "they", "i", "can", "could",
        "should", "would", "will", "won't", "must", "might", "don't", "didn't", "no",
    ],
    other_after: &[
        "to",
        "ahead",
        "away",
        "back",
        "beyond",
        "bankrupt",
        "broke",
        "brrr",
        "brrrr",
        "dark",
        "down",
        "east",
        "extinct",
        "far",
        "free",
        "global",
        "green",
        "home",
        "into",
        "live",
        "mainstream",
        "missing",
        "north",
        "nowhere",
        "off",
        "offline",
        "out",
        "private",
        "public",
        "rogue",
        "silent",
        "south",
        "the",
        "through",
        "up",
        "viral",
        "west",
        "wild",
        "wrong",
        "grandmaster",
        "ai",
    ],
    tech_after: &[
        "api",
        "app",
        "apps",
        "binary",
        "code",
        "compiler",
        "developer",
        "developers",
        "lang",
        "library",
        "module",
        "modules",
        "package",
        "packages",
        "program",
        "programs",
        "runtime",
        "sdk",
        "server",
        "service",
        "toolchain",
    ],
    otherwise: Otherwise::TechIfCapitalized,
}];

const RUST: &[Sense] = &[
    Sense {
        word: "rust",
        tech_before: &[],
        other_before: &["leaf", "prevent", "remove", "removing", "stem", "wheat"],
        other_after: &[
            "belt", "bucket", "fungus", "movie", "proof", "removal", "remover", "shooting",
            "stains",
        ],
        tech_after: &[],
        otherwise: Otherwise::Tech,
    },
    Sense {
        word: "cargo",
        tech_before: &[],
        other_before: &[],
        other_after: &[],
        tech_after: &[
            "audit",
            "build",
            "clippy",
            "crate",
            "crates",
            "dist",
            "doc",
            "features",
            "fmt",
            "install",
            "lock",
            "mutants",
            "nextest",
            "plugin",
            "publish",
            "registry",
            "run",
            "semver",
            "subcommand",
            "test",
            "toml",
            "workspace",
            "workspaces",
        ],
        otherwise: Otherwise::NotTech,
    },
];

const JAVASCRIPT: &[Sense] = &[
    Sense {
        word: "react",
        tech_before: &["from", "in", "using"],
        other_before: &[
            "markets",
            "investors",
            "scientists",
            "experts",
            "people",
            "users",
        ],
        other_after: &["to", "after", "angrily", "badly", "quickly"],
        tech_after: &[
            "app",
            "apps",
            "component",
            "components",
            "framework",
            "hook",
            "hooks",
            "library",
            "native",
            "query",
            "router",
            "server",
            "ui",
        ],
        otherwise: Otherwise::TechIfCapitalized,
    },
    Sense {
        word: "angular",
        tech_before: &["in", "using"],
        other_before: &[],
        other_after: &[
            "acceleration",
            "diameter",
            "displacement",
            "distance",
            "frequency",
            "momentum",
            "position",
            "resolution",
            "size",
            "velocity",
        ],
        tech_after: &["app", "apps", "component", "components", "framework"],
        otherwise: Otherwise::TechIfCapitalized,
    },
];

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
        ambiguous: &[],
    },
    TopicDef {
        slug: "rust",
        label: "Rust",
        keywords: &["rustlang", "rustc", "rustup", "crates.io", "cargo.toml"],
        ambiguous: RUST,
    },
    TopicDef {
        slug: "python",
        label: "Python",
        keywords: &["python*", "django", "fastapi", "flask"],
        ambiguous: &[],
    },
    TopicDef {
        slug: "javascript",
        label: "JavaScript",
        keywords: &[
            "javascript",
            "typescript",
            "node.js",
            "nodejs",
            "react.js",
            "reactjs",
            "react native",
            "vue",
            "vue.js",
            "vuejs",
            "angularjs",
        ],
        ambiguous: JAVASCRIPT,
    },
    TopicDef {
        slug: "golang",
        label: "Go",
        keywords: &["golang", "go1.*"],
        ambiguous: GO,
    },
    TopicDef {
        slug: "database",
        label: "Databases",
        keywords: &["postgres*", "mysql", "sqlite*", "mongodb", "redis"],
        ambiguous: &[],
    },
    TopicDef {
        slug: "cloud",
        label: "Cloud / Infrastructure",
        keywords: &["aws", "azure", "gcp", "kubernetes", "k8s", "docker*"],
        ambiguous: &[],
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
        ambiguous: &[],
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
        ambiguous: &[],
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
        ambiguous: &[],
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
        topic.keywords.iter().any(|k| mentions(&lowercase, k))
            || topic.ambiguous.iter().any(|sense| {
                // The first check is cheap and rules out most posts.
                mentions(&lowercase, sense.word) && sense.found_in(&text)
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
    fn neighbours_decide_what_an_ambiguous_word_means() {
        for title in [
            "Pokémon Go turns ten",
            "What Could Go Wrong?",
            "My go-to editor",
            "GO-LoW observatory",
            "Tools for go-to-market teams",
            "NASA waits for go-ahead",
            "Plan to go 100% renewable",
            "Jobs return in Rust Belt towns",
            "Removing rust from old tools",
            "Life in the Rust Belt",
            "Cargo cult science",
        ] {
            assert!(slugs(title, "").is_empty(), "{title}");
        }
        for (title, slug) in [
            ("A parser written in go", "golang"),
            ("Moving our services to Go", "golang"),
            ("Go’s panic and recover", "golang"),
            ("go 1.30 is out", "golang"),
            ("Why cargo build is slow", "rust"),
            ("cargo-mutants finds weak tests", "rust"),
            ("A react component library", "javascript"),
        ] {
            assert_eq!(slugs(title, ""), [slug], "{title}");
        }
        // Punctuation separates phrases, and one clear use is enough.
        assert_eq!(slugs("Learn Go. To begin, read this", ""), ["golang"]);
        assert_eq!(slugs("Ready to go? Try Go", ""), ["golang"]);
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
