// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's apps that offer actions, from their signed manifests, and
//! the names of the others.
//!
//! bundled(8) says which apps there are, under which key and from where
//! ([`Source`]); what each offers is read from its folder and held to the
//! signed list of its files ([`Catalog::read`]). What a client sees of an
//! app is made from that alone, with no app started: the names it is called
//! by ([`prefix`]), its tools, resources and prompts ([`tool`]), their
//! addresses ([`address`]) and its skills ([`skill`]).
//!
//! An app that is missing for a client is in [`Catalog::problems`], which
//! the service logs.

pub mod address;
mod find;
mod label;
pub mod prefix;
mod read;
pub mod skill;
pub mod tool;

#[cfg(test)]
pub(crate) mod testing;

use std::collections::BTreeMap;
use std::path::PathBuf;

use manifest::bundle::actions::{Action, Actions, Risk};

pub use self::find::folded;
pub use self::label::Texts;
pub use self::prefix::Prefixes;
pub use self::read::{ReadFile, read_file};
use crate::who::AppKey;

/// The most apps the catalog holds: more than a person installs, and few
/// enough that their manifests stay small beside the machine's memory.
pub const APPS_MAX: usize = 1024;

/// The most problems kept for the log, so that apps made to be wrong cost
/// little.
const PROBLEMS_MAX: usize = 64;

/// Where an app is from, by bundled(8)'s word. An app's own word that its
/// work stays on the machine counts only where Dukovo checked it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    /// The sealed image of the system.
    Sealed,
    /// Dukovo's catalog.
    Dukovo,
    /// Another catalog, a feed or a file.
    Other,
}

/// An app that offers actions.
#[derive(Clone, Debug)]
pub struct App {
    /// The app.
    pub key: AppKey,
    /// Its name, in the person's language where it has one.
    pub name: String,
    /// Its version.
    pub version: String,
    /// What its tools' names start with, before any suffix.
    pub short: String,
    /// Where it is from.
    pub from: From,
    /// The folder of the version installed.
    pub folder: PathBuf,
    /// What it offers.
    pub actions: Actions,
}

impl App {
    /// The action `id`, whether or not a client may call it.
    pub fn action(&self, id: &str) -> Option<&Action> {
        self.actions.list.iter().find(|action| action.id.0 == id)
    }

    /// What a client's call of `action`, one of its own, can do.
    pub fn risk(&self, action: &Action) -> Risk {
        match self.from {
            From::Sealed | From::Dukovo => action.risk,
            From::Other => action.risk_unless_vouched(&self.actions),
        }
    }
}

/// A bundle that bundled(8) says the account can run: one line of its
/// answer to `apps`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// The bundle's full ID.
    pub id: String,
    /// The version installed.
    pub version: String,
    /// The key that signed it, as [`AppKey::key`] has it.
    pub key: String,
    /// Where it is from, by bundled's registry and never by the manifest.
    pub from: From,
    /// The folder of the version installed.
    pub folder: String,
}

/// The language tags of `value`, which is the `LANGUAGE` windowd(1) starts
/// the service with: the most wanted first, with `:` between them.
#[must_use]
pub fn languages(value: &str) -> Vec<String> {
    value.split(':').filter(|tag| !tag.is_empty()).map(str::to_owned).collect()
}

/// What is known of every app that is installed, whether or not it offers
/// actions: enough to name a client in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    /// Its name, in the person's language where it has one.
    pub name: String,
    /// The version installed.
    pub version: String,
    /// The folder of that version.
    pub folder: PathBuf,
    /// Its programs that are AI clients (`actions.client`), each by its
    /// path in that folder.
    pub clients: Vec<String>,
}

/// The apps that are installed, and what those of them with actions offer.
#[derive(Debug, Default)]
pub struct Catalog {
    apps: BTreeMap<AppKey, (App, Texts)>,
    /// Every app, those too with no actions, or none that there is room
    /// for. One whose files do not hold has nothing here that it said.
    installed: BTreeMap<AppKey, Option<Installed>>,
    problems: Vec<String>,
}

impl Catalog {
    /// Reads the apps of `sources`, with names and titles in `languages`
    /// (BCP 47, most wanted first), through `open`. An app whose folder
    /// does not hold what its key signed, or whose manifest is refused, is
    /// left out and said in [`Catalog::problems`]. It runs at each install
    /// and update, and reads of an app with no actions its manifest and
    /// what vouches for it, no more.
    #[must_use]
    pub fn read(sources: Vec<Source>, languages: &[String], open: &ReadFile<'_>) -> Catalog {
        let reader = read::Reader::new(languages, open);
        let mut catalog = Catalog::default();
        for source in sources {
            let mut problems = Vec::new();
            let key = AppKey { id: source.id.clone(), key: source.key.clone() };
            let found = reader.app(&source, &mut problems).map_err(|why| problems.push(why)).ok();
            let (installed, offers) = found.unzip();
            catalog.installed.insert(key.clone(), installed);
            match offers.flatten() {
                Some(offers) if catalog.apps.len() < APPS_MAX => {
                    catalog.apps.insert(key, *offers);
                }
                Some(_) => problems.push(format!("more than {APPS_MAX} apps: it offers nothing")),
                None => {}
            }
            for why in problems {
                catalog.problem(format!("{}: {why}", source.id.escape_debug()));
            }
        }
        catalog
    }

    /// A catalog of `apps` as they are given, with no words of theirs, for
    /// the tests of the parts that read one.
    #[cfg(test)]
    pub(crate) fn of(apps: Vec<App>) -> Catalog {
        let known = |app: &App| Installed {
            name: app.name.clone(),
            version: app.version.clone(),
            folder: app.folder.clone(),
            clients: Vec::new(),
        };
        let installed = apps.iter().map(|app| (app.key.clone(), Some(known(app)))).collect();
        let apps = apps.into_iter().map(|app| (app.key.clone(), (app, Texts::default())));
        Catalog { apps: apps.collect(), installed, ..Catalog::default() }
    }

    fn problem(&mut self, why: String) {
        if self.problems.len() < PROBLEMS_MAX {
            self.problems.push(why);
        }
    }

    /// Whether the app `key` is installed. One whose files do not hold is
    /// too: nothing that is kept about it goes for that.
    #[must_use]
    pub fn is_installed(&self, key: &AppKey) -> bool {
        self.installed.contains_key(key)
    }

    /// The app `key`, if it offers actions.
    #[must_use]
    pub fn app(&self, key: &AppKey) -> Option<&App> {
        self.apps.get(key).map(|(app, _)| app)
    }

    /// The name of the app `key`, whether or not it has actions.
    #[must_use]
    pub fn name(&self, key: &AppKey) -> Option<&str> {
        self.installed(key).map(|app| app.name.as_str())
    }

    /// What is known of the app `key`, whether or not it has actions.
    #[must_use]
    pub fn installed(&self, key: &AppKey) -> Option<&Installed> {
        self.installed.get(key)?.as_ref()
    }

    /// Every app with actions, by its key.
    pub fn apps(&self) -> impl Iterator<Item = &App> {
        self.apps.values().map(|(app, _)| app)
    }

    /// The titles of the app `key`, empty for an app that is not here.
    #[must_use]
    pub fn texts(&self, key: &AppKey) -> &Texts {
        self.apps.get(key).map_or(Texts::none(), |(_, texts)| texts)
    }

    /// The apps a client means by `words`: an app's name or short name in
    /// any language it ships, or one of its kinds.
    #[must_use]
    pub fn matching(&self, words: &str) -> Vec<&App> {
        let Some(wanted) = find::wanted(words) else {
            return Vec::new();
        };
        let meant = |(app, texts): &&(App, Texts)| {
            texts.names.contains(&wanted)
                || app.actions.kinds.iter().any(|kind| kind.word() == wanted)
        };
        self.apps.values().filter(meant).map(|(app, _)| app).collect()
    }

    /// The apps of the sealed image.
    #[must_use]
    pub fn system(&self) -> Vec<&App> {
        self.apps().filter(|app| app.from == From::Sealed).collect()
    }

    /// Why apps or their translations were left out, for the log.
    #[must_use]
    pub fn problems(&self) -> &[String] {
        &self.problems
    }
}

#[cfg(test)]
mod tests;
