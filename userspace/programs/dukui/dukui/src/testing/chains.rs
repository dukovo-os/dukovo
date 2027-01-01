// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What each chain of commands used (section 23.2 of the design): a
//! [`ChainRecord`] for each, and the marks that clients and web pages
//! left on the app's models.
//!
//! A test fails as the app settles, or as the test ends, when a chain used
//! what its first command's `uses` leaves out, when a command's own work
//! used what its own leaves out, when a `local` command's chain sent data
//! out, and when a chain of the app's own reached, past a mark, what the
//! mark's first command leaves out. A client's or a page's call would be
//! refused there, and the person never asked. Each chain leaves a record
//! for the build of the app's bundle, whether its test passes or fails.

use std::any::TypeId;

use super::TestApp;
use super::app::Engine;
use super::recorded::leave_records;
use crate::chain::{Chain, DialogKind, Mark};
use crate::ids::Address;
use crate::{FileRef, Model, Origin, Url};

/// Records what one chain did: the commands that one command, or a `start`,
/// set going.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ChainRecord {
    /// The ID of its first command, or `start`.
    pub first: &'static str,
    /// Who began it.
    pub origin: Origin,
    /// The IDs of the commands it ran, in order from the first.
    pub commands: Vec<&'static str>,
    /// The identifiers of `dukui::command::uses` that its work used, its
    /// tasks' among it, in the order first used.
    pub permissions: Vec<&'static str>,
    /// The marks it met where it sent something, or reached a command that
    /// does.
    pub marks: Vec<ChainMark>,
    /// The person's own dialogs it asked for, which stayed closed.
    pub canceled_dialogs: Vec<DialogKind>,
    /// The commands it reached with a stricter mark than its first
    /// command's: `always_ask`, `destructive`, or an always-asked
    /// identifier in its `uses`, that the first lacks, or `confirm` with a
    /// question the person was not asked. A client's or a page's chain is
    /// refused them. None when the first is `internal`, which no script,
    /// client or page can send. A chain set going apart is held to the
    /// first command of the one that did it too, but for the identifiers,
    /// and the records of both name what is stricter than that.
    pub stricter: Vec<&'static str>,
}

/// Describes a mark that a client's or a page's chain left on what it changed.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ChainMark {
    /// The client or the page.
    pub origin: Origin,
    /// The first command of the chain that left it.
    pub first: String,
    /// The text of the key it is on, or none on a whole model or
    /// component, and for one that a `Sender` handed on.
    pub key: Option<String>,
    /// The command that changed it.
    pub command: String,
}

impl ChainMark {
    fn of((key, mark): (Option<String>, Mark)) -> ChainMark {
        ChainMark {
            origin: mark.origin,
            first: mark.first.into_owned(),
            key,
            command: mark.command.into_owned(),
        }
    }
}

impl ChainRecord {
    /// The record of `chain`, or none for one that did nothing.
    fn of(chain: &Chain) -> Option<ChainRecord> {
        let seen = chain.seen().clone();
        if seen.commands.is_empty() && seen.used.is_empty() && seen.marks.is_empty() {
            return None;
        }
        Some(ChainRecord {
            first: chain.first(),
            origin: chain.origin().clone(),
            commands: seen.commands,
            permissions: seen.used,
            marks: seen.marks.into_iter().map(ChainMark::of).collect(),
            canceled_dialogs: seen.canceled,
            stricter: seen.stricter,
        })
    }
}

/// Holds an address the app opened outside itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenedLink {
    pub(crate) url: Url,
    pub(crate) origin: Origin,
}

impl OpenedLink {
    /// The whole address.
    #[must_use]
    pub fn url(&self) -> &Url {
        &self.url
    }

    /// Who began the chain that opened it.
    #[must_use]
    pub fn origin(&self) -> &Origin {
        &self.origin
    }
}

impl TestApp {
    /// What each chain of commands did so far, in the order they began.
    #[must_use]
    pub fn chains(&mut self) -> Vec<ChainRecord> {
        self.start();
        let chains = self.engine_mut().host.runtime().chains();
        chains.iter().filter_map(|chain| ChainRecord::of(chain)).collect()
    }

    /// What the chain that began last did, or none before any has.
    #[must_use]
    pub fn last_chain(&mut self) -> Option<ChainRecord> {
        self.start();
        let chains = self.engine_mut().host.runtime().chains();
        chains.iter().rev().find_map(|chain| ChainRecord::of(chain))
    }

    /// The marks of clients and pages on the app's model of the type `M`
    /// and on its keys.
    ///
    /// # Panics
    ///
    /// When the app has no model of that type.
    #[must_use]
    pub fn marks<M: Model>(&mut self) -> Vec<ChainMark> {
        self.start();
        let runtime = self.engine_mut().host.runtime_mut();
        let Some(model) = runtime.app_model_of(TypeId::of::<M>()) else {
            panic!("the app has no model of the type {}", std::any::type_name::<M>())
        };
        runtime.marks_on(Address::Model(model)).into_iter().map(ChainMark::of).collect()
    }

    /// Every address the app opened outside itself since the test began.
    #[must_use]
    pub fn opened_links(&mut self) -> Vec<OpenedLink> {
        self.start();
        self.engine_mut().host.runtime().opened_links().to_vec()
    }

    /// Every file or folder that the app showed the person in its folder
    /// with `cx.show_in_folder` since the test began.
    #[must_use]
    pub fn shown_in_folders(&mut self) -> Vec<FileRef> {
        self.settle_work();
        self.engine_mut().host.runtime().shown_in_folders().to_vec()
    }

    /// The person's own dialog that is open now.
    #[must_use]
    pub fn open_dialog(&mut self) -> Option<DialogKind> {
        self.start();
        let signing_in = self.engine_mut().host.runtime().signing_in().is_some();
        self.engine_mut().host.open_dialog().or(signing_in.then_some(DialogKind::SignIn))
    }

    /// Fails the test for what a chain used and no command declared.
    pub(super) fn check_chains(&self) {
        let Some(engine) = &self.engine else { return };
        let mut faults = Vec::new();
        for chain in engine.host.runtime().chains() {
            faults.append(&mut chain.seen().faults);
        }
        assert!(
            faults.is_empty(),
            "commands leave out of `#[command(uses(..))]` what their work uses:\n  {}",
            faults.join("\n  ")
        );
    }
}

impl TestApp {
    /// Fails the test for a `cx.focus` that found nothing: the keyboard
    /// stayed where it was, which a person who uses no mouse would meet.
    pub(super) fn check_focus(&mut self) {
        let Some(engine) = &mut self.engine else { return };
        let lost = engine.host.runtime_mut().take_lost_focus();
        assert!(
            lost.is_empty(),
            "nothing that shows has the name:\n  {}\n`cx.focus` takes the name that `.id(..)` \
             gives an element in the view of the component that calls it. A part names its own: \
             send it a command whose `run` calls `cx.focus`",
            lost.join("\n  ")
        );
    }
}

/// The app is over, so its chains did all they will.
impl Drop for Engine {
    fn drop(&mut self) {
        leave_records(self.host.runtime().chains());
    }
}

/// A test may end before it settles.
impl Drop for TestApp {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.check_chains();
        }
    }
}
