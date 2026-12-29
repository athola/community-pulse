//! Decides whether an ambiguous word names a technology, from its neighbours.
//!
//! The rules form a decision list: the first that applies decides. A word right
//! beside the ambiguous one is the strongest evidence of its meaning (Yarowsky
//! 1995, <https://aclanthology.org/P95-1026>).

pub(crate) struct Sense {
    /// The ambiguous word, in lowercase.
    pub word: &'static str,
    /// Words just before it that show it is the technology.
    pub tech_before: &'static [&'static str],
    /// Words just before it that show it is not.
    pub other_before: &'static [&'static str],
    /// Words just after it that show it is not.
    pub other_after: &'static [&'static str],
    /// Words just after it that show it is the technology.
    pub tech_after: &'static [&'static str],
    /// What to assume when no neighbour decides.
    pub otherwise: Otherwise,
}

#[derive(Clone, Copy)]
pub(crate) enum Otherwise {
    Tech,
    TechIfCapitalized,
    NotTech,
}

impl Sense {
    /// Whether any use of the word in `text` means the technology.
    pub fn found_in(&self, text: &str) -> bool {
        let words: Vec<Word> = words(text).collect();
        words.iter().enumerate().any(|(i, word)| {
            word.is(self.word) && {
                let before = i.checked_sub(1).map(|b| &words[b]);
                let before = before.filter(|b| b.adjoins(word, text));
                let after = words.get(i + 1).filter(|a| word.adjoins(a, text));
                self.is_tech(text, word, before, after)
            }
        })
    }

    fn is_tech(
        &self,
        text: &str,
        word: &Word,
        before: Option<&Word>,
        after: Option<&Word>,
    ) -> bool {
        let any = |neighbour: Option<&Word>, list: &[&str]| {
            neighbour.is_some_and(|n| list.iter().any(|entry| n.is(entry)))
        };
        // "Go-to" and "go-ahead" are single words, whatever comes before them.
        let compound = after.filter(|a| word.hyphenated(a, text));
        if any(compound, self.other_after) {
            false
        } else if any(before, self.tech_before) {
            true
        } else if any(before, self.other_before) || any(after, self.other_after) {
            false
        } else if any(after, self.tech_after) || after.is_some_and(|a| a.is_version(text)) {
            true
        } else {
            match self.otherwise {
                Otherwise::Tech => true,
                Otherwise::TechIfCapitalized => word.is_capitalized(),
                Otherwise::NotTech => false,
            }
        }
    }
}

struct Word<'a> {
    text: &'a str,
    /// Lowercase, without a possessive "'s".
    stem: String,
    start: usize,
}

impl Word<'_> {
    fn is(&self, lowercase: &str) -> bool {
        self.stem == lowercase
    }

    /// "Go", but not "go" or "GO".
    fn is_capitalized(&self) -> bool {
        self.text.starts_with(char::is_uppercase)
            && !self.text.chars().skip(1).any(char::is_uppercase)
    }

    /// "1.30", but not "100" as in "go 100% renewable".
    fn is_version(&self, text: &str) -> bool {
        let digit = |s: &str| s.starts_with(|c: char| c.is_ascii_digit());
        let rest = &text[self.start + self.text.len()..];
        digit(self.text) && rest.strip_prefix('.').is_some_and(digit)
    }

    fn gap<'t>(&self, next: &Word, text: &'t str) -> &'t str {
        &text[self.start + self.text.len()..next.start]
    }

    fn hyphenated(&self, next: &Word, text: &str) -> bool {
        self.gap(next, text) == "-"
    }

    /// Only spaces or a hyphen lie between them: other punctuation ends a phrase.
    fn adjoins(&self, next: &Word, text: &str) -> bool {
        self.hyphenated(next, text) || self.gap(next, text).chars().all(|c| c == ' ')
    }
}

/// Runs of letters, digits and inner apostrophes.
fn words(text: &str) -> impl Iterator<Item = Word<'_>> {
    let mut rest = 0;
    std::iter::from_fn(move || {
        let in_word = |c: char| c.is_alphanumeric() || matches!(c, '\'' | '’');
        let start = rest + text[rest..].find(char::is_alphanumeric)?;
        let end = text[start..]
            .find(|c| !in_word(c))
            .map_or(text.len(), |length| start + length);
        rest = end;
        let word = text[start..end].trim_end_matches(['\'', '’']);
        let lowercase = word.to_lowercase().replace('’', "'");
        Some(Word {
            text: word,
            stem: lowercase.strip_suffix("'s").unwrap_or(&lowercase).into(),
            start,
        })
    })
}
