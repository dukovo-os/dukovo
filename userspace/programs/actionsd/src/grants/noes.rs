// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The kept noes: what the person does not want to be asked again.
//!
//! A no is kept against whoever would only come back to ask: a client that
//! lasts itself, and for one that ends with its process, who answers for
//! it, since its next process is another client. What it covers follows
//! the card it was given on.

use actions::boxes::Boxed;
use serde::{Deserialize, Serialize};

use crate::who::{AppKey, Identity, Named, Owner};

/// How many are kept. Each took a press of the person's; past that the
/// oldest goes, and is only asked again.
const NOES_MOST: usize = 2000;

/// Whom a no is kept against.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "against", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Against {
    /// An app that is a client itself.
    App {
        /// The app.
        app: AppKey,
    },
    /// Each plug-in of this name of an app's.
    Plugin {
        /// The app.
        app: AppKey,
        /// The plug-in's name.
        name: String,
    },
    /// The pages of one site that an app shows.
    Page {
        /// The app.
        app: AppKey,
        /// The site's origin.
        site: String,
    },
    /// Each process this one answers for.
    Owner {
        /// Who.
        owner: Owner,
    },
    /// Whatever runs in this box.
    Boxed {
        /// The box.
        boxed: Boxed,
    },
    /// The person, typing in this shell: kept in memory, as long as the
    /// shell runs.
    Shell {
        /// The shell's process.
        shell: u64,
    },
}

impl Against {
    /// Whom a no to `who` is kept against.
    pub fn of(who: &Named) -> Against {
        match &who.identity {
            Identity::App(app) => Against::App { app: app.clone() },
            Identity::Plugin { app, name, .. } => {
                Against::Plugin { app: app.clone(), name: name.clone() }
            }
            Identity::Page { app, site } => Against::Page { app: app.clone(), site: site.clone() },
            Identity::Typed { shell } => Against::Shell { shell: *shell },
            Identity::Boxed(boxed) => Against::Boxed { boxed: boxed.clone() },
            Identity::Process { .. } => Against::Owner { owner: who.owner.clone() },
        }
    }

    /// Whether it goes into the store.
    pub(super) fn lasts(&self) -> bool {
        !matches!(self, Against::Shell { .. })
    }

    /// Whether it is against `removed`, or code of its own.
    pub(super) fn is_of(&self, removed: &AppKey) -> bool {
        self.app() == Some(removed)
    }

    /// The app that answers for whom it is against.
    pub(super) fn app(&self) -> Option<&AppKey> {
        match self {
            Against::App { app } | Against::Plugin { app, .. } | Against::Page { app, .. } => {
                Some(app)
            }
            Against::Owner { owner: Owner::App(app) } => Some(app),
            Against::Owner { .. } | Against::Boxed { .. } | Against::Shell { .. } => None,
        }
    }
}

/// What a no covers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "covers", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Covers {
    /// Every app: the no to a client's first card.
    Everything,
    /// Asking for an app with these words, folded as matching folds them.
    Words {
        /// The words.
        words: String,
    },
    /// Being asked about this app when a client asks for one. The client is
    /// never told of it.
    App {
        /// The app.
        app: AppKey,
    },
    /// One action.
    Action {
        /// The app it is of.
        app: AppKey,
        /// Its ID.
        action: String,
    },
}

impl Covers {
    /// The app it is about.
    fn app(&self) -> Option<&AppKey> {
        match self {
            Covers::App { app } | Covers::Action { app, .. } => Some(app),
            Covers::Everything | Covers::Words { .. } => None,
        }
    }
}

/// Why a no is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Why {
    /// The person chose not to be asked again.
    Person,
    /// The person asked a manager, whose yes takes it away.
    Asked,
    /// The account's rule allows no client.
    Rule,
}

/// A kept no.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct No {
    /// Against whom.
    pub against: Against,
    /// What it covers.
    pub covers: Covers,
    /// Why it is kept.
    pub why: Why,
    /// What the client was called.
    pub client: String,
    /// The name of the app it is about, if it is about one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub app: String,
    /// When it was given, in seconds since 1970.
    pub at: u64,
}

/// Every kept no, the oldest first.
#[derive(Debug, Default)]
pub(super) struct Noes(pub Vec<No>);

impl Noes {
    /// Whether a no against `against` covers just this.
    pub fn cover(&self, against: &Against, covers: &Covers) -> bool {
        self.0.iter().any(|no| no.against == *against && no.covers == *covers)
    }

    pub fn keep(&mut self, no: No) {
        self.0.retain(|kept| kept.against != no.against || kept.covers != no.covers);
        super::keep(&mut self.0, no, NOES_MOST);
    }

    /// The ones that go into the store.
    pub fn lasting(&self) -> Vec<No> {
        self.0.iter().filter(|no| no.against.lasts()).cloned().collect()
    }

    /// The shell `shell` ended.
    pub fn ended(&mut self, shell: u64) {
        self.0.retain(|no| no.against != Against::Shell { shell });
    }

    /// `removed` was removed: what is kept against it goes, and what is
    /// kept about it.
    pub fn removed(&mut self, removed: &AppKey) {
        self.0.retain(|no| no.covers.app() != Some(removed) && !no.against.is_of(removed));
    }

    /// The apps they are about or against.
    pub fn apps(&self) -> impl Iterator<Item = &AppKey> {
        self.0.iter().flat_map(|no| no.covers.app().into_iter().chain(no.against.app()))
    }
}
