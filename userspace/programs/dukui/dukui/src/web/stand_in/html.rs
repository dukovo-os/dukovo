// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! As much of HTML as a test's page has: its title, and its headings,
//! words, links, buttons, fields and pictures, one under the other.
//!
//! It is no browser's parser. What it does not know it reads as the words in
//! it, and scripts and styles as nothing.

/// How high a row of the page is, and how far each is from the next.
pub(super) const ROW: i32 = 24;
const STEP: i32 = 32;

/// Where the first row begins, from the page's corner both ways.
const EDGE: i32 = 12;

/// How wide a character is.
const CHARACTER: i32 = 8;

/// How wide a field is, whatever is in it.
const FIELD: i32 = 200;

/// A page as it was read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Html {
    pub(super) title: String,
    pub(super) parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Heading(u32, String),
    Words(String),
    Link { words: String, to: String },
    Button(String),
    Field { name: String, value: String, is_password: bool },
    Picture { name: String, from: String },
}

impl Part {
    /// What the reader calls it.
    pub(super) fn words(&self) -> &str {
        match self {
            Part::Heading(_, words)
            | Part::Words(words)
            | Part::Link { words, .. }
            | Part::Button(words)
            | Part::Field { name: words, .. }
            | Part::Picture { name: words, .. } => words,
        }
    }

    pub(super) fn takes_focus(&self) -> bool {
        matches!(self, Part::Link { .. } | Part::Button(_) | Part::Field { .. })
    }
}

/// Where the part `index` of a page is, `[x, y, width, height]`.
pub(super) fn place(index: usize, part: &Part) -> [i32; 4] {
    let row = i32::try_from(index).unwrap_or(i32::MAX / STEP);
    let width = match part {
        Part::Field { .. } => FIELD,
        other => i32::try_from(other.words().chars().count()).unwrap_or(0) * CHARACTER,
    };
    [EDGE, EDGE + row * STEP, width, ROW]
}

impl Html {
    pub(super) fn read(text: &str) -> Html {
        let mut page = Html::default();
        let mut rest = text;
        // What the words that come next are of.
        let mut within: Option<Tag> = None;
        let mut words = String::new();
        while let Some(start) = rest.find('<') {
            words.push_str(&rest[..start]);
            let Some(end) = rest[start..].find('>') else {
                rest = "";
                break;
            };
            let tag = Tag::read(&rest[start + 1..start + end]);
            rest = &rest[start + end + 1..];
            if matches!(tag.name.as_str(), "script" | "style") {
                let close = format!("</{}", tag.name);
                rest = rest.find(&close).map_or("", |at| &rest[at..]);
            }
            if tag.is_inline() {
                continue;
            }
            page.end(within.take(), &mut words);
            match tag.name.as_str() {
                "input" => page.parts.push(Part::Field {
                    name: tag.value("aria-label").or(tag.value("name")).unwrap_or_default(),
                    value: tag.value("value").unwrap_or_default(),
                    is_password: tag.value("type").as_deref() == Some("password"),
                }),
                "img" => page.parts.push(Part::Picture {
                    name: tag.value("alt").unwrap_or_default(),
                    from: tag.value("src").unwrap_or_default(),
                }),
                _ => within = Some(tag),
            }
        }
        words.push_str(rest);
        page.end(within, &mut words);
        page
    }

    /// The words of `tag` end here.
    fn end(&mut self, tag: Option<Tag>, words: &mut String) {
        let said = plain(&std::mem::take(words));
        let tag = tag.unwrap_or_default();
        if said.is_empty() {
            return;
        }
        let part = match tag.name.as_str() {
            "title" => {
                self.title = said;
                return;
            }
            "a" => Part::Link { words: said, to: tag.value("href").unwrap_or_default() },
            "button" => Part::Button(said),
            name => match name.strip_prefix('h').and_then(|level| level.parse().ok()) {
                Some(level @ 1..=6) => Part::Heading(level, said),
                _ => Part::Words(said),
            },
        };
        self.parts.push(part);
    }

    /// Whether it wants something from `https`.
    pub(super) fn has_remote_pictures(&self) -> bool {
        self.parts
            .iter()
            .any(|part| matches!(part, Part::Picture { from, .. } if from.starts_with("https://")))
    }

    /// How often `words` are in it.
    pub(super) fn count(&self, words: &str, match_case: bool) -> usize {
        let folded = |text: &str| if match_case { text.to_owned() } else { text.to_lowercase() };
        let wanted = folded(words);
        if wanted.is_empty() {
            return 0;
        }
        self.parts.iter().map(|part| folded(part.words()).matches(&wanted).count()).sum()
    }
}

/// What stands between `<` and `>`.
#[derive(Clone, Debug, Default)]
struct Tag {
    name: String,
    values: Vec<(String, String)>,
}

impl Tag {
    fn read(text: &str) -> Tag {
        let text = text.trim().trim_end_matches('/');
        let (name, mut rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let mut values = Vec::new();
        while let Some((key, after)) = rest.split_once('=') {
            let after = after.trim_start();
            let quote = after.chars().next().filter(|of| matches!(of, '"' | '\''));
            let (value, left) = match quote {
                Some(quote) => after[1..].split_once(quote).unwrap_or((&after[1..], "")),
                None => after.split_once(char::is_whitespace).unwrap_or((after, "")),
            };
            // A key with no value may stand before this one.
            let key = key.split_whitespace().last().unwrap_or_default();
            values.push((key.to_ascii_lowercase(), plain(value)));
            rest = left;
        }
        Tag { name: name.to_ascii_lowercase(), values }
    }

    fn value(&self, key: &str) -> Option<String> {
        self.values.iter().find(|(known, _)| known == key).map(|(_, value)| value.clone())
    }

    /// Whether it changes only how the words around it look.
    fn is_inline(&self) -> bool {
        let name = self.name.trim_start_matches('/');
        matches!(name, "b" | "i" | "em" | "strong" | "span" | "code" | "small" | "u")
    }
}

/// `text` with its spaces and marks as they show.
fn plain(text: &str) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let marks = [("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")];
    marks.iter().fold(words, |words, (mark, is)| words.replace(mark, is))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_its_title_and_its_parts_in_their_order() {
        let page = Html::read(
            "<!DOCTYPE html><html><head><title>Lesson 1</title><style>h1 { a: b }</style></head>
             <body><h1>Verbs &amp; <em>nouns</em></h1><p>Read this.</p>
             <a class=next href='/lessons/2'>Next lesson</a>
             <input disabled name=\"answer\" value=\"to be\"><button>Send</button>
             <img src=\"https://example.org/a.png\" alt=\"A cat\"></body></html>",
        );
        assert_eq!(page.title, "Lesson 1");
        let parts = [
            Part::Heading(1, "Verbs & nouns".to_owned()),
            Part::Words("Read this.".to_owned()),
            Part::Link { words: "Next lesson".to_owned(), to: "/lessons/2".to_owned() },
            Part::Field {
                name: "answer".to_owned(),
                value: "to be".to_owned(),
                is_password: false,
            },
            Part::Button("Send".to_owned()),
            Part::Picture {
                name: "A cat".to_owned(),
                from: "https://example.org/a.png".to_owned(),
            },
        ];
        assert_eq!(page.parts, parts);
        assert!(page.has_remote_pictures());
    }

    #[test]
    fn words_without_a_tag_are_words_and_a_tag_that_never_ends_is_none() {
        assert_eq!(Html::read("Hello").parts, [Part::Words("Hello".to_owned())]);
        assert_eq!(Html::read("Hello <a href=").parts, [Part::Words("Hello".to_owned())]);
    }

    #[test]
    fn words_are_counted_wherever_they_are() {
        let page = Html::read("<h1>One</h1><p>one and one</p>");
        assert_eq!(page.count("one", false), 3);
        assert_eq!(page.count("One", true), 1);
        assert_eq!(page.count("", false), 0);
    }
}
