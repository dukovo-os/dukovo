// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a chain's first command says of itself, and which commands a
//! client's or a page's chain may reach on the answer that command was
//! given (sections 8.4, 9.1 and 43.2 of the design).

use dukui_actions_protocol::Stricter as Strictness;

use crate::command::{AnyCommand, label_message, uses};
use crate::{Attributes, Text};

/// What a command's attributes say of it, for the chain it begins and for
/// one that reaches it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Terms {
    attributes: Attributes,
    /// The message whose `.confirm` attribute the person answers, for a
    /// command marked `confirm`.
    asks: Option<Text>,
}

impl Terms {
    /// The terms of `command`.
    pub(crate) fn of(command: &dyn AnyCommand) -> Terms {
        let attributes = command.attributes();
        let asks = attributes.confirm.then(|| label_message(command));
        Terms { attributes, asks }
    }

    /// These terms, as strict as the command's values make it.
    pub(crate) fn raised(mut self, stricter: Option<Strictness>) -> Terms {
        match stricter {
            Some(Strictness::AlwaysAsked) => self.attributes.always_ask = true,
            Some(Strictness::Changes) => self.attributes.view = false,
            Some(Strictness::Reads) | None => {}
        }
        self
    }

    /// The terms of a command of `attributes`, whose question, if it asks
    /// one, no one can tell.
    pub(crate) fn of_attributes(attributes: &Attributes) -> Terms {
        Terms { attributes: *attributes, asks: None }
    }

    /// The terms of a command with no mark: every mark of another is
    /// stricter.
    pub(super) fn plain() -> Terms {
        Terms::of_attributes(&Attributes::new())
    }

    /// Whether no person, script or client can send the command.
    pub(super) fn is_internal(&self) -> bool {
        self.attributes.internal
    }

    /// Whether the command changes only what a window shows.
    pub(super) fn views(&self) -> bool {
        self.attributes.view
    }

    /// Whether a chain the command begins may use `identifier`: its `uses`
    /// names it, and a `local` command's sends nothing out of the app.
    fn allows(&self, identifier: &str) -> bool {
        self.declares_use(identifier) && !self.keeps_in(identifier)
    }

    /// Whether the command is `local` and `identifier` sends data out.
    pub(super) fn keeps_in(&self, identifier: &str) -> bool {
        self.attributes.local && uses::SENDING.contains(&identifier)
    }

    /// The guarded identifiers a chain the command begins may use, in the
    /// one order that marks keep, whatever order its `uses` names them in.
    pub(super) fn allowed(&self) -> Vec<&'static str> {
        guarded_uses().filter(|identifier| self.allows(identifier)).collect()
    }

    /// Whether the command's `uses` names `identifier`.
    pub(super) fn declares_use(&self, identifier: &str) -> bool {
        self.attributes.uses.contains(&identifier)
    }

    /// The guarded identifiers the command's `uses` names.
    pub(super) fn declares(&self) -> impl Iterator<Item = &'static str> {
        self.attributes.uses.iter().copied().filter(|identifier| guarded(identifier))
    }

    /// Whether no one is asked about a client's call of the command: a
    /// `view` command that is not marked `always_ask`, sends nothing out of
    /// the app and uses nothing that is always asked about.
    fn is_unasked(&self) -> bool {
        let guarded = self.declares().next().is_some();
        self.attributes.view && !self.attributes.always_ask && !guarded
    }

    /// Whether both commands' `uses` name the same.
    pub(super) fn declare_as(&self, other: &Terms) -> bool {
        self.attributes.uses == other.attributes.uses
    }

    /// Whether a client's or a page's chain is held to `other` as it is to
    /// these: what the one allows the other does, asking the person the
    /// same.
    pub(super) fn hold_as(&self, other: &Terms) -> bool {
        self.declare_as(other)
            && self.attributes.local == other.attributes.local
            && self.is_unasked() == other.is_unasked()
            && stricter(self, other).is_none()
            && stricter(other, self).is_none()
    }

    /// What the person is asked before a `confirm` command, in English.
    fn question(&self) -> Option<String> {
        let asks = self.asks.as_ref()?;
        Some(asks.english_attribute("confirm").unwrap_or_else(|| asks.in_english()))
    }

    /// Why a client's or a page's chain that a command of these terms began
    /// may not run a command of `then`, before any marks are asked about.
    pub(super) fn refusal(&self, then: &Terms) -> Option<Refusal> {
        if then.attributes.not_scriptable {
            return Some(Refusal::NotScriptable);
        }
        if let Some(identifier) = then.declares().find(|used| !self.declares_use(used)) {
            return Some(Refusal::Undeclared(identifier));
        }
        if let Some(mark) = stricter(self, then) {
            return Some(Refusal::Stricter(mark));
        }
        let changes = !then.attributes.view && !then.is_internal();
        (self.is_unasked() && changes).then_some(Refusal::Change)
    }

    /// Why a chain of the app's own may not run a command of `then`, when a
    /// client's or a page's chain that a command of these terms began set it
    /// going apart. The marks' card asks about the identifiers `then` uses,
    /// and the app's own work may change what a `view` command does not.
    pub(super) fn refusal_apart(&self, then: &Terms) -> Option<Refusal> {
        if then.attributes.not_scriptable {
            return Some(Refusal::NotScriptable);
        }
        self.stricter_apart(then).map(Refusal::Stricter)
    }

    /// The mark that makes `then` stricter than these in a chain set going
    /// apart, where the marks' card asks about its identifiers.
    pub(super) fn stricter_apart(&self, then: &Terms) -> Option<Stricter> {
        stricter(self, then).filter(|mark| !matches!(mark, Stricter::Uses(_)))
    }

    /// Why a client's or a page's chain that a command of these terms began
    /// may not use `identifier`, before any marks are asked about.
    pub(super) fn use_refusal(&self, identifier: &'static str) -> Option<Refusal> {
        if self.keeps_in(identifier) {
            Some(Refusal::Local(identifier))
        } else if self.declares_use(identifier) {
            None
        } else {
            Some(Refusal::Undeclared(identifier))
        }
    }
}

/// Whether an identifier is one a chain is held to: one that sends data
/// out of the app, or one that is always asked about.
pub(crate) fn guarded(identifier: &str) -> bool {
    guarded_uses().any(|guarded| guarded == identifier)
}

/// The identifiers a chain is held to, always in the same order.
pub(super) fn guarded_uses() -> impl Iterator<Item = &'static str> {
    uses::SENDING.iter().chain(&uses::ALWAYS_ASKED).copied()
}

/// A mark that a command carries and its chain's first command does not,
/// so the answer the first was given does not cover it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stricter {
    /// `always_ask`.
    AlwaysAsk,
    /// `destructive`.
    Destructive,
    /// `confirm`, with a question the person was not asked.
    Confirm,
    /// This always-asked identifier in its `uses`.
    Uses(&'static str),
}

/// The mark that makes `then` stricter than `first`, the first command of
/// the chain that reaches it, if one does. The runtime's check, the record
/// a test reads and a walk of the app's commands all ask here, so none is
/// laxer than another.
pub(crate) fn stricter(first: &Terms, then: &Terms) -> Option<Stricter> {
    let (asked, asks) = (&first.attributes, &then.attributes);
    if asks.always_ask && !asked.always_ask {
        return Some(Stricter::AlwaysAsk);
    }
    if asks.destructive && !asked.destructive {
        return Some(Stricter::Destructive);
    }
    if asks.confirm && (!asked.confirm || first.question() != then.question()) {
        return Some(Stricter::Confirm);
    }
    let always_asked = uses::ALWAYS_ASKED.iter().copied();
    always_asked
        .filter(|identifier| asks.uses.contains(identifier))
        .find(|identifier| !asked.uses.contains(identifier))
        .map(Stricter::Uses)
}

/// Why a chain may not run a command, or use what its work asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// A client or a page sent a command a person alone may send.
    NotScriptable,
    /// A client's or a page's chain reached a use of an identifier that
    /// the chain's first command leaves out of its `uses`.
    Undeclared(&'static str),
    /// A client's or a page's chain reached a use of a sending identifier
    /// for the work of a `local` command.
    Local(&'static str),
    /// A client's or a page's chain, or one it set going apart, reached a
    /// command with a stricter mark than its first command's, which needs a
    /// yes of its own. A client's call waits for the card that asks, and any
    /// other chain has no call for a card to name.
    Stricter(Stricter),
    /// A client's or a page's `view` command, which no one is asked about,
    /// reached a change, which someone is. It waits for the same card, or is
    /// refused as one with a stricter mark is.
    Change,
    /// A mark the chain met was not allowed for this identifier.
    Marked(&'static str),
    /// A send was asked for where no chain can be told, so no one can say
    /// for whom it is.
    Unknown(&'static str),
}

impl Refusal {
    /// What the sender, the script or the client is told.
    pub(crate) fn reason(self) -> Text {
        let of = |message: &'static str, identifier: &'static str| {
            Text::message(message).arg("identifier", identifier)
        };
        match self {
            Refusal::NotScriptable => Text::message("dukui-refused-not-scriptable"),
            Refusal::Undeclared(identifier) => of("dukui-refused-undeclared", identifier),
            Refusal::Local(identifier) => of("dukui-refused-local", identifier),
            Refusal::Stricter(_) => Text::message("dukui-refused-stricter"),
            Refusal::Change => Text::message("dukui-refused-change"),
            Refusal::Marked(identifier) => of("dukui-refused-marked", identifier),
            Refusal::Unknown(identifier) => of("dukui-refused-unknown", identifier),
        }
    }
}

/// For the log, in the words of the attributes.
impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::NotScriptable => f.write_str("the command is `not_scriptable`"),
            Refusal::Undeclared(identifier) => {
                write!(f, "the chain's first command does not declare {identifier}")
            }
            Refusal::Local(identifier) => {
                write!(f, "a `local` command's chain never reaches {identifier}")
            }
            Refusal::Stricter(Stricter::Uses(identifier)) => {
                write!(f, "the chain's first command was not asked about for {identifier}")
            }
            Refusal::Stricter(mark) => {
                let mark = match mark {
                    Stricter::AlwaysAsk => "always_ask",
                    Stricter::Destructive => "destructive",
                    _ => "confirm",
                };
                write!(f, "the chain's first command was not asked about as `{mark}`")
            }
            Refusal::Change => {
                f.write_str("the chain's first command, a `view` one, changes no data")
            }
            Refusal::Marked(identifier) => {
                write!(f, "a mark the chain met was not allowed for {identifier}")
            }
            Refusal::Unknown(identifier) => {
                write!(f, "no chain can be told for a use of {identifier}")
            }
        }
    }
}

#[cfg(test)]
mod tests;
