// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The colors of the code in a text to read, each block of which is a text
//! of its own for the parser. When a block stays plain, look at whether
//! [`language`] knows the name that is written beside it, and in the log of
//! coded(8).

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use dukui::prelude::Token as Color;
use dukui::rich::{BlockId, BlockKind, Code, RichText};
use dukui::{Edit, EditKind, TextDocument};

use crate::{Highlighter, Language, Token};

/// The most blocks whose colors are kept: more than a page has, and few
/// enough that the parser holds them all.
const MOST: usize = 64;

/// The colors of the code in a [`RichText`], for
/// [`rich_text(..).code_colors(..)`](dukui::RichTextView::code_colors).
///
/// The app keeps it beside its text, and makes another for another text. A
/// block is read by the parser once it comes into view, and shows plain
/// until then. A clone is the same colors.
///
/// ```
/// use dukui::prelude::*;
/// use dukui::rich::RichText;
/// use dukui_code::CodeColors;
///
/// fn page<C: 'static>(text: &RichText, colors: &CodeColors) -> Element<C> {
///     let colors = colors.clone();
///     rich_text(text).code_colors(move |block, range| colors.of(block, range)).into_element()
/// }
/// # let text = RichText::from_markdown("```rust\nlet a = 1;\n```");
/// # page::<()>(&text, &CodeColors::new(&text, || {}));
/// ```
#[derive(Clone)]
pub struct CodeColors(Rc<Inner>);

struct Inner {
    text: RichText,
    on_answer: Arc<dyn Fn() + Send + Sync>,
    /// None for a block in no language that has a parser.
    known: RefCell<HashMap<BlockId, Option<Reader>>>,
}

/// The parser's answers for one block, with the code that they are of.
struct Reader {
    highlighter: Highlighter,
    language: Language,
    code: TextDocument,
}

impl CodeColors {
    /// The colors of the code in `text`. `draw` is called when the parser
    /// has said more, on a thread of its own: it sends the app a command, for
    /// which it shows the text again.
    #[must_use]
    pub fn new(text: &RichText, draw: impl Fn() + Send + Sync + 'static) -> CodeColors {
        CodeColors(Rc::new(Inner {
            text: text.clone(),
            on_answer: Arc::new(draw),
            known: RefCell::new(HashMap::new()),
        }))
    }

    /// The colors of the code in `text`, which the person made of this text
    /// by writing on: code that is in both keeps its colors, and code that was
    /// edited is read on from there, where new colors would show it plain
    /// again with each key. What is known here goes over, so this one begins
    /// anew when it is asked again.
    #[must_use]
    pub fn read_on(&self, text: &RichText) -> CodeColors {
        let (before, now) = (codes(&self.0.text), codes(text));
        let mut known = HashMap::new();
        for (block, reader) in self.0.known.take() {
            let Some(mut reader) = reader else { continue };
            let Some(at) = before.iter().position(|(id, _)| *id == block) else { continue };
            // A block before the edit is as far from the start as it was, and
            // one after it as far from the end.
            let from_end = (at + now.len()).checked_sub(before.len());
            let places = [Some(at), from_end].into_iter().flatten();
            let free = |&(id, code): &(BlockId, &Code)| {
                let is_same = code.language().and_then(language) == Some(reader.language);
                is_same && !known.contains_key(&id)
            };
            let found: Vec<_> = places.filter_map(|at| now.get(at).copied()).filter(free).collect();
            let same = found.iter().find(|(_, code)| code.text() == before[at].1.text());
            let Some((id, code)) = same.or(found.first().filter(|_| before.len() == now.len()))
            else {
                continue;
            };
            reader.edit_to(code.text());
            known.insert(*id, Some(reader));
        }
        CodeColors(Rc::new(Inner {
            text: text.clone(),
            on_answer: Arc::clone(&self.0.on_answer),
            known: RefCell::new(known),
        }))
    }

    /// What is known of the colors of the bytes `range` of the code `block`,
    /// in order and apart. The rest is plain.
    #[must_use]
    pub fn of(&self, block: BlockId, range: Range<usize>) -> Vec<(Range<usize>, Color)> {
        let mut known = self.0.known.borrow_mut();
        if known.len() >= MOST && !known.contains_key(&block) {
            known.clear();
        }
        let reader = known.entry(block).or_insert_with(|| self.0.reader(block));
        let spans = reader.as_ref().map_or_default(|reader| reader.highlighter.spans(range));
        spans.into_iter().filter_map(|span| Some((span.range, color(span.token)?))).collect()
    }
}

impl Inner {
    fn reader(&self, block: BlockId) -> Option<Reader> {
        let BlockKind::Code(code) = self.text.block(block)?.kind() else { return None };
        let language = language(code.language()?)?;
        let draw = Arc::clone(&self.on_answer);
        let code = TextDocument::from(code.text());
        let highlighter = Highlighter::new(language, &code).on_answer(move || draw());
        Some(Reader { highlighter, language, code })
    }
}

impl Reader {
    /// The code is `now`, which is what it was with one stretch edited.
    fn edit_to(&mut self, now: &str) {
        let before = self.code.to_string();
        if before == now {
            return;
        }
        let pairs = before.char_indices().zip(now.chars());
        let start = pairs.take_while(|((_, one), other)| one == other).last();
        let start = start.map_or(0, |((at, one), _)| at + one.len_utf8());
        let ends = before[start..].chars().rev().zip(now[start..].chars().rev());
        let same = ends.take_while(|(one, other)| one == other);
        let end: usize = same.map(|(one, _)| one.len_utf8()).sum();
        let ranges = vec![(start..before.len() - end, now[start..now.len() - end].to_owned())];
        if self.code.apply(Edit::new(ranges, EditKind::Typing, false)).is_ok() {
            self.highlighter.changed(&self.code);
        }
    }
}

/// The blocks of code in `text`, in order.
fn codes(text: &RichText) -> Vec<(BlockId, &Code)> {
    let blocks = text.blocks().iter().enumerate();
    let codes = blocks.filter_map(|(at, block)| match block.kind() {
        BlockKind::Code(code) => Some((text.id(at)?, code)),
        _ => None,
    });
    codes.collect()
}

/// The language that a block of code names, as writers name them: `rust` and
/// `rs`, `bash` and `sh`, and `rust,ignore` too.
fn language(name: &str) -> Option<Language> {
    let name = name.split([',', ' ']).next().unwrap_or(name).to_ascii_lowercase();
    Some(match &*name {
        "rust" => Language::Rust,
        "python" => Language::Python,
        "shell" | "console" | "shell-session" => Language::Shell,
        "markdown" => Language::Markdown,
        name => return Language::for_file(&format!("code.{name}"), ""),
    })
}

/// The theme's color for a part of code. What holds others together, such as
/// commas, is as the text is.
fn color(part: Token) -> Option<Color> {
    Some(match part {
        Token::Comment | Token::Struck | Token::Time | Token::Debug => Color::Muted,
        Token::String | Token::Code | Token::Added | Token::Info => Color::Ok,
        Token::Escape | Token::Number | Token::Constant | Token::Directive | Token::Warning => {
            Color::Warn
        }
        Token::Removed | Token::Error => Color::Bad,
        Token::Key | Token::Keyword | Token::Type | Token::Function => Color::Link,
        Token::Link | Token::Address => Color::Link,
        Token::Heading | Token::Strong | Token::Emphasis => Color::Category,
        _ => return None,
    })
}

/// How many blocks it has read, and nothing of what they say.
impl fmt::Debug for CodeColors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CodeColors").field("blocks", &self.0.known.borrow().len()).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_s_language_is_known_by_the_names_that_writers_use() {
        for (name, known) in [
            ("rust", Some(Language::Rust)),
            ("rust,ignore", Some(Language::Rust)),
            ("RS", Some(Language::Rust)),
            ("bash", Some(Language::Shell)),
            ("sh", Some(Language::Shell)),
            ("console", Some(Language::Shell)),
            ("py", Some(Language::Python)),
            ("toml", Some(Language::Toml)),
            ("text", None),
            ("", None),
        ] {
            assert_eq!(language(name), known, "{name}");
        }
    }

    /// The code of each block that is being read, in the order of the blocks.
    fn read(colors: &CodeColors) -> Vec<(usize, String)> {
        let known = colors.0.known.borrow();
        let of = |(id, reader): (&BlockId, &Option<Reader>)| {
            Some((id.place(), reader.as_ref()?.code.to_string()))
        };
        let mut read: Vec<_> = known.iter().filter_map(of).collect();
        read.sort();
        read
    }

    #[test]
    fn code_that_was_read_is_read_on_as_the_person_writes_around_it_and_in_it() {
        let page = |code: &[&str]| {
            let blocks = code.iter().map(|code| format!("Words\n\n```rust\n{code}\n```\n"));
            RichText::from_markdown(&blocks.collect::<Vec<_>>().join("\n"))
        };
        let text = page(&["let a = 1;", "let é = 2;", "let c = 3;"]);
        let mut colors = CodeColors::new(&text, || {});
        for block in [1, 3, 5] {
            let _ = colors.of(text.id(block).expect("it has six blocks"), 0..5);
        }
        let first = read(&colors);
        assert_eq!(first.len(), 3);
        let begun: Vec<u64> = {
            let known = colors.0.known.borrow();
            known.values().flatten().map(|reader| reader.code.revision()).collect()
        };
        for (now, of) in [
            // In the second block.
            (vec!["let a = 1;", "let éé = 2;", "let c = 3;"], vec![1, 3, 5]),
            (vec!["let a = 1;", "let  = 2;", "let c = 3;"], vec![1, 3, 5]),
            // A new one before all of them, which nobody has read.
            (vec!["new", "let a = 1;", "let  = 2;", "let c = 3;"], vec![3, 5, 7]),
            // The second goes.
            (vec!["new", "let  = 2;", "let c = 3;"], vec![3, 5]),
        ] {
            let text = page(&now);
            colors = colors.read_on(&text);
            let code = |block: &usize| now[block / 2].to_owned();
            let expected: Vec<_> = of.iter().map(|block| (*block, code(block))).collect();
            assert_eq!(read(&colors), expected);
        }
        let known = colors.0.known.borrow();
        for reader in known.values().flatten() {
            let is_begun = begun.iter().any(|from| reader.code.edits_since(*from).is_some());
            assert!(is_begun, "{} was read anew", reader.code);
        }
    }

    #[test]
    fn words_and_code_in_no_language_have_no_colors_and_no_parser() {
        let text = RichText::from_markdown("Words\n\n```\nplain\n```\n\n```rust\nlet a = 1;\n```");
        let colors = CodeColors::new(&text, || {});
        for place in 0..3 {
            let block = text.id(place).expect("it has three blocks");
            assert_eq!(colors.of(block, 0..5), []);
        }
        let readers = colors.0.known.borrow();
        assert_eq!(readers.values().filter(|reader| reader.is_some()).count(), 1);
    }
}
