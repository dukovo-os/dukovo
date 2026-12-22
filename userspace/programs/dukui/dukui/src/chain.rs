// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Chains of commands, and the marks a client's or a page's chain leaves
//! (sections 8.4, 9.1 and 42.3 of the design).
//!
//! Every command carries the chain it belongs to: who began it, its first
//! command and what that command declared it `uses`. A client's or a
//! page's chain may reach only what its first command declared, and it
//! marks every state it changes, so work that runs later in another chain
//! is held to what the person allowed the client. A chain that such a
//! chain set going apart (`cx.run_apart`) carries its mark: it is held to
//! it from the start, and leaves it on what it changes.
//!
//! `chain/saved.rs` keeps marks in files, and `chain/record.rs` what a
//! test reads of each chain.

mod record;
mod saved;

use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::command::uses;
use crate::ids::{InstanceId, ModelId};
use crate::key::ModelKey;
use crate::{Attributes, DateTime, Origin, Text};

pub use record::DialogKind;
pub(crate) use record::WorkOf;
pub(crate) use saved::{SavedMark, saved_marks};

/// How many keys a chain names apart: past it, the chain meets every mark
/// of the models it names.
const MOST_NAMED: usize = 256;

/// How many marks one key or model keeps of the same command's changes
/// for the same client and first command: past it, the last one stands
/// for the changes after it.
const MOST_ALIKE: usize = 8;

/// One chain: the commands that one command set going, all the way down.
#[derive(Debug)]
pub(crate) struct Chain {
    id: u64,
    origin: Origin,
    first: &'static str,
    first_uses: &'static [&'static str],
    state: Mutex<Reached>,
    #[cfg(feature = "testing")]
    record: record::Record,
}

/// What a chain has done so far.
#[derive(Debug, Default)]
struct Reached {
    failed: bool,
    /// The keys `cx.sending_from` named: when there are any, the chain
    /// meets their marks and none of what it read or changed.
    named: Vec<(ModelId, ModelKey)>,
    /// The models and components it read or changed.
    seen: Met,
    /// What the chain that set it going apart had met by then, and the
    /// chains whose changes it reports.
    before: Met,
    /// The marks of a client or a page that it carries itself.
    carried: Vec<Mark>,
}

static NEXT_CHAIN: AtomicU64 = AtomicU64::new(1);

impl Chain {
    /// A chain begun by `origin` with a command of `attributes` whose ID is
    /// `first`.
    pub(crate) fn new(origin: Origin, first: &'static str, attributes: &Attributes) -> Chain {
        Chain {
            id: NEXT_CHAIN.fetch_add(1, Ordering::Relaxed),
            origin,
            first,
            first_uses: attributes.uses,
            state: Mutex::default(),
            #[cfg(feature = "testing")]
            record: record::Record::of(attributes),
        }
    }

    /// The chain `cx.run_apart` begins in this one with a command of
    /// `attributes` whose ID is `first`, asked for by `command` at `at`: a
    /// chain of the app's own, which carries this one's mark when this is a
    /// client's or a page's, and has met what this one had.
    pub(crate) fn apart(
        &self,
        first: &'static str,
        attributes: &Attributes,
        command: &'static str,
        at: DateTime,
    ) -> Chain {
        let mut apart = Chain::new(Origin::App, first, attributes);
        let reached = apart.state.get_mut().unwrap_or_else(PoisonError::into_inner);
        reached.carried = self.leaves(command, at);
        if self.origin == Origin::App {
            reached.before = self.met();
        }
        apart
    }

    /// A chain of the app's own that no command began: `start`'s, and a
    /// part's or a model's start.
    pub(crate) fn of_app(first: &'static str) -> Chain {
        Chain::new(Origin::App, first, &Attributes::new().internal())
    }

    pub(crate) fn origin(&self) -> &Origin {
        &self.origin
    }

    /// The ID of the chain's first command.
    pub(crate) fn first(&self) -> &'static str {
        self.first
    }

    /// Whether the chain could have met a mark: it is the app's own (a
    /// client's or a page's is held to its first command's `uses`
    /// instead, section 8.4), and it named, read or changed something, or
    /// carries a mark.
    pub(crate) fn may_meet_marks(&self) -> bool {
        if self.origin != Origin::App {
            return false;
        }
        let reached = self.reached();
        !(reached.named.is_empty()
            && reached.seen.is_empty()
            && reached.before.is_empty()
            && reached.carried.is_empty())
    }

    fn reached(&self) -> MutexGuard<'_, Reached> {
        // What a chain reached stays true if a thread panicked holding it.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn has_failed(&self) -> bool {
        self.reached().failed
    }

    pub(crate) fn fail(&self) {
        self.reached().failed = true;
    }

    pub(crate) fn name_key(&self, model: ModelId, key: ModelKey) {
        let mut reached = self.reached();
        if reached.named.iter().any(|(m, k)| *m == model && *k == key) {
            return;
        }
        // The first stays, which says that keys were named.
        if reached.named.len() == MOST_NAMED {
            reached.before.add_model(model);
        } else {
            reached.named.push((model, key));
        }
    }

    pub(crate) fn note_model(&self, model: ModelId) {
        self.reached().seen.add_model(model);
    }

    pub(crate) fn note_instance(&self, instance: InstanceId) {
        self.reached().seen.add_instance(instance);
    }

    /// Whether the chain was begun by a client or a page, which it is held
    /// to and which marks what it changes.
    pub(crate) fn is_outside(&self) -> bool {
        matches!(self.origin, Origin::Client(_) | Origin::Page(_))
    }

    /// Whether the chain is a client's or a page's, or was set going apart
    /// by one: what it changes is marked, and what it sends later in a
    /// chain of its own is too.
    pub(crate) fn leaves_marks(&self) -> bool {
        self.is_outside() || !self.reached().carried.is_empty()
    }

    /// Why a command of `attributes` may not run in this chain, before any
    /// marks are asked about: a client or a page never reaches a command
    /// marked `not_scriptable`, nor one whose `uses` names a sending or
    /// always-asked identifier its first command did not declare.
    pub(crate) fn refusal(&self, attributes: &Attributes) -> Option<Refusal> {
        if !self.is_outside() {
            return None;
        }
        if attributes.not_scriptable {
            return Some(Refusal::NotScriptable);
        }
        attributes
            .uses
            .iter()
            .find(|identifier| guarded(identifier) && !self.first_uses.contains(identifier))
            .map(|identifier| Refusal::Undeclared(identifier))
    }

    /// What the chain has met, for the marks' check: the keys it named, or
    /// else every model and component it read or changed, and what was met
    /// before it.
    pub(crate) fn met(&self) -> Met {
        let reached = self.reached();
        let mut met = reached.before.clone();
        if reached.named.is_empty() {
            met.add(&reached.seen);
        } else {
            for (model, key) in &reached.named {
                met.add_key(*model, key);
            }
        }
        met
    }

    /// Whether a report of `other`'s change may run in this chain: it meets
    /// what `other` met and carries what it carried.
    pub(crate) fn covers(&self, other: &Chain) -> bool {
        if self.id == other.id || self.origin != Origin::App {
            return true;
        }
        let carried = other.reached().carried.clone();
        self.met().covers(&other.met())
            && carried.iter().all(|mark| stand_for(&self.reached().carried, mark))
    }

    /// A chain like this one that also met what `other` met and carries what
    /// it carried: the one that reports the changes of both.
    pub(crate) fn joined(&self, other: &Chain) -> Chain {
        let mut joined =
            Chain::new(self.origin.clone(), self.first, &Attributes::new().uses(self.first_uses));
        let reached = joined.state.get_mut().unwrap_or_else(PoisonError::into_inner);
        reached.before = self.met();
        reached.before.add(&other.met());
        reached.carried.clone_from(&self.reached().carried);
        for mark in &other.reached().carried {
            add_mark(&mut reached.carried, mark.clone());
        }
        #[cfg(feature = "testing")]
        joined.record.begin_as(&self.record);
        joined
    }

    /// Whether both chains began with commands that declared the same.
    pub(crate) fn declares_as(&self, other: &Chain) -> bool {
        self.first_uses == other.first_uses
    }

    /// The marks this chain leaves on what `command` changes, at `at`: a
    /// client's or a page's its own, and one set going apart by such a
    /// chain those it carries.
    pub(crate) fn leaves(&self, command: &'static str, at: DateTime) -> Vec<Mark> {
        if self.is_outside() {
            return vec![Mark {
                chain: self.id,
                origin: self.origin.clone(),
                first: Cow::Borrowed(self.first),
                first_uses: self.first_uses.to_vec(),
                at,
                command: Cow::Borrowed(command),
                allowed: Vec::new(),
            }];
        }
        let mut marks: Vec<Mark> = Vec::new();
        for carried in &self.reached().carried {
            let command = Cow::Borrowed(command);
            add_mark(&mut marks, Mark { at, command, allowed: Vec::new(), ..carried.clone() });
        }
        marks
    }

    /// The marks the chain carries itself.
    pub(crate) fn carried(&self) -> Vec<Mark> {
        self.reached().carried.clone()
    }

    /// The person allowed `identifier` for the marks the chain carries.
    pub(crate) fn allow(&self, identifier: &'static str) {
        self.reached().carried.iter_mut().for_each(|mark| mark.allow(identifier));
    }
}

/// Whether an identifier is one a chain is held to: one that sends data
/// out of the app, or one that is always asked about.
pub(crate) fn guarded(identifier: &str) -> bool {
    uses::SENDING.contains(&identifier) || uses::ALWAYS_ASKED.contains(&identifier)
}

/// Why a chain may not run a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// A client or a page sent a command a person alone may send.
    NotScriptable,
    /// A client's or a page's chain reached a command whose `uses` names
    /// an identifier the chain's first command left out.
    Undeclared(&'static str),
    /// A mark the chain met was not allowed for this identifier.
    Marked(&'static str),
    /// A send was asked for where no chain can be told, so no one can say
    /// for whom it is.
    Unknown(&'static str),
}

impl Refusal {
    /// What the sender, the script or the client is told.
    pub(crate) fn reason(self) -> Text {
        match self {
            Refusal::NotScriptable => Text::message("dukui-refused-not-scriptable"),
            Refusal::Undeclared(identifier) => {
                Text::message("dukui-refused-undeclared").arg("identifier", identifier)
            }
            Refusal::Marked(identifier) => {
                Text::message("dukui-refused-marked").arg("identifier", identifier)
            }
            Refusal::Unknown(identifier) => {
                Text::message("dukui-refused-unknown").arg("identifier", identifier)
            }
        }
    }
}

/// What a chain met: every mark of each of these models and components,
/// and the marks of these keys.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Met {
    pub(crate) models: Vec<ModelId>,
    pub(crate) instances: Vec<InstanceId>,
    pub(crate) keys: Vec<(ModelId, ModelKey)>,
}

impl Met {
    fn is_empty(&self) -> bool {
        self.models.is_empty() && self.instances.is_empty() && self.keys.is_empty()
    }

    fn add_model(&mut self, model: ModelId) {
        if !self.models.contains(&model) {
            self.models.push(model);
        }
    }

    fn add_instance(&mut self, instance: InstanceId) {
        if !self.instances.contains(&instance) {
            self.instances.push(instance);
        }
    }

    fn has_key(&self, model: ModelId, key: &ModelKey) -> bool {
        self.models.contains(&model) || self.keys.iter().any(|(m, k)| *m == model && k == key)
    }

    /// Past [`MOST_NAMED`] keys, the key's whole model is met.
    fn add_key(&mut self, model: ModelId, key: &ModelKey) {
        if self.has_key(model, key) {
        } else if self.keys.len() < MOST_NAMED {
            self.keys.push((model, key.clone()));
        } else {
            self.add_model(model);
        }
    }

    fn add(&mut self, other: &Met) {
        other.models.iter().for_each(|&model| self.add_model(model));
        other.instances.iter().for_each(|&instance| self.add_instance(instance));
        other.keys.iter().for_each(|(model, key)| self.add_key(*model, key));
    }

    fn covers(&self, other: &Met) -> bool {
        other.models.iter().all(|model| self.models.contains(model))
            && other.instances.iter().all(|instance| self.instances.contains(instance))
            && other.keys.iter().all(|(model, key)| self.has_key(*model, key))
    }
}

/// What a client's or a page's chain left on a state it changed: who, by
/// which first command, when, and through which command. A mark is never
/// replaced, and lives as long as the model or component it marks, in
/// their files too; ending it when its key is removed waits for a call
/// that tells DukUI of the removal (docs/deferred.md).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mark {
    /// The chain that left it: 0 for one of an earlier run of the app.
    chain: u64,
    pub(crate) origin: Origin,
    pub(crate) first: Cow<'static, str>,
    first_uses: Vec<&'static str>,
    pub(crate) at: DateTime,
    pub(crate) command: Cow<'static, str>,
    /// The identifiers the person allowed for it on the marks' card.
    allowed: Vec<&'static str>,
}

impl Mark {
    /// Whether this mark holds back `identifier` in a chain other than its
    /// own: its first command did not declare it, and the person has not
    /// allowed it.
    pub(crate) fn holds(&self, identifier: &str, chain: &Chain) -> bool {
        self.chain != chain.id
            && !self.first_uses.contains(&identifier)
            && !self.allowed.contains(&identifier)
    }

    pub(crate) fn allow(&mut self, identifier: &'static str) {
        if !self.allowed.contains(&identifier) {
            self.allowed.push(identifier);
        }
    }

    /// Whether `other` marks the same change: the same chain and
    /// changing command, while the person has allowed nothing for this
    /// one. The earlier is kept; a change after an allowing is marked
    /// anew, so the allowing never covers it.
    pub(crate) fn same_as(&self, other: &Mark) -> bool {
        self.chain == other.chain && self.is_like(other)
    }

    /// Whether `other` marks another change of the same kind: the same
    /// command's, for the same client or page and first command, while the
    /// person has allowed nothing for this one.
    fn is_like(&self, other: &Mark) -> bool {
        self.command == other.command
            && self.origin == other.origin
            && self.first == other.first
            && self.first_uses == other.first_uses
            && self.allowed.is_empty()
    }
}

/// Whether `marks` hold back all that they would with `mark` among them:
/// one is the same, or as many as are kept are like it.
fn stand_for(marks: &[Mark], mark: &Mark) -> bool {
    marks.iter().any(|kept| kept.same_as(mark)) || alike(marks, mark) >= MOST_ALIKE
}

/// How many of `marks` are like `mark`.
fn alike(marks: &[Mark], mark: &Mark) -> usize {
    marks.iter().filter(|kept| kept.is_like(mark)).count()
}

/// Adds `mark` to `marks` unless one the same is there already.
pub(crate) fn add_mark(marks: &mut Vec<Mark>, mark: Mark) {
    if marks.iter().any(|kept| kept.same_as(&mark)) {
        return;
    }
    if alike(marks, &mark) >= MOST_ALIKE
        && let Some(last) = marks.iter_mut().rfind(|kept| kept.is_like(&mark))
    {
        *last = mark;
    } else {
        marks.push(mark);
    }
}

/// What the marks' card asks the person (section 8.4): whether a chain may
/// go on to `identifier` though it met marks whose first commands did not
/// declare it.
#[derive(Debug)]
pub(crate) struct ConsentRequest<'a> {
    pub(crate) identifier: &'static str,
    pub(crate) command: &'static str,
    pub(crate) marks: &'a [Mark],
}

/// The marks' card. Until the actions service shows it (Phase 23b), no one
/// can answer, so every request is refused: a chain that met a client's
/// mark never sends what the client left.
pub(crate) fn no_consent(_request: &ConsentRequest<'_>) -> bool {
    false
}

#[cfg(test)]
mod tests;
