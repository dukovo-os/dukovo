// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The writes an app must not end before (section 18.1 of the design):
//! its `.latest` tasks and its stored files. A sign-out and a quit wait
//! for them.

use std::path::Path;

use super::Runtime;
use crate::stored::Turn;
use crate::{Text, context};

/// A write that is not done.
pub(crate) enum Waited<'a> {
    /// A `.latest` task of the command `command`, named by `name`: the
    /// task's newest words or the command's label.
    Task { command: &'static str, name: Option<Text> },
    /// A stored file.
    File(&'a Path),
}

impl Runtime {
    /// How many writes are not done. An app that stands still waits for
    /// none: one under way at its step ended in a later step.
    pub(crate) fn writes_left(&self) -> usize {
        if self.is_still() {
            return 0;
        }
        self.tasks.writes().count() + self.store.left()
    }

    /// The writes not done, the tasks first.
    pub(crate) fn writes(&self) -> impl Iterator<Item = Waited<'_>> {
        let tasks = self.tasks.writes().map(|(command, name)| Waited::Task { command, name });
        tasks.chain(self.store.unwritten().map(Waited::File))
    }

    /// Cancels the writes of tasks, which the person will not wait for.
    pub(crate) fn stop_writes(&mut self) {
        self.tasks.stop_writes();
    }

    /// Lets go of the turns that the app gave up with `cx.let_go`, once
    /// nothing that was changed before is still to be written.
    pub(super) fn let_turns_go(&mut self) {
        let waits = context::lets_go();
        self.store.let_go(waits);
        if waits && self.tasks.writes().count() + self.store.left() == 0 {
            context::take_turns().into_iter().for_each(Turn::let_go);
            self.store.let_go(false);
        }
    }

    /// Has stored files be written at once, or in their own time again.
    pub(crate) fn hurry_writes(&mut self, hurried: bool) {
        self.store.hurry(hurried);
    }
}
