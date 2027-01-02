// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Editor of code page: an editor with everything it has, and switches
//! for some of it.

use dukui::prelude::*;
use dukui::{Edit, TextDocument};

use crate::code::LookCommand;

use super::shown;

/// What the editor shows at first: a word the program does not know, a space
/// that breaks no line, and a letter of no width inside a name.
const RUN: &str = "// Counts the laps of a greyhound.
fn main() {
    let laps = 3;
    for lap in 1..=laps {
        println!(\"lap {lap}\");
    }
    rest(lps);
}

fn rest(laps: u32) {
\tif laps > 2 {
\t\tprintln!(\"a\u{a0}long nap\"); // zero\u{200b}width
\t}
}
";

pub struct Source {
    text: TextDocument,
    looks: Looks,
    stops: bool,
    numbers: bool,
    wrap: bool,
    spaces: bool,
}

/// What the program sees in the text.
struct Looks {
    colors: Decorations,
    problems: Diagnostics<SourceCommand>,
    marks: GutterMarks<SourceCommand>,
}

#[derive(Commands)]
#[commands(uses(LookCommand))]
pub enum SourceCommand {
    /// Changes the text.
    #[command(internal)]
    Edit(Edit),
    /// Shows or hides the line numbers.
    #[command(view)]
    Numbers(bool),
    /// Wraps the lines at the editor's width.
    #[command(view)]
    Wrap(bool),
    /// Shows or hides the spaces and tabs.
    #[command(view)]
    Spaces(bool),
    /// Writes the name that was meant.
    Correct,
    /// Has the program stop at the loop, or not.
    Stop,
}

impl Default for Source {
    fn default() -> Source {
        let text = TextDocument::from(RUN);
        let looks = Looks::of(&text, true);
        Source { text, looks, stops: true, numbers: true, wrap: false, spaces: false }
    }
}

impl Looks {
    // ANCHOR: look
    /// Looks at `document`: its colors, its mistakes and, where the program
    /// `stops`, a mark.
    fn of(document: &TextDocument, stops: bool) -> Looks {
        let text = document.to_string();
        let problems = Diagnostics::new(
            document,
            text.match_indices("lps").map(|(at, name)| {
                Diagnostic::new(at..at + name.len(), Severity::Mistake, t!("source-unknown-name"))
                    .fix(SourceCommand::Correct)
            }),
        );
        let stop = text.find("for ").filter(|_| stops).map(|at| {
            GutterMark::new(at, "media-playback-pause", t!("source-stops"))
                .command(SourceCommand::Stop)
        });
        let (colors, marks) = (colors(document), GutterMarks::new(document, stop));
        Looks { colors, problems, marks }
    }
    // ANCHOR_END: look
}

// ANCHOR: colors
/// The words of the language in `document`, and its comments.
pub(super) fn colors(document: &TextDocument) -> Decorations {
    let text = document.to_string();
    let mut colors = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let code = line.find("//").unwrap_or(line.len());
        for word in ["fn", "let", "for", "in", "if"] {
            let found = line[..code].match_indices(word).filter(|(start, _)| {
                let letter = |at: Option<char>| at.is_some_and(char::is_alphanumeric);
                let after = line[start + word.len()..].chars().next();
                !letter(line[..*start].chars().next_back()) && !letter(after)
            });
            colors.extend(found.map(|(start, _)| {
                let range = at + start..at + start + word.len();
                Decoration::new(range).color(Token::Link)
            }));
        }
        let comment = at + code..at + line.trim_end().len().max(code);
        colors.push(Decoration::new(comment).color(Token::Muted));
        at += line.len();
    }
    Decorations::new(document, colors)
}
// ANCHOR_END: colors

impl Component for Source {
    type Command = SourceCommand;

    fn view(&self) -> Element<SourceCommand> {
        // ANCHOR: editor
        let editor = code_editor(&self.text, SourceCommand::Edit)
            .accessible_name(t!("source-editor"))
            .decorations(&self.looks.colors)
            .diagnostics(&self.looks.problems)
            .gutter(&self.looks.marks)
            .line_numbers(self.numbers)
            .wrap(self.wrap)
            .show_spaces(self.spaces)
            .folds(&Folds::by_indentation())
            .indent(Indent::of(&self.text))
            .pairs([('(', ')'), ('{', '}'), ('[', ']'), ('"', '"')])
            .comments(Some("//"), Some(("/*", "*/")))
            .height(Length::Fixed(320.0));
        // ANCHOR_END: editor
        let switches = wrap![
            toggle(self.numbers, SourceCommand::Numbers),
            toggle(self.wrap, SourceCommand::Wrap),
            toggle(self.spaces, SourceCommand::Spaces),
            button(SourceCommand::Stop),
        ];
        shown(t!("caption-source"), col![switches, editor])
    }

    fn run(&mut self, command: SourceCommand, cx: &mut Cx<Source>) {
        match command {
            SourceCommand::Edit(edit) => {
                if let Ok(inverse) = self.text.apply(edit) {
                    cx.undo(SourceCommand::Edit(inverse));
                }
                self.looks = Looks::of(&self.text, self.stops);
            }
            SourceCommand::Numbers(numbers) => self.numbers = numbers,
            SourceCommand::Wrap(wrap) => self.wrap = wrap,
            SourceCommand::Spaces(spaces) => self.spaces = spaces,
            SourceCommand::Correct => {
                if let Some(at) = self.text.find("lps") {
                    self.run(SourceCommand::Edit(Edit::replace(at..at + 3, "laps")), cx);
                }
            }
            SourceCommand::Stop => {
                self.stops = !self.stops;
                self.looks = Looks::of(&self.text, self.stops);
            }
        }
    }
}
