// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the words of a part of a text are.
//!
//! The query of the grammar gives marks, which lie within each other as the
//! parts of the tree do; the innermost counts for each byte. Text of
//! another language in the text, as code in Markdown, is read anew for each
//! answer, and only where it shows: that is little, and there is no second
//! tree to keep up to date.

use std::cmp::Reverse;
use std::iter::successors;
use std::ops::{ControlFlow, Range};
use std::time::Instant;

use dukui_code_protocol::{Language, SPANS_MAX, Span, Token};
use tree_sitter::{
    Node, ParseOptions, Parser, QueryCursor, QueryCursorOptions, StreamingIterator, Tree,
};

use crate::island::Island;
use crate::log;
use crate::syntax::{Found, Queries, Syntax};
use crate::text::Text;

/// How much of a text in a text is read before the part that shows, to know
/// where it begins. A longer one is read from the first line that shows, as
/// if it began there.
const LEAD_MAX: usize = 64 << 10;

/// How far texts lie in texts: a style in HTML in Markdown.
const DEPTH_MAX: usize = 3;

/// The most patterns that a query has begun and not ended at a time. No
/// honest text comes near it.
const BEGUN_MAX: u32 = 4096;

/// What the bytes in `range` are, which is on characters' bounds and in the
/// text; and as much of it as that is told of. After `until` it stops, and
/// what it has not found is plain.
#[must_use]
pub(crate) fn colors(
    text: &Text,
    by: &By<'_>,
    range: Range<usize>,
    queries: &Queries,
    until: Instant,
) -> (Range<usize>, Vec<Span>) {
    let shown = range.clone();
    let mut painter = Painter { queries, until, shown, marks: Vec::new() };
    let whole = Place { parts: vec![(0..text.len(), 0)] };
    match by {
        By::Log => painter.log(text, &whole),
        By::Tree(syntax, tree, islands) => {
            painter.tree(*syntax, text, tree, &whole, 0);
            for island in *islands {
                painter.island(*syntax, island);
            }
        }
        By::Parts(syntax) => {
            let part = lead(text, range.start)..line_end(text, range.end);
            painter.parts(Reads::Tree(*syntax), &[part], text, &whole, 0);
        }
    }
    flatten(painter.marks, range)
}

/// What the colors of a text come from.
pub(crate) enum By<'a> {
    /// From nothing but its lines.
    Log,
    /// From its tree, and from these parts of it, which count more.
    Tree(Syntax, &'a Tree, &'a [Island]),
    /// From what shows, read for itself.
    Parts(Syntax),
}

/// The end of the line that `at` is in, if it is near.
fn line_end(text: &Text, at: usize) -> usize {
    let near = text.floor(text.len().min(at + LEAD_MAX / 16));
    text.slice(at..near).find('\n').map_or(near, |end| at + end)
}

/// Where to begin to read what shows from `at` on: at the last line before
/// it that is not within another one, as far as its indentation tells.
fn lead(text: &Text, at: usize) -> usize {
    let from = text.floor(at.saturating_sub(LEAD_MAX / 4));
    let before = text.slice(from..text.line_start(at));
    let mut lines = before.rmatch_indices('\n').map(|(end, _)| end + 1);
    let is_outer = |line: &usize| before[*line..].starts_with(|sign: char| !sign.is_whitespace());
    lines.find(is_outer).map_or(text.line_start(at), |line| from + line)
}

/// A part of the text that something said something of.
#[derive(Clone, Debug)]
struct Mark {
    range: Range<usize>,
    /// How many texts it lies in, and which of the patterns found it.
    depth: usize,
    pattern: usize,
    token: Token,
}

/// Where the bytes of a text are in the one that is shown.
struct Place {
    /// Bytes of this text, in order, and where the first of them is there.
    parts: Vec<(Range<usize>, usize)>,
}

impl Place {
    /// Where the bytes in `range` are.
    fn out(&self, range: &Range<usize>) -> impl Iterator<Item = Range<usize>> {
        let first = self.parts.partition_point(|(part, _)| part.end <= range.start);
        let parts = self.parts[first..].iter().take_while(|(part, _)| part.start < range.end);
        parts.map(|(part, start)| {
            let within = range.start.max(part.start)..range.end.min(part.end);
            within.start - part.start + start..within.end - part.start + start
        })
    }

    /// The first byte here at or after `at` there.
    fn into(&self, at: usize) -> usize {
        let is_before = |(part, start): &(Range<usize>, usize)| start + part.len() <= at;
        match self.parts.get(self.parts.partition_point(is_before)) {
            Some((part, start)) => part.start + at.saturating_sub(*start),
            None => self.parts.last().map_or(0, |(part, _)| part.end),
        }
    }
}

struct Painter<'a> {
    queries: &'a Queries,
    until: Instant,
    shown: Range<usize>,
    marks: Vec<Mark>,
}

impl Painter<'_> {
    fn mark(
        &mut self,
        place: &Place,
        range: &Range<usize>,
        depth: usize,
        pattern: usize,
        token: Token,
    ) {
        for out in place.out(range) {
            let range = out.start.max(self.shown.start)..out.end.min(self.shown.end);
            if !range.is_empty() {
                self.marks.push(Mark { range, depth, pattern, token });
            }
        }
    }

    fn log(&mut self, text: &Text, place: &Place) {
        let shown = place.into(self.shown.start)..place.into(self.shown.end);
        for Span { range, token } in log::spans(text, shown) {
            self.mark(place, &range, DEPTH_MAX, 0, token);
        }
    }

    /// Marks the part by its own tree instead of by that of the text.
    fn island(&mut self, syntax: Syntax, Island { range, text, tree }: &Island) {
        // What the whole of it is, the tree around it knows: a string may be
        // a key.
        let is_in_it = |mark: &Mark| {
            range.start <= mark.range.start && mark.range.end <= range.end && mark.range != *range
        };
        self.marks.retain(|mark| !is_in_it(mark));
        let rest = self.marks.len();
        let place = Place { parts: vec![(0..text.len(), range.start)] };
        self.tree(syntax, text, tree, &place, 0);
        let own = self.marks.split_off(rest);
        self.marks.extend(own.into_iter().filter(|mark| mark.range != *range));
    }

    fn tree(&mut self, syntax: Syntax, text: &Text, tree: &Tree, place: &Place, depth: usize) {
        let Some(colors) = self.queries.of(syntax) else { return };
        let mut cursor = QueryCursor::new();
        cursor.set_match_limit(BEGUN_MAX);
        cursor.set_byte_range(place.into(self.shown.start)..place.into(self.shown.end));
        let until = self.until;
        let mut in_time = |_: &_| go_on(until);
        let options = QueryCursorOptions::new().progress_callback(&mut in_time);
        let bytes = |node: Node<'_>| text.parts(node.byte_range());
        let mut found =
            cursor.matches_with_options(&colors.query, tree.root_node(), bytes, options);
        while let Some(one) = found.next() {
            for capture in one.captures() {
                let node = capture.node;
                let within = match colors.found[capture.index as usize] {
                    Found::Token(token) => {
                        self.mark(place, &node.byte_range(), depth, one.pattern_index, token);
                        continue;
                    }
                    Found::Within(syntax) => Some(Reads::Tree(syntax)),
                    Found::Named => named(node, text),
                };
                if let Some(within) = within
                    && depth + 1 < DEPTH_MAX
                {
                    self.within(within, node, text, place, depth + 1);
                }
            }
        }
    }

    /// Reads what is in `node` for itself.
    fn within(&mut self, reads: Reads, node: Node<'_>, text: &Text, place: &Place, depth: usize) {
        let shown = place.into(self.shown.start)..place.into(self.shown.end);
        let mut range = node.byte_range();
        if range.start >= shown.end || range.end <= shown.start {
            return;
        }
        if range.start + LEAD_MAX < shown.start {
            range.start = range.start.max(text.line_start(shown.start));
        }
        if range.end > shown.end + LEAD_MAX {
            range.end = text.floor(shown.end);
        }
        // What belongs to the block around it, as the `>` of a quote, is left
        // out.
        let mut parts = Vec::new();
        let mut at = range.start;
        let mut cursor = node.walk();
        let mut has_child = cursor.goto_first_child_for_byte(at).is_some();
        while has_child && cursor.node().start_byte() < range.end {
            if cursor.node().kind() == "block_continuation" {
                parts.push(at..cursor.node().start_byte().max(at));
                at = cursor.node().end_byte().min(range.end);
            }
            has_child = cursor.goto_next_sibling();
        }
        parts.push(at..range.end);
        self.parts(reads, &parts, text, place, depth);
    }

    /// Reads `parts` of a text as if they were one.
    fn parts(
        &mut self,
        reads: Reads,
        parts: &[Range<usize>],
        text: &Text,
        place: &Place,
        depth: usize,
    ) {
        let mut inside = String::new();
        let mut places = Vec::new();
        for out in parts.iter().flat_map(|part| place.out(part)) {
            places.push((inside.len()..inside.len() + out.len(), out.start));
            let from = place.into(out.start);
            inside.push_str(&text.slice(from..from + out.len()));
        }
        let place = Place { parts: places };
        let syntax = match reads {
            Reads::Log => return self.log(&inside.as_str().into(), &place),
            Reads::Tree(syntax) => syntax,
        };
        // The lines around the TOML at the head of a Markdown file are none
        // of it.
        if syntax == Syntax::Toml && inside.starts_with("+++") {
            inside = inside.replace("+++", "   ");
        }
        let until = self.until;
        if let Some(tree) = read(syntax, inside.as_bytes(), until) {
            self.tree(syntax, &inside.as_str().into(), &tree, &place, depth);
        }
    }
}

/// The tree of a small text; none when it is not done by `until`.
pub(crate) fn read(syntax: Syntax, bytes: &[u8], until: Instant) -> Option<Tree> {
    let mut in_time = |_: &_| go_on(until);
    let options = ParseOptions::new().progress_callback(&mut in_time);
    let mut parser = Parser::new();
    parser.set_language(&syntax.grammar()).ok()?;
    let mut from = |at: usize, _| bytes.get(at..).unwrap_or_default();
    parser.parse_with_options(&mut from, None, Some(options))
}

/// How a text in a text is read.
#[derive(Clone, Copy)]
enum Reads {
    Tree(Syntax),
    Log,
}

/// How the code in a block of Markdown is read, by the first word beside the
/// marks before it.
fn named(content: Node<'_>, text: &Text) -> Option<Reads> {
    // The mark of a quote may be between them.
    let mut before = successors(content.prev_named_sibling(), Node::prev_named_sibling).take(3);
    let info = before.find(|node| node.kind() == "info_string")?;
    let start = info.start_byte();
    // No name is as long.
    let words = text.slice(start..info.end_byte().min(text.floor(start + 32)));
    let is_apart = |sign: char| sign.is_whitespace() || matches!(sign, ',' | '{' | '}' | '.');
    let name = words.split(is_apart).find(|word| !word.is_empty())?;
    let language = Language::named(name)?;
    Some(Syntax::of(language).map_or(Reads::Log, Reads::Tree))
}

pub(crate) fn go_on(until: Instant) -> ControlFlow<()> {
    if Instant::now() < until { ControlFlow::Continue(()) } else { ControlFlow::Break(()) }
}

/// Spans that are apart, by the innermost of `marks` at each byte.
fn flatten(mut marks: Vec<Mark>, range: Range<usize>) -> (Range<usize>, Vec<Span>) {
    // What is around comes first, and of two for the same bytes the one that
    // counts comes last.
    marks.sort_unstable_by_key(|mark| {
        (mark.range.start, Reverse(mark.range.end), mark.depth, Reverse(mark.pattern))
    });
    let mut spans = Spans { all: Vec::new(), at: range.start };
    let mut around: Vec<(usize, Token)> = Vec::new();
    for Mark { range, token, .. } in marks {
        while let Some(&(end, token)) = around.last().filter(|(end, _)| *end <= range.start) {
            spans.up_to(end, Some(token));
            around.pop();
        }
        spans.up_to(range.start, around.last().map(|(_, token)| *token));
        let end = around.last().map_or(range.end, |(end, _)| range.end.min(*end));
        around.push((end, token));
    }
    while let Some((end, token)) = around.pop() {
        spans.up_to(end, Some(token));
    }
    let mut spans = spans.all;
    let end = spans.get(SPANS_MAX).map_or(range.end, |span| span.range.start);
    spans.truncate(SPANS_MAX);
    (range.start..end, spans)
}

struct Spans {
    all: Vec<Span>,
    at: usize,
}

impl Spans {
    fn up_to(&mut self, end: usize, token: Option<Token>) {
        let range = self.at..end;
        self.at = end.max(self.at);
        let Some(token) = token.filter(|_| !range.is_empty()) else { return };
        match self.all.last_mut() {
            Some(last) if last.range.end == range.start && last.token == token => {
                last.range.end = end;
            }
            _ => self.all.push(Span { range, token }),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::document::Document;

    fn mark(range: Range<usize>, token: Token) -> Mark {
        Mark { range, depth: 0, pattern: 0, token }
    }

    fn colored(language: Language, text: &str, range: Range<usize>) -> Vec<(&str, &'static str)> {
        let mut document = Document::new(text.into(), 1, language);
        document.finish();
        let until = Instant::now() + Duration::from_secs(20);
        let (told, spans) = document.colors(range.clone(), &Queries::default(), until);
        assert_eq!(told, range);
        spans.into_iter().map(|span| (&text[span.range], span.token.name())).collect()
    }

    #[test]
    fn the_innermost_mark_counts_and_of_two_the_first_pattern() {
        let other = Mark { pattern: 1, ..mark(5..6, Token::Key) };
        let marks = vec![
            mark(4..5, Token::Escape),
            mark(1..8, Token::String),
            other,
            mark(5..6, Token::Name),
            mark(8..9, Token::String),
        ];
        let span = |start, end, token| Span { range: start..end, token };
        let spans = vec![
            span(1, 4, Token::String),
            span(4, 5, Token::Escape),
            span(5, 6, Token::Name),
            span(6, 9, Token::String),
        ];
        assert_eq!(flatten(marks, 0..10), (0..10, spans));
        let many = (0..SPANS_MAX + 5).map(|at| mark(2 * at..2 * at + 1, Token::Key)).collect();
        let (told, spans) = flatten(many, 0..1 << 20);
        assert_eq!((told, spans.len()), (0..2 * SPANS_MAX, SPANS_MAX));
    }

    #[test]
    fn a_key_is_no_string_and_a_part_is_told_alone() {
        let text = r#"{"a": "b\n", "c": 1.5} // x"#;
        let all = colored(Language::JsonWithComments, text, 0..text.len());
        let told = [
            ("{", "punctuation"),
            ("\"a\"", "key"),
            (":", "punctuation"),
            ("\"b", "string"),
            ("\\n", "escape"),
            ("\"", "string"),
            (",", "punctuation"),
            ("\"c\"", "key"),
            (":", "punctuation"),
            ("1.5", "number"),
            ("}", "punctuation"),
            ("// x", "comment"),
        ];
        assert_eq!(all, told);
        assert_eq!(colored(Language::Json, text, 7..8), [("b", "string"),]);
    }

    #[test]
    fn code_in_markdown_has_the_colors_of_its_language() {
        let text = "\
# A *b* `c`

> ```rs
> fn a() {
> }
> ```

```json
[1]
```

```log
ERROR x
```
";
        let spans = colored(Language::Markdown, text, 0..text.len());
        for one in [
            ("# A ", "heading"),
            ("b", "emphasis"),
            ("c", "code"),
            ("fn", "keyword"),
            ("a", "function"),
            ("1", "number"),
            ("ERROR", "error"),
        ] {
            assert!(spans.contains(&one), "{one:?} is not in {spans:?}");
        }
    }

    #[test]
    fn what_is_at_the_head_of_a_markdown_file_is_read_too() {
        for (text, key) in [("---\na: 1\n---\n\nx\n", "a"), ("+++\na = 1\n+++\n\nx\n", "a")] {
            let spans = colored(Language::Markdown, text, 0..text.len());
            assert!(spans.contains(&(key, "key")) && spans.contains(&("1", "number")), "{spans:?}");
        }
    }

    #[test]
    fn a_style_in_html_is_css() {
        let text = "<style>a { color: red }</style>";
        let spans = colored(Language::Html, text, 0..text.len());
        assert!(spans.contains(&("color", "key")), "{spans:?}");
    }

    #[test]
    fn nothing_is_told_after_the_time_is_over() {
        let text = "[1, 2]\n".repeat(20_000);
        let mut document = Document::new(text.as_str().into(), 1, Language::Json);
        document.finish();
        let (_, spans) = document.colors(0..text.len(), &Queries::default(), Instant::now());
        assert!(spans.len() < SPANS_MAX);
    }
}
