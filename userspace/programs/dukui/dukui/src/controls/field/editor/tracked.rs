// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The marks an editor keeps on its text, as the app gave them: taken anew
//! when the app gives others, and moved with the text through every edit
//! until then. When a mark is beside its word after an edit, look at `marks`;
//! when an old one stays, at `EditorWidget::take_marks`.

use dukui_text::edit::Changes;

use super::decorations::Look;
use super::diagnostics::Found;
use super::folds::Folds;
use super::follow::marks_now;
use super::marks::Marks;
use super::widget::EditorWidget;
use super::{Code, EditorKind};

/// The marks on an editor's text, which move with it through every edit.
#[derive(Default)]
pub(super) struct Tracked {
    pub(super) decorations: Marks<Look>,
    pub(super) problems: Marks<Found>,
    /// The app's signs in the gutter.
    pub(super) signs: Marks<usize>,
    /// The parts the app says can be folded.
    pub(super) folds: Marks<()>,
}

impl EditorWidget {
    /// Moves every mark through `changes`, made to the text it is on.
    pub(super) fn marks_moved(&mut self, changes: &Changes) {
        self.marks.decorations.moved(&changes.changes);
        self.marks.problems.moved(&changes.changes);
        self.marks.signs.moved(&changes.changes);
        self.marks.folds.moved(&changes.changes);
        self.finds_moved(&changes.changes);
    }

    /// Takes the decorations the app gave, as they are in the document the
    /// editor shows.
    pub(super) fn take_decorations(&mut self) {
        let given = self.kind.look.decorations.as_ref();
        self.marks.decorations = given.map_or_else(Marks::default, |given| {
            marks_now(given.marks(), given.revision(), &self.kind.document, &self.own)
        });
    }

    /// Takes the diagnostics the app gave, likewise.
    pub(super) fn take_problems(&mut self) {
        let given = self.kind.code.as_ref().and_then(|code| code.problems.as_ref());
        self.marks.problems = given.map_or_else(Marks::default, |given| {
            marks_now(given.marks(), given.revision(), &self.kind.document, &self.own)
        });
        self.inside.clear();
        self.leave();
    }

    /// Takes the app's signs, likewise.
    pub(super) fn take_signs(&mut self) {
        let given = self.kind.code.as_ref().and_then(|code| code.signs.as_ref());
        self.marks.signs = given.map_or_else(Marks::default, |given| {
            marks_now(given.marks(), given.revision(), &self.kind.document, &self.own)
        });
        self.leave();
    }

    /// Takes what the app says can be folded, likewise.
    pub(super) fn take_folds(&mut self) {
        let given = self.kind.code.as_ref().and_then(|code| code.folds.as_ref());
        self.marks.folds = given.and_then(Folds::given).map_or_else(Marks::default, |given| {
            marks_now(given.0, given.1, &self.kind.document, &self.own)
        });
        if given.is_none() && !self.folded.is_empty() {
            self.folded.clear();
            self.hide_folds();
            self.input.relay_still(&self.work);
        }
    }

    /// Takes what the app gave otherwise than `before`, and all of it
    /// `anew` where the text did not come from the one shown.
    pub(super) fn take_marks(&mut self, before: &EditorKind, anew: bool) -> bool {
        let decorations = before.look.decorations != self.kind.look.decorations;
        let problems = |code: &Option<Code>| {
            code.as_ref().and_then(|code| code.problems.as_ref()).map(|problems| problems.id())
        };
        let problems = problems(&before.code) != problems(&self.kind.code);
        if decorations || anew {
            self.take_decorations();
        }
        if problems || anew {
            self.take_problems();
        }
        let signs = |code: &Option<Code>| {
            code.as_ref().and_then(|code| code.signs.as_ref()).map(|signs| signs.id())
        };
        let signs = signs(&before.code) != signs(&self.kind.code);
        if signs || anew {
            self.take_signs();
        }
        let of = |code: &Option<Code>| code.as_ref().and_then(|code| code.folds.clone());
        let folds = of(&before.code) != of(&self.kind.code);
        if folds || anew {
            self.take_folds();
        }
        decorations || problems || signs || folds
    }
}
