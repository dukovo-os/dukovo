// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a test reads of a chain (section 23.2 of the design): the commands
//! it ran, the identifiers of section 9.1 its work used, the marks it met
//! where it used one, and the person's own dialogs it asked for in vain.
//!
//! The record is kept with the `testing` feature alone: a chain of a
//! running app may last as long as the app. What `uses` leaves out is a
//! fault of the app's code, which ends the test (`testing/chains.rs`).

#[cfg(feature = "testing")]
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::Chain;
#[cfg(feature = "testing")]
use super::Mark;
#[cfg(feature = "testing")]
use crate::command::uses;
use crate::{Attributes, Text};

/// A dialog of the person's own, which opens in no chain that a client or a
/// web page began (sections 9.6 and 20.6 of the design).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DialogKind {
    /// `cx.choose_file` and `cx.save_file`.
    FileChooser,
    /// `cx.choose_folder`.
    FolderChooser,
    /// `cx.pick_emoji`.
    EmojiPicker,
    /// `cx.authenticate`.
    SignIn,
}

/// The command whose work uses something: its `run`, or a task it spawned.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WorkOf {
    pub(crate) id: &'static str,
    #[cfg(feature = "testing")]
    uses: &'static [&'static str],
    #[cfg(feature = "testing")]
    local: bool,
    /// Whether it is no command's: `start`'s, which declares nothing.
    #[cfg(feature = "testing")]
    start: bool,
}

impl WorkOf {
    /// The work of the command `id` with `attributes`.
    #[cfg_attr(not(feature = "testing"), expect(unused_variables, reason = "a test reads them"))]
    pub(crate) fn command(id: &'static str, attributes: &Attributes) -> WorkOf {
        WorkOf {
            id,
            #[cfg(feature = "testing")]
            uses: attributes.uses,
            #[cfg(feature = "testing")]
            local: attributes.local,
            #[cfg(feature = "testing")]
            start: false,
        }
    }

    /// The work of a component's or a model's `start`.
    pub(crate) fn start() -> WorkOf {
        WorkOf {
            #[cfg(feature = "testing")]
            start: true,
            ..WorkOf::command("start", &Attributes::new())
        }
    }
}

/// What a test reads of one chain.
#[cfg(feature = "testing")]
#[derive(Debug)]
pub(super) struct Record {
    /// Whether no script, client or page can begin a chain with its first
    /// command.
    internal: bool,
    local: bool,
    seen: Mutex<Seen>,
}

#[cfg(feature = "testing")]
#[derive(Clone, Debug, Default)]
pub(crate) struct Seen {
    listed: bool,
    pub(crate) commands: Vec<&'static str>,
    /// Why its first command did not run, if it was refused.
    pub(crate) refused: Option<Text>,
    pub(crate) used: Vec<&'static str>,
    /// Each with the text of the key it is on.
    pub(crate) marks: Vec<(Option<String>, Mark)>,
    pub(crate) canceled: Vec<DialogKind>,
    /// What the app's code leaves undeclared, each in a sentence.
    pub(crate) faults: Vec<String>,
}

#[cfg(feature = "testing")]
impl Record {
    pub(super) fn of(attributes: &Attributes) -> Record {
        Record { internal: attributes.internal, local: attributes.local, seen: Mutex::default() }
    }

    /// Takes the first command of the chain `other` is the record of.
    pub(super) fn begin_as(&mut self, other: &Record) {
        (self.internal, self.local) = (other.internal, other.local);
    }
}

#[cfg(feature = "testing")]
impl Chain {
    pub(crate) fn seen(&self) -> MutexGuard<'_, Seen> {
        self.record.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records that the chain ran the command `id`.
    pub(crate) fn note_command(&self, id: &'static str) {
        self.seen().commands.push(id);
    }

    /// Records that a command of the chain was refused, for `reason`.
    pub(crate) fn note_refusal(&self, reason: &Text) {
        let mut seen = self.seen();
        if seen.commands.is_empty() {
            seen.refused = Some(reason.clone());
        }
    }

    /// Whether the chain is not listed yet, which it is from now on.
    pub(crate) fn is_new(&self) -> bool {
        !std::mem::replace(&mut self.seen().listed, true)
    }

    /// Records that the chain's work used `identifier`, in `work`.
    pub(crate) fn note_use(&self, work: WorkOf, identifier: &'static str) {
        let mut seen = self.seen();
        if !seen.used.contains(&identifier) {
            seen.used.push(identifier);
        }
        let left_out = !self.first_uses.contains(&identifier);
        if left_out && !self.record.internal {
            let of_first = format!("`{}` leaves {identifier:?} out of its `uses`", self.first);
            seen.fault(if work.id == self.first {
                of_first
            } else {
                format!("{of_first}, and its chain used it in `{}`", work.id)
            });
        }
        if !work.uses.contains(&identifier) && !work.start && work.id != self.first {
            seen.fault(format!(
                "`{}` used {identifier:?} and leaves it out of its `uses`",
                work.id
            ));
        }
        let first_local = self.record.local && !self.record.internal;
        if uses::SENDING.contains(&identifier) && (first_local || work.local) {
            let id = if work.local { work.id } else { self.first };
            seen.fault(format!("`{id}` is `local`, and its chain sent data out by {identifier:?}"));
        }
    }

    /// Records that the chain met `marks`, each on the key whose text is
    /// beside it, where `command` uses `identifier`, and which of them hold
    /// it back.
    pub(crate) fn note_marks(
        &self,
        marks: Vec<(Option<String>, Mark)>,
        command: &'static str,
        identifier: &'static str,
    ) {
        let mut seen = self.seen();
        for (key, mark) in marks {
            if mark.holds(identifier, self) {
                seen.fault(format!(
                    "`{command}` reaches {identifier:?} in a chain of the app's own that met a \
                     mark of {:?}, and `{}`, which began that chain, leaves it out of its `uses`",
                    mark.origin, mark.first
                ));
            }
            if !seen.marks.iter().any(|(k, m)| *k == key && *m == mark) {
                seen.marks.push((key, mark));
            }
        }
    }

    /// Records that the chain asked for `dialog`, which stayed closed.
    pub(crate) fn note_canceled(&self, dialog: DialogKind) {
        self.seen().canceled.push(dialog);
    }
}

#[cfg(not(feature = "testing"))]
#[expect(clippy::unused_self, reason = "a chain keeps a record in tests alone")]
impl Chain {
    pub(crate) fn note_command(&self, _id: &'static str) {}

    pub(crate) fn note_refusal(&self, _reason: &Text) {}

    pub(crate) fn note_use(&self, _work: WorkOf, _identifier: &'static str) {}

    pub(crate) fn note_canceled(&self, _dialog: DialogKind) {}
}

#[cfg(feature = "testing")]
impl Seen {
    fn fault(&mut self, fault: String) {
        if !self.faults.contains(&fault) {
            self.faults.push(fault);
        }
    }
}
