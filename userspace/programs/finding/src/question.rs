// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person types to find files, as a model.
//!
//! `annual tax kind:document changed:week -draft "due in april"`: each
//! word has to be there, words between quotes one after the other, and a
//! minus says what must not be there. `kind:`, `changed:` and `size:` say
//! what else is true of the file; the buttons under a search box set the
//! same fields. What only looks like one of those (`re:plan`,
//! `size:small`) is a word: nothing that is typed is wrong.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::class::{Class, ending};
use crate::letters::Part;
use crate::names::plain;
use crate::sizes::Sizes;
use crate::when::When;

/// How many words of a question count.
pub const WORDS_MOST: usize = 16;

/// How many bytes of what is typed count.
pub const TYPED_MOST: usize = 1024;

/// Which files are asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Question {
    /// The words, in the order they were typed.
    pub words: Vec<Word>,
    /// The kinds, of which a file has to be one; any where there are none.
    pub kinds: Vec<Kind>,
    /// The kinds it must not be of.
    pub not_kinds: Vec<Kind>,
    /// When it was changed.
    pub changed: Option<When>,
    /// Its size.
    pub size: Option<Sizes>,
}

/// A word of a question.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Word {
    /// As it was typed, without the signs around it.
    pub text: String,
    /// Whether it stood in quotes: these very words, one after the other.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exact: bool,
    /// Whether it must not be there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not: bool,
}

/// A kind of file.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// All files that are for this.
    Class(Class),
    /// Files with this ending, in small letters.
    Ending(String),
}

impl Kind {
    fn read(word: &str) -> Option<Kind> {
        if let Some(class) = Class::read(word) {
            return Some(Kind::Class(class));
        }
        let ending = word.strip_prefix('.').unwrap_or(word);
        let plain = (1..=16).contains(&ending.len())
            && ending.bytes().all(|byte| byte.is_ascii_alphanumeric());
        plain.then(|| Kind::Ending(ending.to_owned()))
    }

    /// Whether a file of this name and class is of it.
    #[must_use]
    pub fn holds(&self, name: &str, class: Class) -> bool {
        match self {
            Kind::Class(one) => *one == class,
            Kind::Ending(one) => {
                class != Class::Folder
                    && ending(name).is_some_and(|it| it.eq_ignore_ascii_case(one))
            }
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Kind::Class(class) => f.write_str(class.word()),
            Kind::Ending(ending) => f.write_str(ending),
        }
    }
}

/// What a question says of files beside their words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// `kind:`, with a minus too.
    Kind,
    /// `changed:`.
    Changed,
    /// `size:`.
    Size,
}

/// A piece of what is typed: what is between two spaces, or quotes.
struct Piece<'a> {
    text: &'a str,
    exact: bool,
    not: bool,
}

/// The next piece of `typed`, which is left without it.
fn next_piece<'a>(typed: &mut &'a str) -> Option<Piece<'a>> {
    let rest = typed.trim_start();
    if rest.is_empty() {
        return None;
    }
    let (not, after) = match rest.strip_prefix('-') {
        Some(after) if !after.is_empty() && !after.starts_with(char::is_whitespace) => {
            (true, after)
        }
        _ => (false, rest),
    };
    if let Some(quoted) = after.strip_prefix('"') {
        // Quotes that are not closed yet go to the end: a person who types
        // sees what they will find.
        let (text, rest) = quoted.split_once('"').unwrap_or((quoted, ""));
        *typed = rest;
        return Some(Piece { text, exact: true, not });
    }
    let end = after.find(char::is_whitespace).unwrap_or(after.len());
    let (text, rest) = after.split_at(end);
    *typed = rest;
    Some(Piece { text, exact: false, not })
}

impl Question {
    /// What `typed` asks for.
    #[must_use]
    pub fn read(typed: &str) -> Question {
        let mut question = Question::default();
        let mut typed = &typed[..typed.floor_char_boundary(TYPED_MOST)];
        while let Some(piece) = next_piece(&mut typed) {
            let field = piece.text.split_once(':').filter(|_| !piece.exact);
            let taken = field.is_some_and(|(key, value)| question.field(key, value, piece.not));
            // Signs that nobody sees, as a soft hyphen, are no word.
            let is_word = !taken && !plain(piece.text).is_empty();
            if is_word && question.words.len() < WORDS_MOST {
                let text = piece.text.trim().to_owned();
                question.words.push(Word { text, exact: piece.exact, not: piece.not });
            }
        }
        question
    }

    /// `typed` without what it says of `field`, for a button that says it
    /// from now on.
    #[must_use]
    pub fn typed_without(typed: &str, field: Field) -> String {
        let mut rest = typed;
        let mut kept: Vec<&str> = Vec::new();
        loop {
            let before = rest.trim_start();
            let Some(piece) = next_piece(&mut rest) else { break };
            let mut one = Question::default();
            let says = piece.text.split_once(':').filter(|_| !piece.exact);
            let taken = says.is_some_and(|(key, value)| one.field(key, value, piece.not));
            let is_it = match field {
                Field::Kind => !(one.kinds.is_empty() && one.not_kinds.is_empty()),
                Field::Changed => one.changed.is_some(),
                Field::Size => one.size.is_some(),
            };
            if !(taken && is_it) {
                kept.push(&before[..before.len() - rest.len()]);
            }
        }
        kept.join(" ")
    }

    /// Takes `key:value` for one of the fields, if it is one.
    fn field(&mut self, key: &str, value: &str, not: bool) -> bool {
        let value = value.to_lowercase();
        match key.to_ascii_lowercase().as_str() {
            "kind" => {
                let kinds: Option<Vec<Kind>> = value.split(',').map(Kind::read).collect();
                let Some(kinds) = kinds else { return false };
                let list = if not { &mut self.not_kinds } else { &mut self.kinds };
                for kind in kinds {
                    if !list.contains(&kind) && list.len() < WORDS_MOST {
                        list.push(kind);
                    }
                }
                true
            }
            "changed" if !not => {
                let when = When::read(&value);
                self.changed = when.or(self.changed);
                when.is_some()
            }
            "size" if !not => {
                let sizes = Sizes::read(&value);
                self.size = sizes.or(self.size);
                sizes.is_some()
            }
            _ => false,
        }
    }

    /// Whether it asks for nothing, and so for no file.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.wanted().next().is_none()
            && self.kinds.is_empty()
            && self.changed.is_none()
            && self.size.is_none()
    }

    /// The words that have to be there. A sign that stands alone is one
    /// only where nothing else was typed: "R & D" asks for two words.
    pub fn wanted(&self) -> impl Iterator<Item = &Word> {
        let wanted = || self.words.iter().filter(|word| !word.not);
        let letters = wanted().any(Word::has_letters);
        wanted().filter(move |word| !letters || word.has_letters())
    }

    /// Whether it asks for what is large, and for no words: then the largest
    /// files stand first.
    #[must_use]
    pub fn is_for_large(&self) -> bool {
        let has_no_end = |size: Sizes| size.least > 0 && size.most == u64::MAX;
        self.size.is_some_and(has_no_end) && self.wanted().next().is_none()
    }

    /// Whether it asks for something hidden, as `.profile` does.
    #[must_use]
    pub fn finds_hidden(&self) -> bool {
        self.wanted().any(|word| word.text.starts_with('.'))
    }

    /// The words that must not be there.
    pub fn unwanted(&self) -> impl Iterator<Item = &Word> {
        self.words.iter().filter(|word| word.not)
    }

    /// What is asked for but the words: whether a file fits it that has
    /// this name, class, size and time of its last change, in seconds from
    /// 1970. `now` is the moment the days count from.
    #[must_use]
    pub fn fits(&self, now: i64) -> Fits<'_> {
        Fits { question: self, span: self.changed.map(|when| when.span(now)) }
    }
}

/// What is asked for but the words, at one moment.
#[derive(Clone, Copy, Debug)]
pub struct Fits<'a> {
    question: &'a Question,
    span: Option<crate::when::Span>,
}

impl Fits<'_> {
    /// Whether every file fits.
    #[must_use]
    pub fn all(&self) -> bool {
        let Question { kinds, not_kinds, size, .. } = self.question;
        kinds.is_empty() && not_kinds.is_empty() && size.is_none() && self.span.is_none()
    }

    /// Whether a file of this class, size and second of its last change
    /// fits. A folder has no size, so none fits a question for one. `name`
    /// is asked for only where the question names an ending.
    pub fn holds<'n>(
        &self,
        (class, size, changed): (Class, u64, i64),
        name: impl FnOnce() -> &'n str,
    ) -> bool {
        let Question { kinds, not_kinds, size: sizes, .. } = self.question;
        if self.span.is_some_and(|span| !span.holds(changed))
            || sizes.is_some_and(|sizes| class == Class::Folder || !sizes.holds(size))
        {
            return false;
        }
        if kinds.is_empty() && not_kinds.is_empty() {
            return true;
        }
        let by_ending = |kind: &Kind| matches!(kind, Kind::Ending(_));
        let name = if kinds.iter().chain(not_kinds).any(by_ending) { name() } else { "" };
        let is = |kind: &Kind| kind.holds(name, class);
        (kinds.is_empty() || kinds.iter().any(is)) && !not_kinds.iter().any(is)
    }
}

impl Word {
    fn has_letters(&self) -> bool {
        self.text.chars().any(|letter| matches!(Part::of(letter), Part::Letter | Part::Unparted))
    }
}

impl fmt::Display for Word {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.not { "-" } else { "" };
        let quote = if self.exact { "\"" } else { "" };
        write!(f, "{sign}{quote}{}{quote}", self.text)
    }
}

/// As it would be typed.
impl fmt::Display for Question {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut pieces: Vec<String> = self.words.iter().map(Word::to_string).collect();
        for (list, sign) in [(&self.kinds, ""), (&self.not_kinds, "-")] {
            let kinds: Vec<String> = list.iter().map(Kind::to_string).collect();
            if !kinds.is_empty() {
                pieces.push(format!("{sign}kind:{}", kinds.join(",")));
            }
        }
        pieces.extend(self.changed.map(|when| format!("changed:{when}")));
        pieces.extend(self.size.map(|size| format!("size:{size}")));
        f.write_str(&pieces.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::{Field, Kind, Question, TYPED_MOST, WORDS_MOST};
    use crate::class::Class;
    use crate::sizes::Sizes;
    use crate::when::When;

    fn words(question: &Question) -> Vec<String> {
        question.words.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn a_question_is_read_as_a_person_types_it() {
        let question = Question::read(
            "annual Tax kind:picture,PDF changed:week size:>10mb -draft \"due in april\"",
        );
        assert_eq!(words(&question), ["annual", "Tax", "-draft", "\"due in april\""]);
        assert_eq!(question.kinds, [Kind::Class(Class::Picture), Kind::Ending("pdf".into())]);
        assert_eq!(question.changed, Some(When::Week));
        assert_eq!(question.size, Sizes::read(">10mb"));
        assert_eq!(question.unwanted().count(), 1);
    }

    #[test]
    fn a_field_is_taken_out_of_what_is_typed() {
        let typed = "tax  kind:pdf -\"old one\" changed:week -kind:archive size:soon";
        let without = |field| Question::typed_without(typed, field);
        assert_eq!(without(Field::Kind), "tax -\"old one\" changed:week size:soon");
        assert_eq!(without(Field::Changed), "tax kind:pdf -\"old one\" -kind:archive size:soon");
        assert_eq!(
            without(Field::Size),
            "tax kind:pdf -\"old one\" changed:week -kind:archive size:soon"
        );
        assert_eq!(Question::typed_without("\"kind:pdf\" \"a", Field::Kind), "\"kind:pdf\" \"a");
        assert_eq!(Question::typed_without("size:>1mb", Field::Size), "");
    }

    #[test]
    fn what_only_looks_like_a_field_is_a_word() {
        for typed in
            ["re:plan", "size:small", "changed:soon", "kind:", "kind:a/b", "-size:>1", "12:30"]
        {
            let question = Question::read(typed);
            assert_eq!(words(&question), [typed]);
            assert_eq!(question, Question { words: question.words.clone(), ..Question::default() });
        }
        assert_eq!(words(&Question::read("\"kind:picture\"")), ["\"kind:picture\""]);
    }

    #[test]
    fn half_typed_signs_are_read_as_far_as_they_go() {
        assert_eq!(words(&Question::read("a - b")), ["a", "-", "b"]);
        assert_eq!(words(&Question::read("-")), ["-"]);
        assert_eq!(words(&Question::read("\"due in")), ["\"due in\""]);
        assert_eq!(words(&Question::read("\"\" x\"y")), ["x\"y"]);
        assert_eq!(words(&Question::read("-\"a b\"c")), ["-\"a b\"", "c"]);
        for nothing in ["", "   ", "\"", "\"  \"", "-\"\"", "-draft", "-kind:pdf", "\u{ad}"] {
            assert!(Question::read(nothing).is_empty(), "{nothing}");
        }
        assert!(!Question::read("size:empty").is_empty());
    }

    #[test]
    fn a_sign_alone_is_no_word_beside_others() {
        let wanted = |typed: &str| {
            Question::read(typed).wanted().map(ToString::to_string).collect::<Vec<_>>()
        };
        assert_eq!(wanted("R & D"), ["R", "D"]);
        assert_eq!(wanted("- &"), ["-", "&"]);
    }

    #[test]
    fn a_question_that_is_far_too_long_is_cut() {
        let question = Question::read(&"é ".repeat(TYPED_MOST));
        assert_eq!(question.words.len(), WORDS_MOST);
        let question = Question::read(&"é".repeat(TYPED_MOST));
        assert_eq!(question.words[0].text.len(), TYPED_MOST);
    }

    #[test]
    fn a_question_is_written_as_it_is_typed() {
        let typed = "tax -\"old one\" kind:document,pdf -kind:archive changed:2026-12 size:>10mb";
        assert_eq!(Question::read(typed).to_string(), typed);
        let mixed = Question::read("size:empty  KIND:Photos a").to_string();
        assert_eq!(mixed, "a kind:picture size:empty");
    }

    #[test]
    fn a_file_fits_by_kind_size_and_day() {
        let fits = |typed: &str, name: &'static str, folder: bool, size: u64| {
            let class = if folder { Class::Folder } else { Class::of(name) };
            Question::read(typed).fits(0).holds((class, size, 0), || name)
        };
        assert!(fits("kind:picture", "a.PNG", false, 1));
        assert!(!fits("kind:picture", "a.png", true, 1));
        assert!(fits("kind:png,folder", "a.PNG", false, 1));
        assert!(fits("kind:png,folder", "b", true, 1));
        assert!(!fits("-kind:png", "a.PNG", false, 1));
        assert!(fits("kind:picture -kind:png", "a.jpg", false, 1));
        assert!(fits("size:>1kb", "a", false, 2_000) && !fits("size:>1kb", "a", false, 1_000));
        assert!(!fits("size:empty", "a", true, 0));
        assert!(!fits("changed:2026", "a", false, 0) && fits("changed:<2026", "a", false, 0));
    }
}
