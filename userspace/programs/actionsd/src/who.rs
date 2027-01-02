// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who a client is, as [`naming`](crate::naming) found it from the
//! kernel's report: what its grants are kept against, who answers for it,
//! and how a card shows it.

use actions::boxes::Boxed;
use consent::Client;
use serde::{Deserialize, Serialize};

/// An app the person has: its bundle's ID and the key that signed it, in
/// the text form bundled(8) gives it. An app of the same ID that another
/// key signed is another app, and has none of the first one's grants.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppKey {
    /// The bundle's ID.
    pub id: String,
    /// The key that signed it, empty for an app of the sealed image, which
    /// the system's own signature covers.
    pub key: String,
}

/// Which client one is. Two connections of the same identity are one
/// client: they have the same grants, lists and tasks.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Identity {
    /// An app that declared the program a client, started by the system.
    App(AppKey),
    /// The person, typing at the prompt of this shell.
    Typed {
        /// The shell's process.
        shell: u64,
    },
    /// This process alone.
    Process {
        /// Its number, which no later process has.
        process: u64,
    },
    /// Code of others' that a declared app runs, and says so.
    Plugin {
        /// The app.
        app: AppKey,
        /// Its name, as the app gives it.
        name: String,
        /// The process, with which it ends.
        process: u64,
    },
    /// The pages of one site that an app shows.
    Page {
        /// The app.
        app: AppKey,
        /// The site's origin, or nothing for pages that no site sent.
        site: String,
    },
    /// Whatever runs in this box of the person's: a program in a box can do
    /// all that another in it can. A box with another folder, another
    /// program or the internet is another client.
    Boxed(Boxed),
}

impl Identity {
    /// Whether it is the same client after its process ended, so that its
    /// grants go into the store.
    pub fn lasts(&self) -> bool {
        matches!(self, Identity::App(_) | Identity::Boxed(_))
    }

    /// The process with whose end the client ends, and with it every grant
    /// it has.
    pub fn ends_with(&self) -> Option<u64> {
        match self {
            Identity::App(_) | Identity::Page { .. } | Identity::Boxed(_) => None,
            Identity::Typed { shell } => Some(*shell),
            Identity::Process { process } | Identity::Plugin { process, .. } => Some(*process),
        }
    }
}

/// Who answers for a client: what the person refuses its clients counts
/// against it too, so that a new process for each request gains nothing.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Owner {
    /// The app in whose sandbox it runs, or that started it.
    App(AppKey),
    /// The system's terminal, all of its windows together.
    Terminal,
    /// Whoever signed in from outside the desktop: every remote client of
    /// the account's together, since a new session is as cheap to make as
    /// a new process.
    Remote,
}

/// A client, named.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Named {
    /// Which client it is.
    pub identity: Identity,
    /// Who answers for it.
    pub owner: Owner,
    /// The app that a client of another login session runs in. The app does
    /// not answer for it, as its cards say that it is from outside.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inside: Option<AppKey>,
    /// Whether it is of the login session the desktop serves.
    pub local: bool,
    /// How a card shows it.
    pub shown: Client,
    /// What other cards, marks, undo steps and the log call it, such as
    /// "Terminal's client".
    pub name: String,
}

impl Named {
    /// The app that it is or runs in, wherever.
    pub fn app(&self) -> Option<&AppKey> {
        match &self.owner {
            Owner::App(app) => Some(app),
            Owner::Terminal | Owner::Remote => self.inside.as_ref(),
        }
    }
}
