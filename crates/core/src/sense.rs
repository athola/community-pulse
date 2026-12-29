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
                self.is_tech(word, before, after)
            }
        })
    }

    fn is_tech(&self, word: &Word, before: Option<&Word>, after: Option<&Word>) -> bool {
        let any = |neighbour: Option<&Word>, list: &[&str]| {
            neighbour.is_some_and(|n| list.iter().any(|entry| n.is(entry)))
        };
        if any(before, self.tech_before) {
            true
        } else if any(before, self.other_before) || any(after, self.other_after) {
            false
        } else if any(after, self.tech_after) || after.is_some_and(Word::is_number) {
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

    fn is_number(&self) -> bool {
        self.text.starts_with(|c: char| c.is_ascii_digit())
    }

    /// Only spaces or a hyphen lie between them: other punctuation ends a phrase.
    fn adjoins(&self, next: &Word, text: &str) -> bool {
        let gap = &text[self.start + self.text.len()..next.start];
        gap == "-" || gap.chars().all(|c| c == ' ')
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
