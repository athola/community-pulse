//! Keyword-based topic extraction.

use crate::model::{Baseline, Post, Pulse};
use crate::pulse;
use crate::sense::{self, Otherwise, Sense};

use std::fmt;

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
    /// "PostgreSQL". Those without a letter or digit are ignored.
    #[serde(default)]
    pub keywords: Vec<String>,
    /// Words that name the topic only in some contexts.
    #[serde(default)]
    pub ambiguous: Vec<Sense>,
}

impl TopicDef {
    /// Checks for mistakes that would keep the topic, or one of its words, from
    /// ever being found. [`Topics::with_topic`] ignores such words.
    ///
    /// The slug must be of lowercase letters, digits and hyphens, so that "Rust"
    /// does not become a second topic beside "rust".
    pub fn validate(&self) -> Result<(), InvalidTopic> {
        let wrong = |problem: String| Err(InvalidTopic(problem));
        let slug = &self.slug;
        let in_slug =
            |c: char| c == '-' || c.is_numeric() || (c.is_alphabetic() && !c.is_uppercase());
        if slug.is_empty() || !slug.chars().all(in_slug) {
            return wrong(format!(
                "slug {slug:?} is not of lowercase letters, digits and hyphens"
            ));
        }
        if self.label.trim().is_empty() {
            return wrong(format!("topic {slug:?} has no label"));
        }
        if self.keywords.is_empty() && self.ambiguous.is_empty() {
            return wrong(format!("topic {slug:?} has no words to look for"));
        }
        if let Some(keyword) = self.keywords.iter().find(|k| !is_keyword(k)) {
            return wrong(format!(
                "topic {slug:?}: keyword {keyword:?} matches nothing"
            ));
        }
        let mut words = self.ambiguous.iter().flat_map(Sense::words);
        if let Some(word) = words.find(|w| !sense::is_word(w)) {
            return wrong(format!("topic {slug:?}: {word:?} is not a single word"));
        }
        Ok(())
    }
}

/// What is wrong with a [`TopicDef`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidTopic(String);

impl fmt::Display for InvalidTopic {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InvalidTopic {}

fn is_keyword(keyword: &str) -> bool {
    let word = keyword.trim();
    let word = word.strip_suffix('*').unwrap_or(word);
    word.contains(char::is_alphanumeric) && !word.contains('*')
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
        built_in().into_iter().fold(Self::empty(), Self::with_topic)
    }
}

impl Topics {
    /// A set without the built-in topics.
    pub fn empty() -> Self {
        Self(Vec::new())
    }

    /// The topic with this slug. Change a copy to extend a built-in topic:
    ///
    /// ```
    /// use community_pulse::Topics;
    ///
    /// let topics = Topics::default();
    /// let mut javascript = topics.get("javascript").unwrap().clone();
    /// javascript.keywords.push("svelte".into());
    /// let topics = topics.with_topic(javascript);
    /// ```
    pub fn get(&self, slug: &str) -> Option<&TopicDef> {
        self.0.iter().find(|topic| topic.slug == slug)
    }

    /// Slugs in the order in which the topics were added.
    pub fn slugs(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(|topic| topic.slug.as_str())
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
            ..TopicDef::default()
        })
    }

    /// Adds a topic, or replaces the one with the same slug.
    ///
    /// Words that cannot match are ignored. [`TopicDef::validate`] reports them.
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
    ///     ..TopicDef::default()
    /// });
    /// ```
    #[must_use]
    pub fn with_topic(mut self, mut topic: TopicDef) -> Self {
        for keyword in &mut topic.keywords {
            *keyword = sense::normalize(keyword.trim());
        }
        topic.keywords.retain(|keyword| is_keyword(keyword));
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
        let normalized = sense::normalize(&text);
        self.0.iter().filter(move |topic| {
            topic.keywords.iter().any(|k| mentions(&normalized, k))
                || topic.ambiguous.iter().any(|sense| {
                    // The first check is cheap and rules out most posts.
                    mentions(&normalized, &sense.word) && sense.found_in(&text)
                })
        })
    }
}

fn go() -> Vec<Sense> {
    vec![Sense {
        word: "go".into(),
        topic_before: list("in, from, using, for, pure"),
        other_before: list(
            "pokemon, pokémon, let, did, it, we, you, they, i, can, could, should, \
                would, will, won't, must, might, don't, didn't, no",
        ),
        other_after: list(
            "to, ahead, away, back, beyond, bankrupt, broke, brrr, brrrr, dark, \
                down, east, extinct, far, free, global, green, home, into, live, \
                mainstream, missing, north, nowhere, off, offline, out, private, \
                public, rogue, silent, south, the, through, up, viral, west, wild, \
                wrong, grandmaster, ai",
        ),
        topic_after: list(
            "api, app, apps, binary, code, compiler, developer, developers, lang, \
                library, module, modules, package, packages, program, programs, \
                runtime, sdk, server, service, toolchain",
        ),
        otherwise: Otherwise::TopicIfCapitalized,
    }]
}

fn rust() -> Vec<Sense> {
    vec![
        Sense {
            word: "rust".into(),
            topic_before: Vec::new(),
            other_before: list("leaf, prevent, remove, removing, stem, wheat"),
            other_after: list(
                "belt, bucket, fungus, movie, proof, removal, remover, shooting, stains",
            ),
            topic_after: Vec::new(),
            otherwise: Otherwise::Topic,
        },
        Sense {
            word: "cargo".into(),
            topic_before: Vec::new(),
            other_before: Vec::new(),
            other_after: Vec::new(),
            topic_after: list(
                "audit, build, clippy, crate, crates, dist, doc, features, fmt, install, \
                lock, mutants, nextest, plugin, publish, registry, run, semver, \
                subcommand, test, toml, workspace, workspaces",
            ),
            otherwise: Otherwise::Other,
        },
    ]
}

fn javascript() -> Vec<Sense> {
    vec![
        Sense {
            word: "react".into(),
            topic_before: list("from, in, using"),
            other_before: list("markets, investors, scientists, experts, people, users"),
            other_after: list("to, after, angrily, badly, quickly"),
            topic_after: list(
                "app, apps, component, components, framework, hook, hooks, library, \
                native, query, router, server, ui",
            ),
            otherwise: Otherwise::TopicIfCapitalized,
        },
        Sense {
            word: "angular".into(),
            topic_before: list("in, using"),
            other_before: Vec::new(),
            other_after: list(
                "acceleration, diameter, displacement, distance, frequency, momentum, \
                position, resolution, size, velocity",
            ),
            topic_after: list("app, apps, component, components, framework"),
            otherwise: Otherwise::TopicIfCapitalized,
        },
    ]
}

fn security() -> Vec<Sense> {
    vec![Sense {
        word: "security".into(),
        other_before: list("social, national, homeland, food, border, energy, job, financial, un"),
        other_after: list("council, guard, guards, deposit, deposits, forces"),
        otherwise: Otherwise::Topic,
        ..Sense::default()
    }]
}

fn startups() -> Vec<Sense> {
    let crimes_and_deaths = "arrested, charged, convicted, dead, died, dies, jailed, sentenced";
    let founder = |word: &str| Sense {
        word: word.into(),
        other_after: list(crimes_and_deaths),
        otherwise: Otherwise::Topic,
        ..Sense::default()
    };
    let public = "campaign, federal, government, grant, military, nih, nsf, public, research, \
                  school, science, state";
    vec![
        founder("founder"),
        founder("founders"),
        Sense {
            word: "funding".into(),
            other_before: list(public),
            other_after: list("bill, cut, cuts, freeze"),
            otherwise: Otherwise::Topic,
            ..Sense::default()
        },
    ]
}

fn built_in() -> Vec<TopicDef> {
    vec![
        TopicDef {
            slug: "ai".into(),
            label: "AI / Machine Learning".into(),
            keywords: list(
                "ai, openai, genai, artificial intelligence, machine learning, ml, llm*, \
                gpt*, chatgpt*, claude",
            ),
            ambiguous: Vec::new(),
        },
        TopicDef {
            slug: "rust".into(),
            label: "Rust".into(),
            keywords: list("rustlang, rustc, rustup, crates.io, cargo.toml"),
            ambiguous: rust(),
        },
        TopicDef {
            slug: "python".into(),
            label: "Python".into(),
            keywords: list("python*, django, fastapi, flask"),
            ambiguous: Vec::new(),
        },
        TopicDef {
            slug: "javascript".into(),
            label: "JavaScript".into(),
            keywords: list(
                "javascript, typescript, node.js, nodejs, react.js, reactjs, \
                react native, vue, vue.js, vuejs, angularjs",
            ),
            ambiguous: javascript(),
        },
        TopicDef {
            slug: "golang".into(),
            label: "Go".into(),
            keywords: list("golang, go1.*"),
            ambiguous: go(),
        },
        TopicDef {
            slug: "database".into(),
            label: "Databases".into(),
            keywords: list("postgres*, mysql, sqlite*, mongodb, redis"),
            ambiguous: Vec::new(),
        },
        TopicDef {
            slug: "cloud".into(),
            label: "Cloud / Infrastructure".into(),
            keywords: list("aws, azure, gcp, kubernetes, k8s, docker*"),
            ambiguous: Vec::new(),
        },
        TopicDef {
            slug: "security".into(),
            label: "Security".into(),
            keywords: list(
                "cybersecurity, infosec, vulnerability, vulnerabilities, cve-*, \
                exploit*, breach*",
            ),
            ambiguous: security(),
        },
        TopicDef {
            slug: "startup".into(),
            label: "Startups".into(),
            keywords: list("startup*, cofounder*, yc, y combinator, series a"),
            ambiguous: startups(),
        },
        TopicDef {
            slug: "open-source".into(),
            label: "Open Source".into(),
            keywords: list("open source, open-source, opensource, github, gitlab, foss"),
            ambiguous: Vec::new(),
        },
    ]
}

fn list(entries: &str) -> Vec<String> {
    entries.split(", ").map(Into::into).collect()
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

    /// Written out again, so that a word cannot be lost by accident.
    #[test]
    fn every_built_in_word_is_used() {
        for (slug, phrases) in [
            (
                "golang",
                "golang, go1.9, in go, from go, using go, for go, pure go, go api, go app, go \
                 apps, go binary, go code, go compiler, go developer, go developers, go lang, \
                 go library, go module, go modules, go package, go packages, go program, go \
                 programs, go runtime, go sdk, go server, go service, go toolchain, Go",
            ),
            (
                "rust",
                "rustlang, rustc, rustup, crates.io, cargo.toml, cargo audit, cargo build, \
                 cargo clippy, cargo crate, cargo crates, cargo dist, cargo doc, cargo \
                 features, cargo fmt, cargo install, cargo lock, cargo mutants, cargo \
                 nextest, cargo plugin, cargo publish, cargo registry, cargo run, cargo \
                 semver, cargo subcommand, cargo test, cargo toml, cargo workspace, cargo \
                 workspaces, rust",
            ),
            (
                "javascript",
                "javascript, typescript, node.js, nodejs, react.js, reactjs, react native, \
                 vue, vue.js, vuejs, angularjs, from react, in react, using react, react app, \
                 react apps, react component, react components, react framework, react hook, \
                 react hooks, react library, react native, react query, react router, react \
                 server, react ui, in angular, using angular, angular app, angular apps, \
                 angular component, angular components, angular framework, React, Angular",
            ),
            (
                "ai",
                "ai, openai, genai, artificial intelligence, machine learning, ml, llm9, \
                 gpt9, chatgpt9, claude",
            ),
            ("python", "python9, django, fastapi, flask"),
            ("database", "postgres9, mysql, sqlite9, mongodb, redis"),
            ("cloud", "aws, azure, gcp, kubernetes, k8s, docker9"),
            (
                "security",
                "cybersecurity, infosec, vulnerability, vulnerabilities, cve-9, exploit9, \
                 breach9, security",
            ),
            (
                "startup",
                "startup9, cofounder9, yc, y combinator, series a, founder, founders, funding",
            ),
            (
                "open-source",
                "open source, open-source, opensource, github, gitlab, foss",
            ),
        ] {
            for phrase in phrases.split(", ") {
                assert_eq!(slugs(phrase, ""), [slug], "{phrase}");
            }
        }
        for (slug, phrases) in [
            (
                "golang",
                "pokemon Go, pokémon Go, let Go, did Go, it Go, we Go, you Go, they Go, i Go, \
                 can Go, could Go, should Go, would Go, will Go, won't Go, must Go, might Go, \
                 don't Go, didn't Go, no Go, Go to, Go ahead, Go away, Go back, Go beyond, Go \
                 bankrupt, Go broke, Go brrr, Go brrrr, Go dark, Go down, Go east, Go \
                 extinct, Go far, Go free, Go global, Go green, Go home, Go into, Go live, Go \
                 mainstream, Go missing, Go north, Go nowhere, Go off, Go offline, Go out, Go \
                 private, Go public, Go rogue, Go silent, Go south, Go the, Go through, Go \
                 up, Go viral, Go west, Go wild, Go wrong, Go grandmaster, Go ai",
            ),
            (
                "rust",
                "leaf Rust, prevent Rust, remove Rust, removing Rust, stem Rust, wheat Rust, \
                 Rust belt, Rust bucket, Rust fungus, Rust movie, Rust proof, Rust removal, \
                 Rust remover, Rust shooting, Rust stains, Cargo",
            ),
            (
                "javascript",
                "markets React, investors React, scientists React, experts React, people \
                 React, users React, React to, React after, React angrily, React badly, React \
                 quickly, Angular acceleration, Angular diameter, Angular displacement, \
                 Angular distance, Angular frequency, Angular momentum, Angular position, \
                 Angular resolution, Angular size, Angular velocity",
            ),
            (
                "security",
                "social security, national security, homeland security, food security, border \
                 security, energy security, job security, financial security, un security, \
                 security council, security guard, security guards, security deposit, \
                 security deposits, security forces",
            ),
            (
                "startup",
                "founder arrested, founder charged, founder convicted, founder dead, founder \
                 died, founder dies, founder jailed, founder sentenced, founders arrested, \
                 founders charged, founders convicted, founders dead, founders died, founders \
                 dies, founders jailed, founders sentenced, campaign funding, federal \
                 funding, government funding, grant funding, military funding, nih funding, \
                 nsf funding, public funding, research funding, school funding, science \
                 funding, state funding, funding bill, funding cut, funding cuts, funding \
                 freeze",
            ),
        ] {
            for phrase in phrases.split(", ") {
                assert!(!slugs(phrase, "").contains(&slug.into()), "{phrase}");
            }
        }
    }

    #[test]
    fn built_in_topics_are_valid() {
        for topic in built_in() {
            assert_eq!(topic.validate(), Ok(()));
        }
    }

    #[test]
    fn the_title_and_the_text_are_separate_phrases() {
        // Neither "Pokémon Go" nor "machine learning".
        assert_eq!(slugs("Pokémon", "Go"), ["golang"]);
        assert!(slugs("The sewing machine", "learning to sew").is_empty());
        for title in [
            "written in\nGo",
            "Pokémon\nGo",
            "“Go”",
            "‘Go’",
            "'Go'",
            "\"Go\"",
        ] {
            assert_eq!(slugs(title, ""), ["golang"], "{title}");
        }
        assert!(slugs("‘Let Go’", "").is_empty());
    }

    #[test]
    fn a_number_after_go_is_a_version_only_if_it_looks_like_one() {
        for title in ["go 1.30", "go 1.30.2, released", "go 1.30."] {
            assert_eq!(slugs(title, ""), ["golang"], "{title}");
        }
        for title in [
            "Prices go 3.5% up",
            "Tests go 1.5x faster",
            "go 100 miles",
            "go 1. Start",
        ] {
            assert!(slugs(title, "").is_empty(), "{title}");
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
