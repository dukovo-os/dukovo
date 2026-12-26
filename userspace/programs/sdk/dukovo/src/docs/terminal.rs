// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A developer page as a terminal shows it: words wrapped at its width,
//! code as it is, so that it can be copied, and tables that fit. Where
//! there is color, it says what is bold and what is code; elsewhere the
//! marks of Markdown say what is a heading and what is code.

use super::markdown::{Block, Span};
use crate::say::{Say, Tone};

/// The spaces before code and before what a term means.
const INDENT: usize = 4;

/// The spaces between two columns of a table.
const GAP: usize = 2;

/// Parts that lie deep in others still have this many columns, however
/// narrow the terminal is.
const NARROWEST: usize = 16;

/// How pages are laid out.
pub struct Layout<'a> {
    /// How the terminal shows color.
    pub say: Say,
    /// The page that a link leads to, by its address from this one, when
    /// that says more than the link's words, which come second.
    pub names: &'a dyn Fn(&str, &str) -> Option<String>,
}

/// A line, and the columns it takes, which color adds none to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Line {
    text: String,
    width: usize,
}

/// What stands between two spaces: runs of letters, each in its tone.
#[derive(Default)]
struct Word {
    runs: Vec<(Option<Tone>, String)>,
}

impl Word {
    fn width(&self) -> usize {
        self.runs.iter().map(|(_, text)| text.chars().count()).sum()
    }
}

impl Layout<'_> {
    /// The lines that show `blocks` in `width` columns, with an empty line
    /// between two parts.
    #[must_use]
    pub fn lines(&self, blocks: &[Block], width: usize) -> Vec<String> {
        let mut lines = Vec::new();
        for block in blocks {
            let shown = self.block(block, width);
            if !lines.is_empty() && !shown.is_empty() {
                lines.push(String::new());
            }
            lines.extend(shown);
        }
        lines
    }

    fn block(&self, block: &Block, width: usize) -> Vec<String> {
        let width = width.max(NARROWEST);
        match block {
            Block::Heading(level, words) => self.heading(*level, words, width),
            Block::Paragraph(words) => self.text(words, width),
            Block::Code { title, lines } => self.code(title.as_deref(), lines),
            Block::List { first, items } => self.list(*first, items, width),
            Block::Terms(terms) => self.terms(terms, width),
            Block::Table { head, rows } => self.table(head, rows, width),
            Block::Note(inside) => {
                let lines = self.lines(inside, width.saturating_sub(2));
                let bar = self.say.tone(Tone::Faint, "|");
                lines.iter().map(|line| format!("{bar} {line}").trim_end().to_string()).collect()
            }
            Block::Picture { shows, caption } => {
                let mut words = vec![(Some(Tone::Faint), format!("[Picture: {shows}]"))];
                words.extend(caption.iter().map(|caption| (None, format!(" {caption}"))));
                self.set(&words, width)
            }
            Block::Rule => vec![self.say.tone(Tone::Faint, &"-".repeat(width.min(40)))],
        }
    }

    fn heading(&self, level: usize, words: &[Span], width: usize) -> Vec<String> {
        // Bold is all that a heading has on a terminal, code in it or not.
        let words: String = words.iter().map(|span| span.text.as_str()).collect();
        let marks =
            if self.say.has_color() { String::new() } else { format!("{} ", "#".repeat(level)) };
        self.set(&[(Some(Tone::Strong), format!("{marks}{words}"))], width)
    }

    fn text(&self, words: &[Span], width: usize) -> Vec<String> {
        self.set(&self.runs(words), width)
    }

    fn code(&self, title: Option<&str>, code: &[String]) -> Vec<String> {
        let title = title.map(|title| self.say.tone(Tone::Faint, title));
        let code = code.iter().map(|line| {
            if line.trim().is_empty() { String::new() } else { indented(line, INDENT) }
        });
        title.into_iter().chain(code).collect()
    }

    fn list(&self, first: Option<u64>, items: &[Vec<Block>], width: usize) -> Vec<String> {
        let marks: Vec<String> = match first {
            Some(first) => {
                (first..).take(items.len()).map(|number| format!("{number}. ")).collect()
            }
            None => vec!["- ".to_string(); items.len()],
        };
        let column = marks.iter().map(String::len).max().unwrap_or_default();
        let mut lines = Vec::new();
        // Items of more than a paragraph stand apart, as they do on a page.
        let apart = items.iter().any(|item| {
            item.iter().filter(|block| !matches!(block, Block::List { .. })).count() > 1
        });
        for (mark, item) in marks.iter().zip(items) {
            if apart && !lines.is_empty() {
                lines.push(String::new());
            }
            let width = width.saturating_sub(column);
            let inside = if apart {
                self.lines(item, width)
            } else {
                // A list below an item's words follows them at once.
                item.iter().flat_map(|block| self.block(block, width)).collect()
            };
            let mut inside = inside.into_iter();
            let begin = inside.next().unwrap_or_default();
            lines.push(format!("{mark:>column$}{begin}").trim_end().to_string());
            lines.extend(inside.map(|line| indented(&line, column)));
        }
        lines
    }

    fn terms(&self, terms: &[(Vec<Span>, Vec<Block>)], width: usize) -> Vec<String> {
        let mut lines = Vec::new();
        for (term, meaning) in terms {
            if !lines.is_empty() {
                lines.push(String::new());
            }
            lines.extend(self.text(term, width));
            let meaning = self.lines(meaning, width.saturating_sub(INDENT));
            lines.extend(meaning.iter().map(|line| indented(line, INDENT)));
        }
        lines
    }

    /// A table with its columns beside each other, or, where not even
    /// their longest words fit, with the cells of a row below each other.
    fn table(&self, head: &[Vec<Span>], rows: &[Vec<Vec<Span>>], width: usize) -> Vec<String> {
        let head: Vec<Vec<Run>> = head
            .iter()
            .map(|cell| {
                let words = self.runs(cell);
                words.into_iter().map(|(tone, text)| (tone.or(Some(Tone::Strong)), text)).collect()
            })
            .collect();
        let rows: Vec<Vec<Vec<Run>>> =
            rows.iter().map(|row| row.iter().map(|cell| self.runs(cell)).collect()).collect();
        let gaps = GAP * head.len().saturating_sub(1);
        let Some(widths) = widths(&head, &rows, width.saturating_sub(gaps)) else {
            return self.cards(&head, &rows, width);
        };
        let mut lines = self.row(&head, &widths);
        let below = widths.iter().map(|width| "-".repeat(*width)).collect::<Vec<_>>();
        lines.push(self.say.tone(Tone::Faint, &below.join(&" ".repeat(GAP))));
        lines.extend(rows.iter().flat_map(|row| self.row(row, &widths)));
        lines
    }

    /// One row, of as many lines as its longest cell takes.
    fn row(&self, cells: &[Vec<Run>], widths: &[usize]) -> Vec<String> {
        let cells: Vec<Vec<Line>> =
            cells.iter().zip(widths).map(|(cell, width)| self.fill(cell, *width)).collect();
        let height = cells.iter().map(Vec::len).max().unwrap_or_default();
        (0..height)
            .map(|at| {
                let mut line = String::new();
                for (cell, width) in cells.iter().zip(widths) {
                    let part = cell.get(at).cloned().unwrap_or_default();
                    line.push_str(&part.text);
                    line.push_str(&" ".repeat(width.saturating_sub(part.width) + GAP));
                }
                line.trim_end().to_string()
            })
            .collect()
    }

    /// Each row as its cells below each other, each after its column's
    /// name.
    fn cards(&self, head: &[Vec<Run>], rows: &[Vec<Vec<Run>>], width: usize) -> Vec<String> {
        let mut lines = Vec::new();
        for row in rows {
            if !lines.is_empty() {
                lines.push(String::new());
            }
            for (name, cell) in head.iter().zip(row).filter(|(_, cell)| !cell.is_empty()) {
                let named: Vec<Run> = name
                    .iter()
                    .cloned()
                    .chain([(None, ": ".to_string())])
                    .chain(cell.clone())
                    .collect();
                lines.extend(self.set(&named, width));
            }
        }
        lines
    }

    /// The words of a page with the tone each has.
    fn runs(&self, spans: &[Span]) -> Vec<Run> {
        let mut runs: Vec<Run> = Vec::new();
        for (at, span) in spans.iter().enumerate() {
            runs.push(match (span.style.is_code, span.style.is_strong) {
                (true, _) if self.say.has_color() => (Some(Tone::Place), span.text.clone()),
                (true, _) => (None, format!("`{}`", span.text)),
                (false, true) => (Some(Tone::Strong), span.text.clone()),
                (false, false) => (None, span.text.clone()),
            });
            let next = spans.get(at + 1).and_then(|next| next.leads_to.as_ref());
            if let Some(address) = span.leads_to.as_ref().filter(|address| next != Some(address))
                && let Some(name) = (self.names)(address, &words_of(spans, at))
            {
                runs.push((Some(Tone::Faint), format!(" ({name})")));
            }
        }
        runs
    }

    fn set(&self, runs: &[Run], width: usize) -> Vec<String> {
        self.fill(runs, width).into_iter().map(|line| line.text).collect()
    }

    /// `runs` in lines of at most `width` columns, broken at spaces. A word
    /// wider than a line stands alone.
    fn fill(&self, runs: &[Run], width: usize) -> Vec<Line> {
        let mut lines = Vec::new();
        let mut line: Vec<Word> = Vec::new();
        let mut taken = 0;
        for word in words(runs) {
            let wide = word.width();
            if !line.is_empty() && taken + 1 + wide > width {
                lines.push(self.line(&line));
                line.clear();
                taken = 0;
            }
            taken += wide + usize::from(!line.is_empty());
            line.push(word);
        }
        if !line.is_empty() {
            lines.push(self.line(&line));
        }
        lines
    }

    /// `words` with a space between them, those of one tone in one run of
    /// it.
    fn line(&self, words: &[Word]) -> Line {
        let mut runs: Vec<Run> = Vec::new();
        for word in words {
            let mut space = if runs.is_empty() { "" } else { " " };
            for (tone, text) in &word.runs {
                match runs.last_mut() {
                    Some((last, before)) if last == tone => {
                        before.push_str(space);
                        before.push_str(text);
                    }
                    _ => runs.extend([(None, space.to_string()), (*tone, text.clone())]),
                }
                space = "";
            }
        }
        let width = runs.iter().map(|(_, text)| text.chars().count()).sum();
        let toned = |(tone, text): &Run| match tone {
            Some(tone) if !text.is_empty() => self.say.tone(*tone, text),
            _ => text.clone(),
        };
        Line { text: runs.iter().map(toned).collect(), width }
    }
}

/// Letters in one tone.
type Run = (Option<Tone>, String);

/// All words of the link that the span at `at` ends.
fn words_of(spans: &[Span], at: usize) -> String {
    let leads_to = &spans[at].leads_to;
    let begin = spans[..at].iter().rposition(|span| span.leads_to != *leads_to);
    let first = begin.map_or(0, |before| before + 1);
    spans[first..=at].iter().map(|span| span.text.as_str()).collect()
}

/// `runs` cut at their spaces.
fn words(runs: &[Run]) -> Vec<Word> {
    let mut words = Vec::new();
    let mut word = Word::default();
    for (tone, text) in runs {
        for (at, part) in text.split(char::is_whitespace).enumerate() {
            if at > 0 && !word.runs.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            if !part.is_empty() {
                word.runs.push((*tone, part.to_string()));
            }
        }
    }
    if !word.runs.is_empty() {
        words.push(word);
    }
    words
}

fn indented(line: &str, columns: usize) -> String {
    if line.is_empty() { String::new() } else { format!("{:columns$}{line}", "") }
}

/// The widths of the columns of a table that takes at most `width`: as wide
/// as their longest cells, or narrower ones that have the longest words
/// whole. None if those do not fit.
fn widths(head: &[Vec<Run>], rows: &[Vec<Vec<Run>>], width: usize) -> Option<Vec<usize>> {
    let of_column = |at: usize| rows.iter().filter_map(move |row| row.get(at)).chain(head.get(at));
    let whole = |cell: &Vec<Run>| {
        let widths: Vec<usize> = words(cell).iter().map(Word::width).collect();
        widths.iter().sum::<usize>() + widths.len().saturating_sub(1)
    };
    let longest = |cell: &Vec<Run>| words(cell).iter().map(Word::width).max().unwrap_or_default();
    let columns = 0..head.len();
    let wanted: Vec<usize> =
        columns.clone().map(|at| of_column(at).map(whole).max().unwrap_or_default()).collect();
    let mut widths: Vec<usize> =
        columns.map(|at| of_column(at).map(longest).max().unwrap_or_default()).collect();
    let mut left = width.checked_sub(widths.iter().sum())?;
    // What is left goes to the narrowest column that wants more, a column
    // of the terminal at a time, so that no long text takes it all.
    while left > 0
        && let Some(at) =
            (0..widths.len()).filter(|at| widths[*at] < wanted[*at]).min_by_key(|at| widths[*at])
    {
        widths[at] += 1;
        left -= 1;
    }
    Some(widths)
}

#[cfg(test)]
mod tests {
    use super::super::markdown::read;
    use super::*;
    use crate::say::Form;

    fn shown_by(say: Say, text: &str, width: usize) -> String {
        let names = |address: &str, words: &str| {
            (address == "lists.md" && words != "Lists").then(|| "Lists".to_string())
        };
        Layout { say, names: &names }.lines(&read(text), width).join("\n")
    }

    fn shown(text: &str, width: usize) -> String {
        shown_by(Say::uncolored(Form::Lines), text, width)
    }

    #[test]
    fn words_are_wrapped_and_code_is_not() {
        let code = "let everything = that_stands_on_one_line(of_the_file);";
        assert_eq!(
            shown(
                &format!(
                    "# A page\n\nOne two three four\nfive.\n\n```rust title=\"a.rs\"\n{code}\n\n\tb\n```\n"
                ),
                16
            ),
            format!("# A page\n\nOne two three\nfour five.\n\na.rs\n    {code}\n\n    \tb")
        );
    }

    #[test]
    fn color_says_what_marks_say_without_it() {
        let text = "## A `b`\n\nThe **bold words** and `code`.\n";
        assert_eq!(shown(text, 80), "## A b\n\nThe bold words and `code`.");
        assert_eq!(
            shown_by(Say::colored(), text, 80),
            "\x1b[1mA b\x1b[0m\n\nThe \x1b[1mbold words\x1b[0m and \x1b[34mcode\x1b[0m."
        );
        // Each line has its own color, so that none runs on into the next.
        assert_eq!(
            shown_by(Say::colored(), "**aaaaaaaa bbbbbbbb cc**", 17),
            "\x1b[1maaaaaaaa bbbbbbbb\x1b[0m\n\x1b[1mcc\x1b[0m"
        );
    }

    #[test]
    fn a_link_names_its_page_when_its_words_do_not() {
        assert_eq!(
            shown("See [how rows work](lists.md), [Lists](lists.md) and [`x`](b.md).", 80),
            "See how rows work (Lists), Lists and `x`."
        );
        assert_eq!(shown("[all `of` it](lists.md)", 80), "all `of` it (Lists)");
    }

    #[test]
    fn lists_terms_notes_and_pictures_are_set_apart() {
        assert_eq!(
            shown("- one two three four\n- b\n  - c\n", 16),
            "- one two three\n  four\n- b\n  - c"
        );
        assert_eq!(
            shown("9. a\n10. b\n\n    ```\n    x\n\n    y\n    ```\n", 20),
            " 9. a\n\n10. b\n\n        x\n\n        y"
        );
        assert_eq!(shown("a\n: b c\n\nd\n: e\n", 80), "a\n    b c\n\nd\n    e");
        assert_eq!(shown("> a\n>\n> b\n", 80), "| a\n|\n| b");
        assert_eq!(shown("![A list](a.webp \"Two rows.\")", 80), "[Picture: A list] Two rows.");
    }

    #[test]
    fn a_table_is_as_wide_as_its_words_or_as_the_terminal() {
        let text = "| Key | What it does |\n|---|---|\n| `a` | Copies the row that is chosen |\n| b | Ends |\n";
        assert_eq!(
            shown(text, 80),
            "Key  What it does\n---  -----------------------------\n\
             `a`  Copies the row that is chosen\nb    Ends"
        );
        assert_eq!(
            shown(text, 20),
            "Key  What it does\n---  ---------------\n\
             `a`  Copies the row\n     that is chosen\nb    Ends"
        );
    }

    #[test]
    fn a_table_too_wide_for_its_words_shows_each_row_by_itself() {
        let text = "| Name | What |\n|---|---|\n| `a_long_name` | another_long_one |\n| b | c |\n";
        assert_eq!(
            shown(text, 20),
            "Name: `a_long_name`\nWhat:\nanother_long_one\n\nName: b\nWhat: c"
        );
    }

    #[test]
    fn a_narrow_terminal_still_shows_what_lies_deep() {
        let deep = shown("- a\n  - b\n    - c\n      - d is a longer one than fits\n", 5);
        assert!(deep.contains("- d is a longer"), "{deep}");
    }
}
