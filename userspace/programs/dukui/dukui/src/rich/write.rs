// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text written as Markdown that reads back as the same text.
//!
//! What has a sign in Markdown gets it where the rules of CommonMark are
//! sure to read it as one: a star beside a letter on the inside and a blank
//! or a full stop on the outside. Everywhere else the style is a tag that
//! `markdown` reads, such as `<strong>`, which is always read alike.

use dukui_text::TextAlign;

use super::words::{Link, SpanStyle, StyledText};
use super::{Block, BlockKind, Code, ListMark, NoteKind, Picture, RichText, Table};

impl RichText {
    /// The text as Markdown, which reads back as the same text.
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        // What stands before each line of a block, for each block it is in.
        let mut before: Vec<String> = Vec::new();
        let mut last: Option<&Block> = None;
        let mut numbers = Numbers::default();
        for block in self.blocks() {
            before.truncate(block.depth());
            let mut lines = written(block);
            if let Some(last) = last {
                // The first line of what is in an item that has no words
                // stands right under its mark.
                let begins = last.holds_more() && is_wordless(last) && block.depth > last.depth;
                if !begins && !is_tight(last, block) {
                    blank(&mut out, &before);
                }
            }
            let sign = numbers.sign(block);
            let (first, rest) = match &block.kind {
                BlockKind::Item(mark, _) => item_marks(*mark, sign),
                BlockKind::Quote(_) => ("> ".into(), "> ".into()),
                BlockKind::Note(kind, _) => {
                    let name = note_name(*kind);
                    lines = if lines.is_empty() { name.into() } else { format!("{name}\n{lines}") };
                    ("> ".into(), "> ".into())
                }
                _ => (String::new(), String::new()),
            };
            for (number, line) in lines.split('\n').enumerate() {
                let start = out.len();
                before.iter().for_each(|mark| out.push_str(mark));
                out.push_str(if number == 0 { &first } else { &rest });
                if line.is_empty() {
                    let kept = out.trim_end_matches(' ').len().max(start);
                    out.truncate(kept);
                }
                out.push_str(line);
                out.push('\n');
            }
            if block.holds_more() {
                before.push(rest);
            }
            last = Some(block);
        }
        out
    }
}

/// Ends a block with a line that has only the marks of the quotes around it.
fn blank(out: &mut String, before: &[String]) {
    let start = out.len();
    before.iter().for_each(|mark| out.push_str(mark));
    let kept = out.trim_end_matches(' ').len().max(start);
    out.truncate(kept);
    out.push('\n');
}

/// Whether `block` holds others and has no words itself.
fn is_wordless(block: &Block) -> bool {
    block.words().is_some_and(StyledText::is_empty)
        // The name of a note is a word.
        && !matches!(block.kind, BlockKind::Note(..))
}

/// Whether `block` can stand on the line after `last`, as items do.
fn is_tight(last: &Block, block: &Block) -> bool {
    let BlockKind::Item(mark, words) = &block.kind else { return false };
    let begins = match mark {
        ListMark::Number(number) => *number == 1 || block.depth <= last.depth,
        _ => true,
    };
    matches!(last.kind, BlockKind::Item(..)) && begins && !words.is_empty() && !is_wordless(last)
}

/// The numbers of the lists that are open, by how deep they stand.
#[derive(Default)]
struct Numbers(Vec<Option<(u32, char)>>);

impl Numbers {
    /// The sign after the number of `block`, for one that has a number. A
    /// number that does not follow the one before it begins a list, which
    /// Markdown sees by another sign.
    fn sign(&mut self, block: &Block) -> char {
        self.0.resize(block.depth() + 1, None);
        let open = &mut self.0[block.depth()];
        let BlockKind::Item(ListMark::Number(number), _) = block.kind else {
            *open = None;
            return '.';
        };
        let sign = match *open {
            Some((last, sign)) if number == last + 1 => sign,
            Some((_, '.')) => ')',
            _ => '.',
        };
        *open = Some((number, sign));
        sign
    }
}

/// What stands before the first line of an item and before its others.
fn item_marks(mark: ListMark, sign: char) -> (String, String) {
    match mark {
        ListMark::Bullet => ("- ".into(), "  ".into()),
        ListMark::Task(done) => (format!("- [{}] ", if done { 'x' } else { ' ' }), "  ".into()),
        ListMark::Number(number) => {
            let first = format!("{number}{sign} ");
            let rest = " ".repeat(first.len());
            (first, rest)
        }
    }
}

fn note_name(kind: NoteKind) -> &'static str {
    match kind {
        NoteKind::Note => "[!NOTE]",
        NoteKind::Tip => "[!TIP]",
        NoteKind::Important => "[!IMPORTANT]",
        NoteKind::Warning => "[!WARNING]",
        NoteKind::Caution => "[!CAUTION]",
    }
}

/// The lines of `block`, without the marks before them.
fn written(block: &Block) -> String {
    match &block.kind {
        BlockKind::Paragraph(words)
        | BlockKind::Item(_, words)
        | BlockKind::Quote(words)
        | BlockKind::Note(_, words) => words_in(words, Place::Lines),
        BlockKind::Heading(level, words) => {
            let marks = "#".repeat((*level).into());
            format!("{marks} {}", words_in(words, Place::Heading)).trim_end().to_owned()
        }
        BlockKind::Code(code) => fenced(code),
        BlockKind::Table(table) => rows(table),
        BlockKind::Picture(picture) => shown(picture),
        BlockKind::Break => "---".into(),
        BlockKind::Source(source) => source.clone(),
        BlockKind::Other(other) => words_in(other.words(), Place::Lines),
    }
}

/// Code between two fences that are longer than any in it.
fn fenced(code: &Code) -> String {
    let info = code.info();
    let sign = if info.contains('`') { '~' } else { '`' };
    let fence = sign.to_string().repeat(longest_run(code.text(), sign).max(2) + 1);
    let info = escaped(info, '\n', None, Place::Cell);
    let end = if code.text().is_empty() { "" } else { "\n" };
    format!("{fence}{info}\n{}{end}{fence}", code.text())
}

/// How many of `sign` stand next to each other in `text` at the most.
fn longest_run(text: &str, sign: char) -> usize {
    text.split(|character| character != sign).map(str::len).max().unwrap_or(0)
}

/// How many empty cells a table has written out at the most, those at the
/// ends of its rows. After them such rows are short, which reads back alike
/// for as many cells as a reader fills in: a small text can say a table of
/// many columns and rows, and written whole it would fill the memory.
const EMPTY_CELLS: usize = 1 << 20;

fn rows(table: &Table) -> String {
    let row = |cells: Vec<String>| format!("| {} |", cells.join(" | "));
    let mut left = EMPTY_CELLS;
    let mut cells = |number: usize| {
        let words = table.words_of(number);
        let empty = table.columns().len() - words.len();
        let empty = if number == 0 || empty <= left { empty } else { 0 };
        left = left.saturating_sub(empty);
        let words = words.iter().map(|words| within_a_cell(&words_in(words, Place::Cell)));
        row(words.chain(std::iter::repeat_n(String::new(), empty)).collect())
    };
    let sides = table.columns().iter().map(|side| match side {
        TextAlign::Start => "---".to_owned(),
        TextAlign::Center => ":-:".to_owned(),
        TextAlign::End => "--:".to_owned(),
    });
    let mut lines = vec![cells(0), row(sides.collect())];
    lines.extend((1..table.rows()).map(cells));
    lines.join("\n")
}

/// `words` with a stroke before each upright line, as in an address, which
/// would end the cell.
fn within_a_cell(words: &str) -> String {
    let mut out = String::with_capacity(words.len());
    let mut is_escaped = false;
    for character in words.chars() {
        if character == '|' && !is_escaped {
            out.push('\\');
        }
        out.push(character);
        is_escaped = character == '\\' && !is_escaped;
    }
    out
}

fn shown(picture: &Picture) -> String {
    let description = escaped(picture.description(), 'a', None, Place::Cell);
    let to = target(picture.address(), picture.title.as_deref());
    let shown = format!("![{description}]{to}");
    match picture.link() {
        Some(link) => format!("[{shown}]{}", target(link, None)),
        None => shown,
    }
}

/// Where a link or a picture goes, in the parentheses after its words.
fn target(address: &str, title: Option<&str>) -> String {
    let quoted = |text: &str, signs: &[char]| {
        let mut quoted = String::with_capacity(text.len());
        for character in text.chars() {
            if signs.contains(&character) {
                quoted.push('\\');
            }
            quoted.push(character);
        }
        quoted
    };
    let is_plain =
        |character: char| character.is_alphanumeric() || "-._~:/?#@!$'*+,;=%".contains(character);
    let address = if !address.is_empty() && address.chars().all(is_plain) {
        address.to_owned()
    } else {
        format!("<{}>", quoted(address, &['<', '>', '\\', '&']))
    };
    match title {
        Some(title) => format!("({address} \"{}\")", quoted(title, &['"', '\\', '&'])),
        None => format!("({address})"),
    }
}

/// Where words stand, which says what of them could be read as something
/// else.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// On lines of their own, where a line can begin a block.
    Lines,
    /// On the line of a heading, which signs like its own can end.
    Heading,
    /// In a cell or beside a mark, on one line.
    Cell,
}

/// The parts of a style, from the outermost to the innermost.
const PARTS: usize = 8;

/// The words of a block, with the signs of their styles.
fn words_in(words: &StyledText, place: Place) -> String {
    let runs: Vec<(&str, SpanStyle)> = words.runs().collect();
    let mut out = String::with_capacity(words.text().len());
    write_part(&mut out, &runs, 0, None, place);
    if place == Place::Heading {
        // Signs like its own that end a heading are no part of its words.
        let kept = out.trim_end_matches('#').len();
        let signs = out.len() - kept;
        out.truncate(kept);
        out.push_str(&"\\#".repeat(signs));
    }
    out
}

/// Writes `runs`, whose styles are written from `part` on. `after` is what
/// stands behind them.
fn write_part(
    out: &mut String,
    runs: &[(&str, SpanStyle)],
    part: usize,
    after: Option<char>,
    place: Place,
) {
    if part == PARTS {
        for (number, (text, style)) in runs.iter().enumerate() {
            let next = runs.get(number + 1).and_then(|(text, _)| text.chars().next()).or(after);
            if style.source {
                out.push_str(text);
            } else {
                let last = out.chars().next_back().unwrap_or('\n');
                out.push_str(&escaped(text, last, next, place));
            }
        }
        return;
    }
    let mut rest = runs;
    while let Some((_, style)) = rest.first() {
        let same = rest.iter().take_while(|(_, other)| is_alike(style, other, part)).count();
        let (group, others) = rest.split_at(same);
        rest = others;
        let next = rest.first().and_then(|(text, _)| text.chars().next()).or(after);
        let Some(signs) = Signs::of(style, part) else {
            write_part(out, group, part + 1, next, place);
            continue;
        };
        if let Signs::Code = signs
            && let [(code, _)] = group
            && let Some(code) = between_ticks(code, place)
        {
            out.push_str(&code);
            continue;
        }
        // The words inside begin a stretch: what is before them is a sign.
        let mut inside = String::from(">");
        write_part(&mut inside, group, part + 1, None, place);
        let inside = &inside[1..];
        signs.write(out, inside, group, next);
    }
}

/// Whether two styles are alike in the part `part`.
fn is_alike(one: &SpanStyle, other: &SpanStyle, part: usize) -> bool {
    match part {
        0 => one.link == other.link,
        1 => one.color == other.color,
        2 => one.strong == other.strong,
        3 => one.emphasis == other.emphasis,
        4 => one.struck == other.struck,
        5 => one.underlined == other.underlined,
        6 => one.key == other.key,
        _ => one.code == other.code,
    }
}

/// How a style is written around its words.
enum Signs<'a> {
    Link(&'a Link),
    Color(&'static str),
    /// Signs that need the right letters around them, or else a tag.
    Marks(&'static str, &'static str),
    Tag(&'static str),
    Code,
}

impl Signs<'_> {
    fn of(style: &SpanStyle, part: usize) -> Option<Signs<'_>> {
        match part {
            0 => style.link.as_ref().map(Signs::Link),
            1 => style.color.map(|color| Signs::Color(color.name())),
            2 => style.strong.then_some(Signs::Marks("**", "strong")),
            3 => style.emphasis.then_some(Signs::Marks("*", "em")),
            4 => style.struck.then_some(Signs::Marks("~~", "del")),
            5 => style.underlined.then_some(Signs::Tag("u")),
            6 => style.key.then_some(Signs::Tag("kbd")),
            _ => style.code.then_some(Signs::Code),
        }
    }

    fn write(
        self,
        out: &mut String,
        inside: &str,
        group: &[(&str, SpanStyle)],
        next: Option<char>,
    ) {
        let tagged = |out: &mut String, tag: &str| {
            out.push_str(&format!("<{tag}>{inside}</{tag}>"));
        };
        match self {
            Signs::Link(link) => {
                let address = link.as_str();
                let is_itself = matches!(group, [(text, _)] if *text == address)
                    && link.title().is_none()
                    && inside == address
                    && (address.starts_with("https://") || address.starts_with("http://"))
                    && !address.contains([' ', '<', '>', '&', '\\']);
                if is_itself {
                    out.push_str(&format!("<{address}>"));
                } else {
                    out.push_str(&format!("[{inside}]{}", target(address, link.title())));
                }
            }
            Signs::Color(name) => {
                out.push_str(&format!("<span class=\"{name}\">{inside}</span>"));
            }
            Signs::Marks(mark, _) if are_sure(out, inside, next) => {
                out.push_str(&format!("{mark}{inside}{mark}"));
            }
            Signs::Marks(_, tag) | Signs::Tag(tag) => tagged(out, tag),
            Signs::Code => tagged(out, "code"),
        }
    }
}

/// Whether stars around `inside`, which come after `before` and stand before
/// `next`, are sure to be read as a pair (CommonMark's rules of flanking).
fn are_sure(before: &str, inside: &str, next: Option<char>) -> bool {
    let is_mark = |character: char| matches!(character, '*' | '~' | '_' | '\\');
    let is_open = |character: Option<char>| {
        character.is_none_or(|character| {
            character == ' '
                || character == '\n'
                || character.is_ascii_punctuation() && !is_mark(character)
        })
    };
    let beside = |character: char, outside: Option<char>| {
        character.is_alphanumeric()
            || character.is_ascii_punctuation() && !is_mark(character) && is_open(outside)
    };
    let before = before.chars().next_back();
    let (Some(first), Some(last)) = (inside.chars().next(), inside.chars().next_back()) else {
        return false;
    };
    !before.is_some_and(is_mark) && beside(first, before) && beside(last, next)
}

/// `code` between ticks, where that keeps every sign of it.
fn between_ticks(code: &str, place: Place) -> Option<String> {
    let breaks = code.contains(['\n', '\t']) || place == Place::Cell && code.contains(['|', '\\']);
    if breaks || code.trim_matches(' ').is_empty() {
        return None;
    }
    let ticks = "`".repeat(longest_run(code, '`') + 1);
    let edge = |character| code.starts_with(character) || code.ends_with(character);
    let pad = if edge('`') || edge(' ') { " " } else { "" };
    Some(format!("{ticks}{pad}{code}{pad}{ticks}"))
}

/// `text` with a stroke before each sign that Markdown could read. `last`
/// stands before it and `next` behind it.
fn escaped(text: &str, last: char, next: Option<char>, place: Place) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = last;
    let mut begins = last == '\n' && place == Place::Lines;
    let mut characters = text.char_indices().peekable();
    while let Some((at, character)) = characters.next() {
        let follows = characters.peek().map(|(_, character)| *character).or(next);
        let signs = |other: Option<char>| other.is_none_or(|other| !other.is_whitespace());
        let is_blank = matches!(character, ' ' | '\t');
        let is_edge = matches!(last, '\n') || matches!(follows, None | Some('\n'));
        match character {
            '\n' if place == Place::Lines && last != '\n' => out.push_str("\\\n"),
            '\n' => out.push_str("<br>"),
            '\t' => out.push_str("&#9;"),
            // A blank at the end of a line is no part of it for Markdown.
            _ if is_edge && character.is_whitespace() => {
                out.push_str(&format!("&#{};", u32::from(character)));
            }
            '\\' | '*' | '`' | '[' | ']' | '~' | '|' => out.extend(['\\', character]),
            // Before a link it would make a picture of it.
            '!' if characters.peek().is_none() => out.push_str("\\!"),
            '<' | '&' if signs(follows) => out.extend(['\\', character]),
            '_' if !(last.is_alphanumeric() && follows.is_some_and(char::is_alphanumeric)) => {
                out.push_str("\\_");
            }
            '#' | '>' | '-' | '+' | '=' | ':' if begins => out.extend(['\\', character]),
            '.' | ')' if place == Place::Lines && ends_number(&text[..at], &out) => {
                out.extend(['\\', character]);
            }
            _ => out.push(character),
        }
        begins = place == Place::Lines && (character == '\n' || begins && is_blank);
        last = character;
    }
    out
}

/// Whether the line that `text` ends with has nothing but a number, which a
/// full stop would make an item of a list.
fn ends_number(text: &str, written: &str) -> bool {
    let line = text.rsplit('\n').next().unwrap_or_default();
    // A number that goes on from another run is found by what is written.
    !line.is_empty()
        && line.len() <= 9
        && line.bytes().all(|byte| byte.is_ascii_digit())
        && written.ends_with(line)
}
