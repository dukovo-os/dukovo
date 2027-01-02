// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`SearchQuery`]: reads what a person typed into a search field, such as
//! `harbor by:kofi "low tide" -in:src`, into words and named parts, so an
//! app can show what it understood as chips
//! ([`filter_chip`](crate::filter_chip)) and take one out of the text again.
//!
//! What the names mean is the app's. A name it did not give is a word, so a
//! path, a time or an address with a `:` in it stays as typed.

use std::ops::Range;

/// One part of a [`SearchQuery`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchPart<'a> {
    /// The name before the `:`, as the app gave it, for a named part.
    pub name: Option<&'a str>,
    /// The word, the words between quotes, or what follows the name,
    /// without quotes; never empty.
    pub value: &'a str,
    /// Whether it stood between quotes, and so is to be found as it is.
    pub quoted: bool,
    /// Whether a named part had a `-` before it, which asks for the rest.
    pub negated: bool,
    /// Where the part is in the text, in bytes, with its name and quotes.
    start: usize,
    end: usize,
}

impl SearchPart<'_> {
    /// Where the part is in the text, in bytes, with its name and quotes.
    #[must_use]
    pub fn range(&self) -> Range<usize> {
        self.start..self.end
    }
}

/// A search field's text, read into its parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchQuery<'a> {
    text: &'a str,
    parts: Vec<SearchPart<'a>>,
}

impl<'a> SearchQuery<'a> {
    /// Reads `text`, in which each of `names` followed by a `:` starts a
    /// named part: `name:value`, `name:"two words"` or `-name:value`. Names
    /// are matched whatever their case, and one typed twice gives two parts.
    /// A name with nothing after it, or nothing between its quotes, is a
    /// word, as the person may still be typing, and a quote that is not
    /// closed runs to the end.
    #[must_use]
    pub fn read(text: &'a str, names: &[&'a str]) -> SearchQuery<'a> {
        let mut parts = Vec::new();
        let mut at = 0;
        while let Some(skip) = text[at..].find(|c: char| !c.is_whitespace()) {
            let start = at + skip;
            let part = named(text, start, names).unwrap_or_else(|| word(text, start));
            at = part.end;
            parts.push(part);
        }
        SearchQuery { text, parts }
    }

    /// The text that was read.
    #[must_use]
    pub fn text(&self) -> &'a str {
        self.text
    }

    /// The parts, in the order they were typed.
    #[must_use]
    pub fn parts(&self) -> &[SearchPart<'a>] {
        &self.parts
    }

    /// The text without the part `index` of [`SearchQuery::parts`], with the
    /// spaces around it closed up: what a chip's cross leaves in the field.
    /// The whole text where there is no such part.
    ///
    /// The places of the parts after it are others in that text. So a chip's
    /// command holds the text that is left and not `index`, which names
    /// another part once the first press of two has run.
    #[must_use]
    pub fn without(&self, index: usize) -> String {
        let Some(part) = self.parts.get(index) else { return self.text.to_owned() };
        let (before, after) =
            (self.text[..part.start].trim_end(), self.text[part.end..].trim_start());
        let between = if before.is_empty() || after.is_empty() { "" } else { " " };
        format!("{before}{between}{after}")
    }
}

/// The value that starts at `start`, whether it stood between quotes, and
/// where it ends.
fn value(text: &str, start: usize) -> (&str, bool, usize) {
    if let Some(inside) = text[start..].strip_prefix('"') {
        return match inside.find('"') {
            Some(length) => (&inside[..length], true, start + length + 2),
            None => (inside, true, text.len()),
        };
    }
    let end = start + word_length(&text[start..]);
    (&text[start..end], false, end)
}

/// How many bytes of `text` are before its first space.
fn word_length(text: &str) -> usize {
    text.find(char::is_whitespace).unwrap_or(text.len())
}

fn word(text: &str, start: usize) -> SearchPart<'_> {
    let (value, quoted, end) = value(text, start);
    // Quotes with nothing between them are what the person typed so far.
    let (value, quoted) =
        if value.is_empty() { (&text[start..end], false) } else { (value, quoted) };
    SearchPart { name: None, value, quoted, negated: false, start, end }
}

/// The named part that starts at `start`, if one of `names` does.
fn named<'a>(text: &'a str, start: usize, names: &[&'a str]) -> Option<SearchPart<'a>> {
    let rest = &text[start..];
    let negated = rest.starts_with('-');
    let rest = &rest[usize::from(negated)..];
    // No further than the word goes: the next `:` of a long text may be at
    // its end, for each of its words.
    let (typed, _) = rest[..word_length(rest)].split_once(':')?;
    let typed_lowercase = typed.to_lowercase();
    let name = names.iter().find(|name| name.to_lowercase() == typed_lowercase)?;
    let (value, quoted, end) = value(text, text.len() - rest.len() + typed.len() + 1);
    let part = SearchPart { name: Some(name), value, quoted, negated, start, end };
    (!value.is_empty()).then_some(part)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 3] = ["by", "in", "before"];

    /// Each part as its name, its value and what of the text it is.
    fn read(text: &str) -> Vec<(Option<&str>, &str, &str)> {
        let query = SearchQuery::read(text, &NAMES);
        query.parts().iter().map(|part| (part.name, part.value, &text[part.range()])).collect()
    }

    #[test]
    fn words_quotes_and_named_parts_are_told_apart() {
        assert_eq!(
            read(r#"harbor "low tide" by:kofi -IN:"my src" before:2026-10"#),
            [
                (None, "harbor", "harbor"),
                (None, "low tide", r#""low tide""#),
                (Some("by"), "kofi", "by:kofi"),
                (Some("in"), "my src", r#"-IN:"my src""#),
                (Some("before"), "2026-10", "before:2026-10"),
            ]
        );
        let query = SearchQuery::read("-in:src in:docs -x", &NAMES);
        let negated: Vec<bool> = query.parts().iter().map(|part| part.negated).collect();
        assert_eq!(negated, [true, false, false]);
    }

    #[test]
    fn a_colon_in_a_path_a_time_or_an_address_makes_no_name() {
        for text in [
            "C:\\notes",
            "12:30",
            "https://example.org/by:x",
            "fixed:by",
            "by:",
            "by: kofi",
            "-by:",
            "-",
            ":",
            "a:b",
            "by:\"\"",
            "by:\"",
            "\"by:kofi\"",
        ] {
            let query = SearchQuery::read(text, &NAMES);
            assert!(query.parts().iter().all(|part| part.name.is_none()), "{text}");
        }
        assert_eq!(read("in:C:\\a"), [(Some("in"), "C:\\a", "in:C:\\a")]);
    }

    #[test]
    fn a_part_taken_out_leaves_one_space_between_its_neighbors() {
        let query = SearchQuery::read("  harbor   by:kofi  in:src ", &NAMES);
        assert_eq!(query.without(0), "by:kofi  in:src ");
        assert_eq!(query.without(1), "  harbor in:src ");
        assert_eq!(query.without(2), "  harbor   by:kofi");
        assert_eq!(query.without(3), "  harbor   by:kofi  in:src ");
    }

    #[test]
    fn an_open_quote_runs_to_the_end_and_text_of_any_script_is_read() {
        assert_eq!(read("by:\"ko fi"), [(Some("by"), "ko fi", "by:\"ko fi")]);
        assert_eq!(read("å:ö ünd"), [(None, "å:ö", "å:ö"), (None, "ünd", "ünd")]);
        assert_eq!(
            read("BY:Ägir å-by:x"),
            [(Some("by"), "Ägir", "BY:Ägir"), (None, "å-by:x", "å-by:x")]
        );
        assert_eq!(read(""), []);
    }

    #[test]
    fn a_name_typed_twice_gives_two_parts_and_no_part_is_empty() {
        assert_eq!(read("by:a by:b"), [(Some("by"), "a", "by:a"), (Some("by"), "b", "by:b")]);
        assert_eq!(read("\"\" \""), [(None, "\"\"", "\"\""), (None, "\"", "\"")]);
    }

    #[test]
    fn a_part_taken_out_moves_the_ones_after_it() {
        let text = "å by:kofi in:src low";
        let after = SearchQuery::read(text, &NAMES).without(1);
        let query = SearchQuery::read(&after, &NAMES);
        assert_eq!(&after[query.parts()[1].range()], "in:src");
        assert_eq!(query.without(1), "å low");
    }

    #[test]
    fn a_megabyte_of_words_is_read_word_by_word() {
        let words = "a ".repeat(500_000);
        let begun = std::time::Instant::now();
        assert_eq!(SearchQuery::read(&words, &NAMES).parts().len(), 500_000);
        // Looking through the rest for each word takes many minutes.
        assert!(begun.elapsed().as_secs() < 30, "{:?}", begun.elapsed());
    }
}
