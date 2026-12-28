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
use std::collections::{BTreeMap, BTreeSet};
#[cfg(feature = "testing")]
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::{Chain, Terms};
#[cfg(feature = "testing")]
use super::{Mark, stricter};
#[cfg(feature = "testing")]
use crate::Origin;
use crate::command::uses;
use crate::{Attributes, Text};

/// Names a dialog of the person's own, which opens in no chain that a client
/// or a web page began (sections 9.6 and 20.6 of the design).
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
    /// `cx.print`.
    Print,
}

/// The command whose work uses something: its `run`, or a task it spawned.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WorkOf {
    pub(crate) id: &'static str,
    local: bool,
    #[cfg(feature = "testing")]
    uses: &'static [&'static str],
    /// Whether it is no command's: `start`'s, which declares nothing.
    #[cfg(feature = "testing")]
    start: bool,
}

impl WorkOf {
    /// The work of the command `id` with `attributes`.
    pub(crate) fn command(id: &'static str, attributes: &Attributes) -> WorkOf {
        WorkOf {
            id,
            local: attributes.local,
            #[cfg(feature = "testing")]
            uses: attributes.uses,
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

    /// Whether it is a `local` command's and `identifier` sends data out.
    pub(super) fn keeps_in(&self, identifier: &str) -> bool {
        self.local && uses::SENDING.contains(&identifier)
    }
}

/// What a test reads of one chain.
#[cfg(feature = "testing")]
#[derive(Debug, Default)]
pub(super) struct Record {
    seen: Arc<Mutex<Seen>>,
    /// The chains that set this one going apart, back to those that the app
    /// did not begin itself.
    asked: Vec<Asked>,
}

/// A chain that someone asked for, who was asked about its first command
/// alone: what it sets going apart is held to that command too.
#[cfg(feature = "testing")]
#[derive(Clone, Debug)]
struct Asked {
    first: Terms,
    seen: Arc<Mutex<Seen>>,
}

#[cfg(feature = "testing")]
impl Record {
    /// This is the record of a chain that `chain` set going apart.
    pub(super) fn answer_to(&mut self, chain: &Chain) {
        if chain.origin == Origin::App {
            self.answer_with(chain);
        } else {
            let seen = Arc::clone(&chain.record.seen);
            self.asked.push(Asked { first: chain.terms.clone(), seen });
        }
    }

    /// Whoever asked for what `chain` does asked for this one's work.
    pub(super) fn answer_with(&mut self, chain: &Chain) {
        for asked in &chain.record.asked {
            if !self.asked.iter().any(|kept| Arc::ptr_eq(&kept.seen, &asked.seen)) {
                self.asked.push(asked.clone());
            }
        }
    }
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
    /// The commands it reached whose marks are stricter than its first
    /// command's, run or refused, and those that a chain it set going apart
    /// did.
    pub(crate) stricter: Vec<&'static str>,
    /// Those of `stricter` that a chain it set going apart reached.
    pub(crate) apart: Vec<&'static str>,
    /// What each command's own work used, by its ID.
    pub(crate) own: BTreeMap<&'static str, BTreeSet<&'static str>>,
    /// The commands for which `acts_on` named nothing as they ran.
    pub(crate) bare: BTreeSet<&'static str>,
    /// What the app's code leaves undeclared, each in a sentence.
    pub(crate) faults: Vec<String>,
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

    /// Records that `acts_on` named nothing for the command `id`, which
    /// the chain is about to run.
    pub(crate) fn note_bare(&self, id: &'static str) {
        self.seen().bare.insert(id);
    }

    /// Records that the chain reached the command `id` of `terms`, which is
    /// yet to run or be refused. No script, client or page is asked about
    /// an internal first command, so nothing is stricter than its marks. A
    /// chain set going apart is held to the first command of the one that
    /// did it, which has the command in its record as well.
    pub(crate) fn note_reached(&self, id: &'static str, terms: &Terms) {
        if !self.terms.is_internal() && stricter(&self.terms, terms).is_some() {
            push_new(&mut self.seen().stricter, id);
        }
        for asked in &self.record.asked {
            if !asked.first.is_internal() && asked.first.stricter_apart(terms).is_some() {
                push_new(&mut self.seen().stricter, id);
                let mut seen = asked.seen.lock().unwrap_or_else(PoisonError::into_inner);
                push_new(&mut seen.stricter, id);
                push_new(&mut seen.apart, id);
            }
        }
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
        // `start` is no command, so what it uses is its chain's alone.
        if !work.start {
            seen.own.entry(work.id).or_default().insert(identifier);
        }
        let charged = !self.terms.is_internal();
        let (first, declared) = (self.first, self.terms.declares_use(identifier));
        if charged && !declared {
            let of_first = format!("`{first}` leaves {identifier:?} out of its `uses`");
            seen.fault(if work.id == first {
                of_first
            } else {
                format!("{of_first}, and its chain used it in `{}`", work.id)
            });
        }
        // Said above of a first command's own work.
        let said = charged && work.id == first;
        if !work.start && !said && !work.uses.contains(&identifier) {
            seen.fault(format!(
                "`{}` used {identifier:?} and leaves it out of its `uses`",
                work.id
            ));
        }
        if work.keeps_in(identifier) || (charged && self.terms.keeps_in(identifier)) {
            let id = if work.local { work.id } else { first };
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
    pub(super) fn record_canceled(&self, dialog: DialogKind) {
        self.seen().canceled.push(dialog);
    }
}

#[cfg(not(feature = "testing"))]
#[expect(clippy::unused_self, reason = "a chain keeps a record in tests alone")]
impl Chain {
    pub(crate) fn note_command(&self, _id: &'static str) {}

    pub(crate) fn note_reached(&self, _id: &'static str, _terms: &Terms) {}

    pub(crate) fn note_refusal(&self, _reason: &Text) {}

    pub(crate) fn note_use(&self, _work: WorkOf, _identifier: &'static str) {}

    pub(super) fn record_canceled(&self, _dialog: DialogKind) {}
}

#[cfg(feature = "testing")]
fn push_new(ids: &mut Vec<&'static str>, id: &'static str) {
    if !ids.contains(&id) {
        ids.push(id);
    }
}

#[cfg(feature = "testing")]
impl Seen {
    fn fault(&mut self, fault: String) {
        if !self.faults.contains(&fault) {
            self.faults.push(fault);
        }
    }
}
