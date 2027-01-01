// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The commands a code editor has besides every text's: which it has for
//! what the app gave it, and why one cannot run now. `EditorWidget::event`
//! runs them.

use super::Code;
use super::widget::EditorWidget;
use crate::standard::Standard;
use crate::{CommandState, Text};

impl EditorWidget {
    /// The commands of `code`, the find bar's too.
    pub(super) fn code_standards(&self, code: &Code) -> Vec<(Standard, CommandState)> {
        let mut standards = Vec::new();
        if code.problems.is_some() {
            let state = if self.marks.problems.all().is_empty() {
                CommandState::unavailable(Text::message("dukui-editor-no-problems"))
            } else {
                CommandState::available()
            };
            standards.push((Standard::NextProblem, state.clone()));
            standards.push((Standard::PreviousProblem, state));
        }
        standards.push((Standard::ShowDetails, CommandState::available()));
        standards.extend(self.find_standards());
        standards.extend(self.line_standards(code));
        if code.folds.is_some() {
            let unavailable =
                || CommandState::unavailable(Text::message("dukui-editor-nothing-to-unfold"));
            let opens =
                if self.folded.is_empty() { unavailable() } else { CommandState::available() };
            standards.push((Standard::Fold, CommandState::available()));
            standards.push((Standard::FoldAll, CommandState::available()));
            standards.push((Standard::Unfold, opens.clone()));
            standards.push((Standard::UnfoldAll, opens));
        }
        standards
    }

    /// The commands on whole lines, and why they cannot run when they
    /// cannot.
    fn line_standards(&self, code: &Code) -> Vec<(Standard, CommandState)> {
        let unavailable = |reason: &'static str| CommandState::unavailable(Text::message(reason));
        let changing = || {
            if self.kind.read_only {
                unavailable("dukui-field-read-only")
            } else {
                CommandState::available()
            }
        };
        let comments = &code.typing.comments;
        let comment = if comments.line.is_none() && comments.block.is_none() {
            unavailable("dukui-editor-no-comments")
        } else {
            changing()
        };
        vec![
            (Standard::Duplicate, changing()),
            (Standard::MoveLineUp, changing()),
            (Standard::MoveLineDown, changing()),
            (Standard::DeleteLine, changing()),
            (Standard::ToggleComment, comment),
        ]
    }
}
