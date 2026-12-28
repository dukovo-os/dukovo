//! A page as it reads, on the screen and on paper: headings, lists and
//! paragraphs, with their **strong** and *slanted* words. What else Markdown
//! has shows as it is written.

use std::borrow::Cow;
use std::ops::Range;

use dukui::prelude::*;
use dukui::{Mark, TextStyle, Weight};

/// What a page is made of, from the top.
#[derive(Debug, PartialEq)]
pub enum Block {
    /// A heading of this level, from 1.
    Heading(u8, String),
    Item(String),
    Paragraph(String),
}

impl Block {
    /// The block that `line` is by itself. One that begins a paragraph, or
    /// goes on with it, is none.
    fn of(line: &str) -> Option<Block> {
        if let Some(words) = line.strip_prefix("- ").or(line.strip_prefix("* ")) {
            return Some(Block::Item(words.trim().into()));
        }
        let words = line.trim_start_matches('#');
        let level = u8::try_from(line.len() - words.len())
            .ok()
            .filter(|level| (1..=6).contains(level));
        Some(Block::Heading(
            level?,
            words.strip_prefix(' ')?.trim().into(),
        ))
    }

    /// The block as it shows, a heading in the color `headings`.
    pub fn shown<C: 'static>(&self, headings: Token) -> Element<C> {
        match self {
            Block::Heading(level, words) => heading(*level, words, headings),
            Block::Item(words) => {
                row![text(Text::data("\u{2022}")), marked(words)].spacing(Space::Related)
            }
            Block::Paragraph(words) => marked(words).into_element(),
        }
    }
}

/// A heading of `level`, the larger the nearer it is to the top one.
fn heading<C: 'static>(level: u8, words: &str, color: Token) -> Element<C> {
    let size = match level {
        1 => 20.0,
        2 => 16.0,
        _ => 14.0,
    };
    let style = TextStyle::body().size(size).weight(Weight::Semibold);
    let words = marked(words).style(style).color(color);
    // The size says the level to the eye, and this to the screen reader.
    words.into_element().heading_level(level)
}

/// The blocks of the page that `lines` describe, each read once it is asked
/// for.
pub fn blocks<'a>(lines: impl Iterator<Item = Cow<'a, str>>) -> impl Iterator<Item = Block> {
    let mut lines = lines.map(|line| line.trim().to_owned()).peekable();
    std::iter::from_fn(move || {
        while lines.next_if(|line| line.is_empty()).is_some() {}
        let mut words = lines.next()?;
        if let Some(block) = Block::of(&words) {
            return Some(block);
        }
        while let Some(line) = lines.next_if(|line| !line.is_empty() && Block::of(line).is_none()) {
            words.push(' ');
            words.push_str(&line);
        }
        Some(Block::Paragraph(words))
    })
}

/// `written` with what stands between stars marked, in place of the stars.
fn marked(written: &str) -> dukui::Words {
    let (words, marks) = marks(written);
    marks
        .into_iter()
        .fold(text(Text::data(&words)), |shown, (range, mark)| {
            shown.marked([range], mark)
        })
}

/// The words that `written` shows, and where they are strong or slanted.
fn marks(written: &str) -> (String, Vec<(Range<usize>, Mark)>) {
    let (mut words, mut marks) = (String::new(), Vec::new());
    let mut rest = written;
    while let Some((before, from)) = rest.find('*').map(|at| rest.split_at(at)) {
        words.push_str(before);
        let (sign, mark) = if from.starts_with("**") {
            ("**", Mark::Strong)
        } else {
            ("*", Mark::Emphasis)
        };
        let inside = &from[sign.len()..];
        match inside.split_once(sign) {
            Some((inner, after)) if !inner.is_empty() && !inner.starts_with(' ') => {
                marks.push((words.len()..words.len() + inner.len(), mark));
                words.push_str(inner);
                rest = after;
            }
            // Stars that nothing ends are the person's own.
            _ => {
                words.push_str(sign);
                rest = inside;
            }
        }
    }
    words.push_str(rest);
    (words, marks)
}
