//! Decides whether an ambiguous word names a topic, from its neighbours.
//!
//! The rules form a decision list: the first that applies decides. A word right
//! beside the ambiguous one is the strongest evidence of its meaning (Yarowsky
//! 1995, <https://aclanthology.org/P95-1026>).

use serde::{Deserialize, Serialize};

/// An ambiguous word that names a topic only in some contexts.
///
/// The first of these that applies decides what the word means:
///
/// 1. It is joined by a hyphen to a word in `other_after`: something else.
/// 2. It follows a word in `topic_before`: the topic.
/// 3. It follows a word in `other_before`, or comes before one in `other_after`:
///    something else.
/// 4. It comes before a word in `topic_after`, or a version such as 1.30: the
///    topic.
/// 5. None of these: `otherwise` decides.
///
/// Each entry is a single word, in any case. A final `'s` makes no difference,
/// here or in posts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sense {
    /// The ambiguous word.
    pub word: String,
    /// Words just before it that show it is the topic, as in "written *in* go".
    #[serde(default)]
    pub topic_before: Vec<String>,
    /// Words just before it that show it is not, as in "*let* go".
    #[serde(default)]
    pub other_before: Vec<String>,
    /// Words just after it that show it is not, as in "go *home*".
    #[serde(default)]
    pub other_after: Vec<String>,
    /// Words just after it that show it is the topic, as in "go *compiler*".
    #[serde(default)]
    pub topic_after: Vec<String>,
    /// What to assume when no neighbour decides.
    #[serde(default)]
    pub otherwise: Otherwise,
}

/// What an ambiguous word means when its neighbours do not tell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Otherwise {
    /// The topic.
    Topic,
    /// The topic if written like "Go", but not like "go" or "GO".
    #[default]
    TopicIfCapitalized,
    /// Something else.
    Other,
}

impl Sense {
    /// The ambiguous word and all neighbours.
    pub(crate) fn words(&self) -> impl Iterator<Item = &String> {
        let neighbours = [
            &self.topic_before,
            &self.other_before,
            &self.other_after,
            &self.topic_after,
        ];
        [&self.word]
            .into_iter()
            .chain(neighbours.into_iter().flatten())
    }

    /// Puts all words in the form of [`Word::stem`].
    pub(crate) fn normalize(&mut self) {
        let neighbours = [
            &mut self.topic_before,
            &mut self.other_before,
            &mut self.other_after,
            &mut self.topic_after,
        ];
        for word in neighbours.into_iter().flatten().chain([&mut self.word]) {
            *word = stem(word.trim());
        }
    }

    /// Whether any use of the word in `text` means the topic.
    pub(crate) fn found_in(&self, text: &str) -> bool {
        let words: Vec<Word> = words(text).collect();
        words.iter().enumerate().any(|(i, word)| {
            word.stem == self.word && {
                let before = i.checked_sub(1).map(|b| &words[b]);
                let before = before.filter(|_| word.adjoins_last());
                let after = words.get(i + 1).filter(|a| a.adjoins_last());
                self.is_topic(word, before, after)
            }
        })
    }

    fn is_topic(&self, word: &Word, before: Option<&Word>, after: Option<&Word>) -> bool {
        let any = |neighbour: Option<&Word>, list: &[String]| {
            neighbour.is_some_and(|n| list.contains(&n.stem))
        };
        // "Go-to" and "go-ahead" are single words, whatever comes before them.
        let compound = after.filter(|a| a.gap == "-");
        if any(compound, &self.other_after) {
            false
        } else if any(before, &self.topic_before) {
            true
        } else if any(before, &self.other_before) || any(after, &self.other_after) {
            false
        } else if any(after, &self.topic_after) || after.is_some_and(Word::is_version) {
            true
        } else {
            match self.otherwise {
                Otherwise::Topic => true,
                Otherwise::TopicIfCapitalized => word.is_capitalized(),
                Otherwise::Other => false,
            }
        }
    }
}

struct Word<'a> {
    /// What lies between the last word and this one.
    gap: &'a str,
    text: &'a str,
    /// What follows it, to the end of the text.
    rest: &'a str,
    /// The form to compare, as [`stem`] gives it.
    stem: String,
}

impl Word<'_> {
    /// "Go", but not "go" or "GO".
    fn is_capitalized(&self) -> bool {
        self.text.starts_with(char::is_uppercase)
            && !self.text.chars().skip(1).any(char::is_uppercase)
    }

    /// "1.30", but not "100", "3.5%" or "1.5x", as in "prices go 3.5% up".
    fn is_version(&self) -> bool {
        let digit = |c: char| c.is_ascii_digit();
        let minor = self.rest.strip_prefix('.').filter(|m| m.starts_with(digit));
        self.text.starts_with(digit)
            && minor.is_some_and(|minor| {
                let after = minor.trim_start_matches(|c| digit(c) || c == '.');
                !after.starts_with(['%', 'x', 'X'])
            })
    }

    /// Only spaces or a hyphen lie between them: other punctuation ends a phrase.
    fn adjoins_last(&self) -> bool {
        self.gap == "-" || self.gap.chars().all(|c| c == ' ')
    }
}

/// Lowercase and with straight apostrophes, so that spellings compare equal.
pub(crate) fn normalize(text: &str) -> String {
    text.to_lowercase().replace('’', "'")
}

/// A single word as it is compared: normalized, and without a final "'s".
fn stem(word: &str) -> String {
    let mut word = normalize(word);
    if let Some(stem) = word.strip_suffix("'s") {
        word.truncate(stem.len());
    }
    word
}

/// Whether posts can contain `entry` as one word.
pub(crate) fn is_word(entry: &str) -> bool {
    let entry = entry.trim();
    words(entry).next().is_some_and(|word| word.text == entry)
}

/// Runs of letters, digits and inner apostrophes.
fn words(text: &str) -> impl Iterator<Item = Word<'_>> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let in_word = |c: char| c.is_alphanumeric() || matches!(c, '\'' | '’');
        let (gap, from_word) = rest.split_at(rest.find(char::is_alphanumeric)?);
        let end = from_word.find(|c| !in_word(c)).unwrap_or(from_word.len());
        let word = from_word[..end].trim_end_matches(['\'', '’']);
        rest = &from_word[word.len()..];
        Some(Word {
            gap,
            text: word,
            rest,
            stem: stem(word),
        })
    })
}
