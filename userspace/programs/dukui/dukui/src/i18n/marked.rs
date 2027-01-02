// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Marks in the words of a message (section 14.4 of the design): `<b>` makes
//! words strong and `<i>` stresses them, so that a translator says which
//! words of their own sentence those are.
//!
//! ```ftl
//! erase = This erases <b>all</b> of { $disk }.
//! ```
//!
//! Only what the file itself says is a mark. Each is put in place of its
//! letters as the file is read, as a character that no text has, and that
//! character is taken out of every value that a message is filled in with:
//! a file named `<b>` is shown by its name. [`plain`] is what the reader, a
//! title and a button's label have, and [`read`] what `text(..)` shows.

use std::ops::Range;

use fluent_bundle::FluentResource;
use fluent_syntax::ast::{Entry, Expression, InlineExpression, Pattern, PatternElement};

use crate::controls::Mark;

/// Each mark as it is written, and what stands for it: characters that
/// Unicode keeps for a program's own use and that no text may have.
const SIGNS: [(&str, &str); 4] =
    [("<b>", "\u{fdd0}"), ("</b>", "\u{fdd1}"), ("<i>", "\u{fdd2}"), ("</i>", "\u{fdd3}")];

fn is_sign(c: char) -> bool {
    ('\u{fdd0}'..='\u{fdd3}').contains(&c)
}

/// The messages of `file`, with their marks. A file with a syntax error
/// gives the messages that parsed.
pub(super) fn resource(file: &str) -> FluentResource {
    let source = if SIGNS.iter().any(|(mark, _)| file.contains(mark)) {
        signed(file)
    } else {
        file.to_owned()
    };
    FluentResource::try_new(source).unwrap_or_else(|(resource, _)| resource)
}

/// `file` with a sign for each mark in the words of its messages. One in a
/// string (`{"<b>"}`) is no mark, which is how a message shows it.
fn signed(file: &str) -> String {
    let mut resource = fluent_syntax::parser::parse(file).unwrap_or_else(|(resource, _)| resource);
    for entry in &mut resource.body {
        let (value, attributes) = match entry {
            Entry::Message(message) => (message.value.as_mut(), &mut message.attributes),
            Entry::Term(term) => (Some(&mut term.value), &mut term.attributes),
            _ => continue,
        };
        value.into_iter().for_each(sign);
        attributes.iter_mut().for_each(|attribute| sign(&mut attribute.value));
    }
    fluent_syntax::serializer::serialize(&resource)
}

fn sign(pattern: &mut Pattern<&str>) {
    for element in std::mem::take(&mut pattern.elements) {
        match element {
            PatternElement::TextElement { value } => {
                let mut rest = value;
                while let Some((at, (mark, sign))) = next(rest) {
                    let pieces = [&rest[..at], sign].into_iter().filter(|it| !it.is_empty());
                    pattern
                        .elements
                        .extend(pieces.map(|value| PatternElement::TextElement { value }));
                    rest = &rest[at + mark.len()..];
                }
                pattern.elements.push(PatternElement::TextElement { value: rest });
            }
            PatternElement::Placeable { mut expression } => {
                sign_in(&mut expression);
                pattern.elements.push(PatternElement::Placeable { expression });
            }
        }
    }
}

fn sign_in(expression: &mut Expression<&str>) {
    match expression {
        Expression::Select { variants, .. } => {
            variants.iter_mut().for_each(|variant| sign(&mut variant.value));
        }
        Expression::Inline(InlineExpression::Placeable { expression }) => sign_in(expression),
        Expression::Inline(_) => {}
    }
}

/// The first mark in `words`: where it is, and which.
fn next(words: &str) -> Option<(usize, (&'static str, &'static str))> {
    let found = SIGNS.iter().filter_map(|pair| Some((words.find(pair.0)?, *pair)));
    found.min_by_key(|(at, _)| *at)
}

/// `words` without the signs of marks.
pub(super) fn plain(words: String) -> String {
    if words.contains(is_sign) { words.replace(is_sign, "") } else { words }
}

/// `words`, a formatted message, without its signs, and the ranges that they
/// mark. One that is never closed goes on to the end.
pub(super) fn read(words: &str) -> (String, Vec<(Range<usize>, Mark)>) {
    let mut text = String::with_capacity(words.len());
    let mut marks: Vec<(Range<usize>, Mark)> = Vec::new();
    // Where the strong and the stressed words began that are still open.
    let mut open = [None, None];
    let mut close = |open: &mut Option<usize>, mark, end: usize| {
        let start = open.take().filter(|start| *start < end);
        marks.extend(start.map(|start| (start..end, mark)));
    };
    for c in words.chars() {
        match c {
            '\u{fdd0}' => open[0] = open[0].or(Some(text.len())),
            '\u{fdd1}' => close(&mut open[0], Mark::Strong, text.len()),
            '\u{fdd2}' => open[1] = open[1].or(Some(text.len())),
            '\u{fdd3}' => close(&mut open[1], Mark::Emphasis, text.len()),
            c => text.push(c),
        }
    }
    close(&mut open[0], Mark::Strong, text.len());
    close(&mut open[1], Mark::Emphasis, text.len());
    (text, marks)
}

/// Whether any words of `pattern` are marked.
pub(super) fn is_marked(pattern: &Pattern<&str>) -> bool {
    pattern.elements.iter().any(|element| match element {
        PatternElement::TextElement { value } => next(value).is_some(),
        PatternElement::Placeable { expression: Expression::Select { variants, .. } } => {
            variants.iter().any(|variant| is_marked(&variant.value))
        }
        PatternElement::Placeable { .. } => false,
    })
}

/// The mark in `pattern` that is not closed or not open, if one is not: each
/// variant of a select closes its own.
pub(super) fn unpaired(pattern: &Pattern<&str>) -> Option<&'static str> {
    let mut open: Vec<&'static str> = Vec::new();
    for element in &pattern.elements {
        match element {
            PatternElement::TextElement { value } => {
                let mut rest = *value;
                while let Some((at, (mark, _))) = next(rest) {
                    match mark.strip_prefix("</") {
                        None => open.push(mark),
                        Some(name) if open.last().is_some_and(|it| it[1..] == *name) => {
                            open.pop();
                        }
                        Some(_) => return Some(mark),
                    }
                    rest = &rest[at + mark.len()..];
                }
            }
            PatternElement::Placeable { expression: Expression::Select { variants, .. } } => {
                let found = variants.iter().find_map(|variant| unpaired(&variant.value));
                if found.is_some() {
                    return found;
                }
            }
            PatternElement::Placeable { .. } => {}
        }
    }
    open.pop()
}

#[cfg(test)]
mod tests {
    use super::super::{Catalog, Translations};
    use crate::controls::Mark;
    use crate::text::Text;

    /// The words that `message` marks, in German where `german` has it.
    fn marked(message: &Text, german: &str) -> (String, Vec<(String, Mark)>) {
        let mut catalog = Catalog::new();
        catalog.add("de", german);
        let (words, marks) = Translations::new(&["de"], &catalog).marked(message);
        let of = |(range, mark): &(std::ops::Range<usize>, Mark)| {
            (words[range.clone()].to_owned(), *mark)
        };
        let marks = marks.iter().map(of).collect();
        (words, marks)
    }

    fn erase(disk: &str) -> Text {
        let english =
            "erase = This erases <b>all <i>of</i></b> { $disk }.\n    .title = Erase <b>it</b>\n";
        Text::message_in("erase", english).arg("disk", disk)
    }

    #[test]
    fn a_translator_says_which_words_are_strong_and_which_are_stressed() {
        let (words, marks) = marked(&erase("nvme0"), "");
        assert_eq!(words, "This erases all of \u{2068}nvme0\u{2069}.");
        assert_eq!(marks, [("of".into(), Mark::Emphasis), ("all of".into(), Mark::Strong)]);
        let (words, marks) =
            marked(&erase("nvme0"), "erase = <b>Alles</b> auf { $disk } ist weg.\n");
        assert_eq!(words, "Alles auf \u{2068}nvme0\u{2069} ist weg.");
        assert_eq!(marks, [("Alles".into(), Mark::Strong)]);
    }

    #[test]
    fn what_a_message_is_filled_in_with_is_never_read_as_a_mark() {
        for name in ["<b>disk</b>", "</b>", "\u{fdd0}disk\u{fdd1}"] {
            let (words, marks) = marked(&erase(name), "");
            assert_eq!(marks.len(), 2, "{name:?}");
            let shown = name.replace(['\u{fdd0}', '\u{fdd1}'], "");
            assert!(words.ends_with(&format!("\u{2068}{shown}\u{2069}.")), "{words:?}");
            // Alone in its message no signs of direction stand around it.
            let alone = Text::message_in("alone", "alone = { $disk }\n").arg("disk", name);
            assert_eq!(marked(&alone, "alone = { $disk }<b></b>\n").1, []);
            assert_eq!(marked(&alone, ""), (shown, Vec::new()));
        }
        assert_eq!(marked(&Text::data("<b>mine</b>"), ""), ("<b>mine</b>".into(), Vec::new()));
    }

    #[test]
    fn every_place_but_a_text_has_the_plain_words() {
        let translations = Translations::english();
        assert_eq!(translations.format(&erase("a")), "This erases all of \u{2068}a\u{2069}.");
        assert_eq!(translations.attribute(&erase("a"), "title").as_deref(), Some("Erase it"));
        assert_eq!(erase("a").in_english(), "This erases all of \u{2068}a\u{2069}.");
        let around =
            Text::message_in("around", "around = Now: { $what }\n").arg("what", erase("a"));
        assert_eq!(marked(&around, "").1, []);
    }

    #[test]
    fn a_mark_in_a_string_is_its_letters_and_a_select_has_marks_of_its_own() {
        let text = |ftl| Text::message_in("m", ftl).arg("n", 1);
        let shown = marked(&text("m = Write { \"<b>\" } first\n"), "");
        assert_eq!(shown, ("Write <b> first".into(), Vec::new()));
        let ftl = "m = { $n ->\n    [one] <b>One</b> note\n   *[other] { $n } notes\n} here\n";
        let shown = marked(&text(ftl), "");
        let plain = "\u{2068}One note\u{2069} here".to_owned();
        assert_eq!(shown, (plain, vec![("One".into(), Mark::Strong)]));
    }

    #[test]
    fn a_mark_that_is_not_closed_goes_on_to_the_end() {
        let text = Text::message_in("m", "m = </i>One <b>two three\n");
        assert_eq!(
            marked(&text, ""),
            ("One two three".into(), vec![("two three".into(), Mark::Strong)])
        );
    }
}
