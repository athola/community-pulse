//! Keyword-based topic extraction.

use crate::model::{Baseline, Post, Pulse};
use crate::pulse;
use crate::sense::{Otherwise, Sense};

use serde::{Deserialize, Serialize};

const MAX_TITLE_CHARS: usize = 1_000;
const MAX_CONTENT_CHARS: usize = 100_000;

/// A topic to look for in posts.
///
/// A post is about the topic if it contains one of the `keywords`, or one of the
/// `ambiguous` words in the right sense.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TopicDef {
    /// Identifies the topic in results.
    pub slug: String,
    /// Name to display.
    pub label: String,
    /// Words or phrases that always name the topic, matched whole and in any
    /// case. One that ends in `*` also matches longer words: `postgres*` finds
    /// "PostgreSQL". Blank ones are ignored.
    #[serde(default)]
    pub keywords: Vec<String>,
    /// Words that name the topic only in some contexts.
    #[serde(default)]
    pub ambiguous: Vec<Sense>,
}

/// The topics to look for in posts.
///
/// The default is a set of ten technology topics. Add your own with
/// [`with`](Self::with), or start from [`empty`](Self::empty):
///
/// ```
/// use community_pulse::{Baseline, Post, Topics};
///
/// let topics = Topics::default().with("zig", "Zig", ["zig", "ziglang"]);
/// let post = Post {
///     title: "Zig 1.0 is out".into(),
///     ..Post::default()
/// };
/// let pulse = topics.compute(&[post], &Baseline::new());
/// assert_eq!(pulse.topics[0].label, "Zig");
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Topics(Vec<TopicDef>);

impl Default for Topics {
    fn default() -> Self {
        Self(built_in())
    }
}

impl Topics {
    /// A set without the built-in topics.
    pub fn empty() -> Self {
        Self(Vec::new())
    }

    /// Adds a topic with keywords alone, or replaces the one with this `slug`.
    ///
    /// See [`TopicDef::keywords`] for how they match, and
    /// [`with_topic`](Self::with_topic) for words that have other meanings.
    #[must_use]
    pub fn with<K: Into<String>>(
        self,
        slug: impl Into<String>,
        label: impl Into<String>,
        keywords: impl IntoIterator<Item = K>,
    ) -> Self {
        self.with_topic(TopicDef {
            slug: slug.into(),
            label: label.into(),
            keywords: keywords.into_iter().map(Into::into).collect(),
            ambiguous: Vec::new(),
        })
    }

    /// Adds a topic, or replaces the one with the same slug.
    ///
    /// ```
    /// use community_pulse::{Sense, TopicDef, Topics};
    ///
    /// let topics = Topics::default().with_topic(TopicDef {
    ///     slug: "swift".into(),
    ///     label: "Swift".into(),
    ///     keywords: vec!["swiftui".into()],
    ///     ambiguous: vec![Sense {
    ///         word: "swift".into(),
    ///         topic_before: vec!["in".into(), "using".into()],
    ///         other_before: vec!["taylor".into()],
    ///         ..Sense::default()
    ///     }],
    /// });
    /// ```
    #[must_use]
    pub fn with_topic(mut self, mut topic: TopicDef) -> Self {
        for keyword in &mut topic.keywords {
            *keyword = keyword.trim().to_lowercase();
        }
        topic.keywords.retain(|k| !matches!(k.as_str(), "" | "*"));
        topic.ambiguous.iter_mut().for_each(Sense::normalize);
        topic.ambiguous.retain(|sense| !sense.word.is_empty());
        match self.0.iter_mut().find(|t| t.slug == topic.slug) {
            Some(existing) => *existing = topic,
            None => self.0.push(topic),
        }
        self
    }

    /// Finds these topics in `posts` and ranks them by pulse score.
    ///
    /// Ties keep the order in which topics first appear.
    pub fn compute(&self, posts: &[Post], baseline: &Baseline) -> Pulse {
        pulse::compute(self, posts, baseline)
    }

    /// Topics mentioned in a post, each at most once.
    pub(crate) fn extract(&self, title: &str, content: &str) -> impl Iterator<Item = &TopicDef> {
        let text = format!(
            "{}\n{}",
            truncate(title, MAX_TITLE_CHARS),
            truncate(content, MAX_CONTENT_CHARS)
        );
        let lowercase = text.to_lowercase();
        self.0.iter().filter(move |topic| {
            topic.keywords.iter().any(|k| mentions(&lowercase, k))
                || topic.ambiguous.iter().any(|sense| {
                    // The first check is cheap and rules out most posts.
                    mentions(&lowercase, &sense.word) && sense.found_in(&text)
                })
        })
    }
}

fn go() -> Vec<Sense> {
    vec![Sense {
        word: "go".into(),
        topic_before: words(&["in", "from", "using", "for", "pure"]),
        other_before: words(&[
            "pokemon", "pokémon", "let", "did", "it", "we", "you", "they", "i", "can", "could",
            "should", "would", "will", "won't", "must", "might", "don't", "didn't", "no",
        ]),
        other_after: words(&[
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
        ]),
        topic_after: words(&[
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
        ]),
        otherwise: Otherwise::TopicIfCapitalized,
    }]
}

fn rust() -> Vec<Sense> {
    vec![
        Sense {
            word: "rust".into(),
            topic_before: words(&[]),
            other_before: words(&["leaf", "prevent", "remove", "removing", "stem", "wheat"]),
            other_after: words(&[
                "belt", "bucket", "fungus", "movie", "proof", "removal", "remover", "shooting",
                "stains",
            ]),
            topic_after: words(&[]),
            otherwise: Otherwise::Topic,
        },
        Sense {
            word: "cargo".into(),
            topic_before: words(&[]),
            other_before: words(&[]),
            other_after: words(&[]),
            topic_after: words(&[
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
            ]),
            otherwise: Otherwise::Other,
        },
    ]
}

fn javascript() -> Vec<Sense> {
    vec![
        Sense {
            word: "react".into(),
            topic_before: words(&["from", "in", "using"]),
            other_before: words(&[
                "markets",
                "investors",
                "scientists",
                "experts",
                "people",
                "users",
            ]),
            other_after: words(&["to", "after", "angrily", "badly", "quickly"]),
            topic_after: words(&[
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
            ]),
            otherwise: Otherwise::TopicIfCapitalized,
        },
        Sense {
            word: "angular".into(),
            topic_before: words(&["in", "using"]),
            other_before: words(&[]),
            other_after: words(&[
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
            ]),
            topic_after: words(&["app", "apps", "component", "components", "framework"]),
            otherwise: Otherwise::TopicIfCapitalized,
        },
    ]
}

fn built_in() -> Vec<TopicDef> {
    vec![
        TopicDef {
            slug: "ai".into(),
            label: "AI / Machine Learning".into(),
            keywords: words(&[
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
            ]),
            ambiguous: Vec::new(),
        },
        TopicDef {
            slug: "rust".into(),
            label: "Rust".into(),
            keywords: words(&["rustlang", "rustc", "rustup", "crates.io", "cargo.toml"]),
            ambiguous: rust(),
        },
        TopicDef {
            slug: "python".into(),
            label: "Python".into(),
            keywords: words(&["python*", "django", "fastapi", "flask"]),
            ambiguous: Vec::new(),
        },
        TopicDef {
            slug: "javascript".into(),
            label: "JavaScript".into(),
            keywords: words(&[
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
            ]),
            ambiguous: javascript(),
        },
        TopicDef {
            slug: "golang".into(),
            label: "Go".into(),
            keywords: words(&["golang", "go1.*"]),
            ambiguous: go(),
        },
        TopicDef {
            slug: "database".into(),
            label: "Databases".into(),
            keywords: words(&["postgres*", "mysql", "sqlite*", "mongodb", "redis"]),
            ambiguous: Vec::new(),
        },
        TopicDef {
            slug: "cloud".into(),
            label: "Cloud / Infrastructure".into(),
            keywords: words(&["aws", "azure", "gcp", "kubernetes", "k8s", "docker*"]),
            ambiguous: Vec::new(),
        },
        TopicDef {
            slug: "security".into(),
            label: "Security".into(),
            keywords: words(&[
                "security",
                "cybersecurity",
                "infosec",
                "vulnerability",
                "vulnerabilities",
                "cve-*",
                "exploit*",
                "breach*",
            ]),
            ambiguous: Vec::new(),
        },
        TopicDef {
            slug: "startup".into(),
            label: "Startups".into(),
            keywords: words(&[
                "startup*",
                "founder",
                "founders",
                "cofounder*",
                "yc",
                "y combinator",
                "funding",
                "series a",
            ]),
            ambiguous: Vec::new(),
        },
        TopicDef {
            slug: "open-source".into(),
            label: "Open Source".into(),
            keywords: words(&[
                "open source",
                "open-source",
                "opensource",
                "github",
                "gitlab",
                "foss",
            ]),
            ambiguous: Vec::new(),
        },
    ]
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|&word| word.into()).collect()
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

    fn slugs(title: &str, content: &str) -> Vec<String> {
        let topics = Topics::default();
        let found = topics.extract(title, content);
        found.map(|t| t.slug.clone()).collect()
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
