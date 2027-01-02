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

use dukui::TextDocument;
use dukui::prelude::Token as Color;
use dukui::rich::{BlockId, BlockKind, RichText};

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
    known: RefCell<HashMap<BlockId, Option<Highlighter>>>,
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

    /// What is known of the colors of the bytes `range` of the code `block`,
    /// in order and apart. The rest is plain.
    #[must_use]
    pub fn of(&self, block: BlockId, range: Range<usize>) -> Vec<(Range<usize>, Color)> {
        let mut known = self.0.known.borrow_mut();
        if known.len() >= MOST && !known.contains_key(&block) {
            known.clear();
        }
        let reader = known.entry(block).or_insert_with(|| self.0.reader(block));
        let spans = reader.as_ref().map_or_default(|reader| reader.spans(range));
        spans.into_iter().filter_map(|span| Some((span.range, color(span.token)?))).collect()
    }
}

impl Inner {
    fn reader(&self, block: BlockId) -> Option<Highlighter> {
        let BlockKind::Code(code) = self.text.block(block)?.kind() else { return None };
        let language = language(code.language()?)?;
        let draw = Arc::clone(&self.on_answer);
        let document = TextDocument::from(code.text());
        Some(Highlighter::new(language, &document).on_answer(move || draw()))
    }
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
pub(crate) fn color(part: Token) -> Option<Color> {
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
