// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Chains of commands, and the marks a client's or a page's chain leaves
//! (sections 8.4, 9.1 and 42.3 of the design).
//!
//! Every command carries the chain it belongs to: who began it, its first
//! command and what that command declared it `uses`. A client's or a
//! page's chain may reach only what its first command declared, and it
//! marks every state it changes, so work that runs later in another chain
//! is held to what the person allowed the client.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::command::uses;
use crate::ids::{InstanceId, ModelId};
use crate::key::ModelKey;
use crate::{Attributes, DateTime, Origin, Text};

/// One chain: the commands that one command set going, all the way down.
#[derive(Debug)]
pub(crate) struct Chain {
    id: u64,
    origin: Origin,
    first: &'static str,
    first_uses: &'static [&'static str],
    state: Mutex<Reached>,
}

/// What a chain has done so far.
#[derive(Debug, Default)]
struct Reached {
    failed: bool,
    /// The keys `cx.sending_from` named: when there are any, the chain
    /// meets their marks and no others.
    named: Vec<(ModelId, ModelKey)>,
    /// The models it read or changed.
    models: Vec<ModelId>,
    /// The components it changed.
    instances: Vec<InstanceId>,
    /// The identifiers its work used where DukUI could see it: each
    /// `dukui::outbound` call's, for tests to read.
    used: Vec<&'static str>,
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
        }
    }

    /// A chain of the app's own that no command began: `start`'s, and a
    /// part's or a model's start.
    pub(crate) fn of_app(first: &'static str) -> Chain {
        Chain::new(Origin::App, first, &Attributes::new())
    }

    pub(crate) fn origin(&self) -> &Origin {
        &self.origin
    }

    /// The ID of the chain's first command.
    pub(crate) fn first(&self) -> &'static str {
        self.first
    }

    /// Records that the chain's work used `identifier`.
    pub(crate) fn note_use(&self, identifier: &'static str) {
        let mut reached = self.reached();
        if !reached.used.contains(&identifier) {
            reached.used.push(identifier);
        }
    }

    /// The identifiers the chain's work used, in the order first used.
    #[cfg_attr(not(test), expect(dead_code, reason = "dukui::testing's TestApp reads it (PR 2d)"))]
    pub(crate) fn used(&self) -> Vec<&'static str> {
        self.reached().used.clone()
    }

    /// Whether the chain could have met a mark: it is the app's own (a
    /// client's or a page's is held to its first command's `uses`
    /// instead, section 8.4), and it named, read or changed something.
    pub(crate) fn may_meet_marks(&self) -> bool {
        if self.origin != Origin::App {
            return false;
        }
        let reached = self.reached();
        !(reached.named.is_empty() && reached.models.is_empty() && reached.instances.is_empty())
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
        if !reached.named.iter().any(|(m, k)| *m == model && *k == key) {
            reached.named.push((model, key));
        }
    }

    pub(crate) fn note_model(&self, model: ModelId) {
        let mut reached = self.reached();
        if !reached.models.contains(&model) {
            reached.models.push(model);
        }
    }

    pub(crate) fn note_instance(&self, instance: InstanceId) {
        let mut reached = self.reached();
        if !reached.instances.contains(&instance) {
            reached.instances.push(instance);
        }
    }

    /// Whether the chain was begun by a client or a page, which it is held
    /// to and which marks what it changes.
    pub(crate) fn is_outside(&self) -> bool {
        matches!(self.origin, Origin::Client(_) | Origin::Page(_))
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
    /// else every model and component it read or changed.
    pub(crate) fn met(&self) -> Met {
        let reached = self.reached();
        if reached.named.is_empty() {
            Met::Read { models: reached.models.clone(), instances: reached.instances.clone() }
        } else {
            Met::Named(reached.named.clone())
        }
    }

    /// The mark this chain leaves on what `command` changes, at `at`.
    pub(crate) fn mark(&self, command: &'static str, at: DateTime) -> Mark {
        Mark {
            chain: self.id,
            origin: self.origin.clone(),
            first: self.first,
            first_uses: self.first_uses,
            at,
            command,
            allowed: Vec::new(),
        }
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
        }
    }
}

/// What a chain met.
#[derive(Debug)]
pub(crate) enum Met {
    Named(Vec<(ModelId, ModelKey)>),
    Read { models: Vec<ModelId>, instances: Vec<InstanceId> },
}

/// What a client's or a page's chain left on a state it changed: who, by
/// which first command, when, and through which command. A mark is never
/// replaced, and lives as long as the model or component it marks; ending
/// it when its key is removed waits for a call that tells DukUI of the
/// removal (docs/deferred.md).
#[derive(Clone, Debug)]
pub(crate) struct Mark {
    chain: u64,
    pub(crate) origin: Origin,
    pub(crate) first: &'static str,
    first_uses: &'static [&'static str],
    pub(crate) at: DateTime,
    pub(crate) command: &'static str,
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
        self.chain == other.chain && self.command == other.command && self.allowed.is_empty()
    }
}

/// Adds `mark` to `marks` unless one the same is there already.
pub(crate) fn add_mark(marks: &mut Vec<Mark>, mark: Mark) {
    if !marks.iter().any(|kept| kept.same_as(&mark)) {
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
mod tests {
    use super::{Chain, Refusal, add_mark};
    use crate::command::uses;
    use crate::{Attributes, Origin};

    const SEND: Attributes = Attributes::new().uses(&[uses::MAIL_SEND]);

    #[test]
    fn a_client_reaches_only_what_its_first_command_declared() {
        let declared = Chain::new(Origin::client("Terminal"), "mail.send", &SEND);
        assert_eq!(declared.refusal(&SEND), None);
        let undeclared =
            Chain::new(Origin::client("Terminal"), "mail.set-subject", &Attributes::new());
        assert_eq!(undeclared.refusal(&SEND), Some(Refusal::Undeclared(uses::MAIL_SEND)));
        assert_eq!(
            undeclared.refusal(&Attributes::new().not_scriptable()),
            Some(Refusal::NotScriptable)
        );
        let person = Chain::new(Origin::Person, "mail.set-subject", &Attributes::new());
        assert_eq!(person.refusal(&SEND.not_scriptable()), None);
    }

    #[test]
    fn a_mark_holds_other_chains_until_allowed() {
        let client = Chain::new(Origin::client("Terminal"), "outbox.add", &Attributes::new());
        let later = Chain::of_app("timer");
        let mut mark = client.mark("outbox.add", "2026-12-12T11:00:00Z".parse().unwrap());
        assert!(mark.holds(uses::MAIL_SEND, &later));
        assert!(!mark.holds(uses::MAIL_SEND, &client), "a chain is never held by its own mark");
        mark.allow(uses::MAIL_SEND);
        assert!(!mark.holds(uses::MAIL_SEND, &later));
        assert!(mark.holds(uses::SHARE, &later));
    }

    #[test]
    fn a_chain_s_change_is_marked_once_and_never_replaced() {
        let at = |text: &str| text.parse().unwrap();
        let client = Chain::new(Origin::client("Terminal"), "outbox.add", &Attributes::new());
        let mut marks = Vec::new();
        add_mark(&mut marks, client.mark("outbox.add", at("2026-12-12T11:00:00Z")));
        add_mark(&mut marks, client.mark("outbox.add", at("2026-12-12T12:00:00Z")));
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].at.to_string(), "2026-12-12T11:00:00Z");
        // The same client's next call is a chain of its own: its own mark.
        let next = Chain::new(Origin::client("Terminal"), "outbox.add", &Attributes::new());
        add_mark(&mut marks, next.mark("outbox.add", at("2026-12-12T13:00:00Z")));
        assert_eq!(marks.len(), 2);
    }

    #[test]
    fn a_change_after_an_allowing_is_marked_anew() {
        let at = |text: &str| text.parse().unwrap();
        let client = Chain::new(Origin::client("Terminal"), "outbox.add", &Attributes::new());
        let later = Chain::of_app("timer");
        let mut marks = Vec::new();
        add_mark(&mut marks, client.mark("outbox.add", at("2026-12-12T11:00:00Z")));
        marks[0].allow(uses::MAIL_SEND);
        add_mark(&mut marks, client.mark("outbox.add", at("2026-12-12T12:00:00Z")));
        assert_eq!(marks.len(), 2);
        assert!(marks.iter().any(|mark| mark.holds(uses::MAIL_SEND, &later)));
    }

    #[test]
    fn a_use_is_noted_once_in_the_order_first_used() {
        let chain = Chain::of_app("sync");
        chain.note_use("network.outbound");
        chain.note_use("network.local");
        chain.note_use("network.outbound");
        assert_eq!(chain.used(), ["network.outbound", "network.local"]);
    }
}
