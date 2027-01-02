// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a line that an app put at the prompt is drawn: in a color of its own
//! while it is as it was put there, and with who put it there below it.

use nu_ansi_term::Style;
use reedline::{AbbrExpandContext, Highlighter, Hinter, History, StyledText};

use super::Lines;
use crate::assist::ShellHinter;

impl Lines {
    /// The hints of `inner`, if there are any, and in their place who put the
    /// line there, in `style` or plain.
    pub fn label(&self, inner: Option<ShellHinter>, style: Option<Style>) -> Box<dyn Hinter> {
        Box::new(Label { lines: self.clone(), inner, style, labels: false })
    }

    /// The colors of `inner`, and `style` for a line as it was put there.
    pub fn shade(&self, inner: Box<dyn Highlighter>, style: Style) -> Box<dyn Highlighter> {
        Box::new(Shade { lines: self.clone(), inner, style })
    }
}

/// Who put the line there, below it.
struct Label {
    lines: Lines,
    inner: Option<ShellHinter>,
    /// How it is drawn; none where the shell has no colors.
    style: Option<Style>,
    /// Whether it shows now, where the hints else do.
    labels: bool,
}

impl Hinter for Label {
    fn handle(
        &mut self,
        line: &str,
        pos: usize,
        history: &dyn History,
        use_ansi_coloring: bool,
        cwd: &str,
    ) -> String {
        let mut state = self.lines.state();
        state.find_again(line);
        let standing = state.line.as_ref().filter(|_| !line.is_empty());
        self.labels = standing.is_some();
        match (standing, &self.style) {
            (Some(standing), Some(style)) => format!("\n{}", style.paint(standing.label())),
            (Some(standing), None) => format!("\n{}", standing.label()),
            (None, _) => {
                let hinter = self.inner.as_mut();
                hinter.map_or_else(String::new, |hinter| {
                    hinter.handle(line, pos, history, use_ansi_coloring, cwd)
                })
            }
        }
    }

    fn complete_hint(&self) -> String {
        let hinter = self.inner.as_ref().filter(|_| !self.labels);
        hinter.map_or_else(String::new, Hinter::complete_hint)
    }

    fn next_hint_token(&self) -> String {
        let hinter = self.inner.as_ref().filter(|_| !self.labels);
        hinter.map_or_else(String::new, Hinter::next_hint_token)
    }
}

/// The line as it was put there, in the color of what was not typed. Once the
/// person changed it, it has the colors of any other.
struct Shade {
    lines: Lines,
    inner: Box<dyn Highlighter>,
    style: Style,
}

impl Highlighter for Shade {
    fn highlight(&self, line: &str, cursor: usize) -> StyledText {
        let mut state = self.lines.state();
        state.find_again(line);
        if state.line.as_ref().is_none_or(|put| put.text != line) {
            return self.inner.highlight(line, cursor);
        }
        let mut styled = StyledText::default();
        styled.buffer.push((self.style, line.to_owned()));
        styled
    }

    fn should_expand_abbr(&self, line: &str, cursor: usize, context: AbbrExpandContext) -> bool {
        self.inner.should_expand_abbr(line, cursor, context)
    }
}
