// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a run of typing ends (section 14.6): at a move of the cursor
//! since the last change, a change of kind, after a line break, at a
//! word's end once the person has paused for half a second, and at every
//! paste, cut, drop, format change, replace and completion, each a step of
//! its own. The run's pause of a second is the runtime's (section 9.10).

use std::time::Duration;

use super::{ChangeKind, is_break};

/// The pause after which typing at a word's end begins a step.
pub(crate) const WORD_PAUSE: Duration = Duration::from_millis(500);

/// The last change, and whether the cursor moved since.
#[derive(Clone, Debug, Default)]
pub(crate) struct Steps {
    last: Option<Last>,
    moved: bool,
}

#[derive(Clone, Copy, Debug)]
struct Last {
    kind: ChangeKind,
    at: Duration,
    /// Whether it put a line break in.
    broke: bool,
}

/// The kind a run is of: what an input method or a dead key commits, or
/// deletes around the cursor as it corrects a word, continues a run of
/// typing, as it is the person's typing too.
fn run_kind(kind: ChangeKind) -> ChangeKind {
    match kind {
        ChangeKind::InputMethod => ChangeKind::Typing,
        kind => kind,
    }
}

/// Whether changes of `kind` are each an undo step of their own.
fn own_step(kind: ChangeKind) -> bool {
    matches!(
        kind,
        ChangeKind::Paste
            | ChangeKind::Cut
            | ChangeKind::Drop
            | ChangeKind::Format
            | ChangeKind::Replace
            | ChangeKind::Completion
    )
}

impl Steps {
    /// Whether a change of `kind` at `now` begins a step. `at_word_end`
    /// says whether it is typed at a word's end, asked only after a pause.
    pub(crate) fn starts_new_step(
        &self,
        kind: ChangeKind,
        now: Duration,
        at_word_end: impl FnOnce() -> bool,
    ) -> bool {
        let Some(last) = self.last else {
            return true;
        };
        let kind = run_kind(kind);
        if self.moved || own_step(kind) || kind != run_kind(last.kind) || last.broke {
            return true;
        }
        kind == ChangeKind::Typing && now.saturating_sub(last.at) >= WORD_PAUSE && at_word_end()
    }

    /// Notes a change of `kind` at `now` that put `inserted` in.
    pub(crate) fn record(&mut self, kind: ChangeKind, now: Duration, inserted: &str) {
        self.last = Some(Last { kind, at: now, broke: inserted.contains(is_break) });
        self.moved = false;
    }

    /// Notes that the cursor moved.
    pub(crate) fn moved(&mut self) {
        self.moved = true;
    }
}
