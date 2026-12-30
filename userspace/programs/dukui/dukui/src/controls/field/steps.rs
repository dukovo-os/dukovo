// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The steps of a field of its own, which Undo and Redo walk while it has
//! the keyboard: the key is the field's, and never reaches what the person
//! did elsewhere before they typed.
//!
//! A field that sends its edits to the app leaves the two to the window
//! where the app keeps those edits among the window's steps, and as long as
//! the person changed nothing in it (`host/keys.rs`). A secret has no steps,
//! as nothing of it is kept.

use dukui_text::edit::Selection;

use crate::Text;
use crate::command::CommandState;
use crate::standard::Standard;

/// How many steps a field keeps, and how many bytes of text in them: the
/// oldest go first, and the last one stays however long it is.
const MOST: usize = 100;
const MOST_TEXT: usize = 1024 * 1024;

/// A text and its selections, as a field held them.
pub(super) type FieldState = (String, Vec<Selection>);

/// The steps of one field.
#[derive(Default)]
pub(super) struct Steps {
    /// The field before each step, the last step's last.
    undone: Vec<FieldState>,
    /// The field after each step undone, the last undone last.
    redone: Vec<FieldState>,
    /// Where typing left the selections, while the last step was typing:
    /// more typing there joins that step, as a run of typing is one step.
    typing_at: Option<Vec<Selection>>,
    /// Whether the person changed the text since the app gave it.
    pub(super) changed: bool,
}

impl Steps {
    /// Undo and Redo, and whether each has a step to walk.
    pub(super) fn standards(&self) -> [(Standard, CommandState); 2] {
        let state = |steps: &[FieldState], none: &'static str| {
            if steps.is_empty() {
                CommandState::unavailable(Text::message(none))
            } else {
                CommandState::available()
            }
        };
        [
            (Standard::Undo, state(&self.undone, "dukui-undo-nothing-to-undo")),
            (Standard::Redo, state(&self.redone, "dukui-undo-nothing-to-redo")),
        ]
    }

    /// Notes a step, which was `before` it and left the selections at `now`:
    /// `typing` where the last typing left off joins that step.
    pub(super) fn note(&mut self, before: FieldState, now: &[Selection], typing: bool) {
        self.changed = true;
        self.redone.clear();
        if !(typing && self.typing_at.as_deref() == Some(before.1.as_slice())) {
            self.undone.push(before);
            let mut kept: usize = self.undone.iter().map(|(text, _)| text.len()).sum();
            while self.undone.len() > 1 && (self.undone.len() > MOST || kept > MOST_TEXT) {
                kept -= self.undone.remove(0).0.len();
            }
        }
        self.typing_at = typing.then(|| now.to_vec());
    }

    /// Takes the field, which is as `now`, back a step, or forward one when
    /// `redo`: how it is then, if there is such a step.
    pub(super) fn walk(&mut self, now: FieldState, redo: bool) -> Option<FieldState> {
        let (from, to) = if redo {
            (&mut self.redone, &mut self.undone)
        } else {
            (&mut self.undone, &mut self.redone)
        };
        let state = from.pop()?;
        to.push(now);
        self.typing_at = None;
        Some(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> FieldState {
        (text.to_owned(), vec![Selection::new(0, 0)])
    }

    #[test]
    fn a_field_keeps_a_hundred_steps_and_a_mebibyte_of_text() {
        let mut steps = Steps::default();
        for step in 0..=MOST {
            steps.note(at(&step.to_string()), &[], false);
        }
        assert_eq!(steps.undone.len(), MOST);
        assert_eq!(steps.undone[0], at("1"), "the oldest went");
        steps.note(at(&"x".repeat(MOST_TEXT)), &[], false);
        assert_eq!(steps.undone.len(), 1);
        steps.note(at(&"y".repeat(2 * MOST_TEXT)), &[], false);
        assert_eq!(steps.undone.len(), 1, "the last one stays");
    }
}
