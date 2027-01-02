// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An editor beside the page that its text makes, which scrolls with it
//! (`RichTextView::scrolls_with`), or in turns with it (`Cx::reveal`). How
//! the two are held together is said in `controls::rich::together`.

use super::widget::EditorWidget;

impl EditorWidget {
    /// The line that the page beside it is to show, counted from 0, with how
    /// far in it in the fraction, and the line behind the text's end.
    pub(crate) fn line_shown(&mut self) -> (f64, f64) {
        self.input.line_shown(&self.work)
    }

    /// Whether some of the text is out of view.
    pub(crate) fn scrolls(&self) -> bool {
        self.input.is_taller()
    }

    /// Scrolls to where the page beside it is, at `line`. Returns whether the
    /// text moves.
    pub(crate) fn go_beside(&mut self, line: f64) -> bool {
        self.input.show_line(&self.work, line)
    }

    /// Has the next layout bring line `line`, counted from 0, to the top.
    pub(crate) fn reveal_line(&mut self, line: usize) {
        self.input.go_to_line(&self.work, line);
    }
}
