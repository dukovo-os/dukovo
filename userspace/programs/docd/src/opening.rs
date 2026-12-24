// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Opening files with apps: which app a file goes to, and what goes along
//! with it (ADRs 0760 and 1225).
//!
//! bundled(8) knows which apps open a kind, and docd what kind a file is,
//! since it alone of the two gets at the person's files. Nothing here starts
//! an app: the program that asked does, or the desktop for an app that
//! asked. What would run instead of being opened goes to no app by itself
//! (ADR 1228).

use std::collections::BTreeMap;
use std::io;

use file_job::files::{Files, Held, reach};
use file_job::system::System;
use file_job::why::why;
use file_types::marks::Origin;
use file_types::{ANYTHING, HEAD, Kind, Opening, TEXT, opening};
use file_work::apps::{self, Along, NotOpened, NotOpenedWhy, Openers, Opens, Refused, Start, With};
use file_work::names::stem_and_ending;
use file_work::places::keeper;
use file_work::said::Why;
use file_work::{join, split};
use launchers::openers::Opener;
use manifest::bundle::opens::{RELATED_FOLDER, RELATED_NAME};

use crate::documents::open_file;
use crate::handing::{Given, Handing, Wants, theirs};
use crate::hands::Entry;
use crate::tickets;
use crate::who::AppKey;

/// The type of a folder, which no app opens by itself.
const FOLDER: &str = "inode/directory";

/// A file to be opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// How the program that asked names it.
    pub named: String,
    /// The file.
    pub file: tickets::File,
}

/// What kind of file one is.
struct Is {
    /// The media type.
    kind: &'static str,
    /// The one whose apps open it: what starts something here or elsewhere
    /// is text to an app, if it is written as text.
    as_kind: Option<&'static str>,
    /// What a double press does with it.
    opening: Opening,
}

/// The kind of the file at `place`.
fn kind_of(place: &str) -> io::Result<Is> {
    let (folder, name) = split(place).ok_or(io::ErrorKind::InvalidInput)?;
    let folder = reach(&System, folder)?;
    let file = open_file(&folder, name, false)?;
    let mut head = [0; HEAD];
    let length = System.read(&file, 0, &mut head)?;
    let kinds = file_types::system();
    let kind = kinds.of(name, &head[..length]);
    let may_run = System.facts_of(Held::File(&file))?.mode & 0o111 != 0;
    let asks_first = Origin::of(&file).is_some_and(|origin| origin.asks_first());
    let acts = kind.filter(|kind| kind.acts().is_some());
    let is_text = |kind: &Kind| kinds.opened_as(kind.name()).iter().any(|kind| kind == TEXT);
    Ok(Is {
        kind: kind.map_or(ANYTHING, Kind::name),
        as_kind: acts.is_some_and(is_text).then_some(TEXT),
        opening: opening(kind, may_run, asks_first),
    })
}

/// The app and the launcher in `BUNDLE/LAUNCHER`, or a program of the
/// system's.
fn with(launcher: &str) -> With {
    let (app, launcher) = launcher
        .split_once('/')
        .map_or((launcher, None), |(app, launcher)| (app, Some(launcher.to_owned())));
    With { app: app.to_owned(), launcher }
}

/// Whether `opener` is what `with` names.
fn is_with(opener: &Opener, asked: &With) -> bool {
    let is = with(&opener.launcher);
    is.app == asked.app && (asked.launcher.is_none() || is.launcher == asked.launcher)
}

/// Whether an app is confined: all but the system's own programs are.
fn is_confined(opener: &Opener) -> bool {
    opener.launcher.contains('/')
}

/// The files that go to one app.
struct Goes {
    opener: Opener,
    files: Vec<(Entry, String)>,
    /// How the program that asked names them.
    named: Vec<String>,
}

impl Handing {
    /// The apps that open the file `name` that is `is`.
    fn openers_of(&self, is: &Is, name: &str) -> io::Result<launchers::openers::Openers> {
        match is.as_kind {
            Some(kind) => self.bundled.openers(kind, None),
            None => self.bundled.openers(is.kind, Some(name)),
        }
    }

    /// Which apps open the file at `place`.
    ///
    /// # Errors
    ///
    /// Why that cannot be said.
    pub fn openers(&self, place: &str) -> Result<Openers, Refused> {
        let failed = |error: &io::Error| Refused::Failed(why(error));
        let is = kind_of(place).map_err(|e| failed(&e))?;
        let name = split(place).map_or("", |(_, name)| name);
        let found = self.openers_of(&is, name).map_err(|e| failed(&e))?;
        let goes_first = is.opening == Opening::App;
        let apps = found.apps.iter().enumerate().map(|(at, opener)| apps::Opener {
            with: with(&opener.launcher),
            name: opener.name.clone(),
            change: opener.change,
            terminal: opener.terminal,
            first: goes_first && at == 0 && opener.step.is_some(),
            confined: is_confined(opener),
        });
        let apps = apps.collect();
        // What acts is called what it is, and not a text.
        let own = is.as_kind.and_then(|_| file_types::system().by_type(is.kind));
        let (kind, words) = own.map_or_else(
            || (found.kind.clone(), found.words.clone()),
            |own| (own.name().to_owned(), own.words().to_owned()),
        );
        Ok(Openers { kind, words, apps })
    }

    /// Hands `files` to the apps that open them, or all to the app `asked`,
    /// if there is one, and says which apps to start. With `read_only` none
    /// may be changed.
    ///
    /// # Errors
    ///
    /// [`Refused::NoApp`] when `asked` is no app that opens files.
    pub fn open(
        &self,
        files: Vec<Named>,
        asked: Option<&With>,
        read_only: bool,
    ) -> Result<Opens, Refused> {
        let other = asked.map(|asked| self.any_opener(asked)).transpose()?;
        let mut goes: BTreeMap<String, Goes> = BTreeMap::new();
        let mut opens = Opens::default();
        for Named { named, file } in files {
            match self.goes(file, asked.zip(other.as_ref()), read_only) {
                Ok((opener, entry)) => {
                    let to = goes.entry(opener.launcher.clone());
                    let to = to.or_insert(Goes { opener, files: Vec::new(), named: Vec::new() });
                    to.files.push(entry);
                    to.named.push(named);
                }
                Err(why) => opens.left.push(NotOpened { file: named, why }),
            }
        }
        for Goes { opener, files, named } in goes.into_values() {
            let with = with(&opener.launcher);
            let given = match key_of(&opener) {
                Some(key) => self.hand(&key, None, files, true),
                None => Ok(theirs(files)),
            };
            let Ok(given) = given else {
                // It has as many as an app can have.
                let why = |file| NotOpened { file, why: NotOpenedWhy::Failed(Why::Full) };
                opens.left.extend(named.into_iter().map(why));
                continue;
            };
            self.are_used(&given, Some(&with.app));
            opens.starts.push(Start {
                with,
                name: opener.name,
                terminal: opener.terminal,
                files: given.iter().map(Given::path).collect(),
            });
        }
        Ok(opens)
    }

    /// The app that `file` goes to, `asked` if there is one, and what it is
    /// handed.
    fn goes(
        &self,
        file: tickets::File,
        asked: Option<(&With, &Opener)>,
        read_only: bool,
    ) -> Result<(Opener, (Entry, String)), NotOpenedWhy> {
        let failed = |refused| {
            NotOpenedWhy::Failed(match refused {
                Refused::Failed(why) => why,
                _ => Why::Denied,
            })
        };
        let entry = self.entry(file, Wants::Any).map_err(failed)?;
        let opener = if entry.folder {
            let (_, opener) = asked.ok_or_else(|| NotOpenedWhy::NoApp(FOLDER.to_owned()))?;
            opener.clone()
        } else {
            let of = |error: io::Error| NotOpenedWhy::Failed(why(&error));
            let is = kind_of(&entry.place).map_err(of)?;
            if asked.is_none() && is.opening != Opening::App {
                return Err(NotOpenedWhy::Acts(is.kind.to_owned()));
            }
            let openers = self.openers_of(&is, entry.name()).map_err(of)?;
            match asked {
                Some((asked, other)) => {
                    let named = openers.apps.iter().find(|opener| is_with(opener, asked));
                    named.unwrap_or(other).clone()
                }
                None => {
                    let first = openers.first().cloned();
                    first.ok_or_else(|| NotOpenedWhy::NoApp(openers.kind.clone()))?
                }
            }
        };
        let change = entry.change && opener.change && !read_only;
        let entry = self.with_related(Entry { change, ..entry }, &opener.related);
        Ok((opener, entry))
    }

    /// The app that `asked` names, whatever it opens.
    fn any_opener(&self, asked: &With) -> Result<Opener, Refused> {
        let kinds = self.bundled.all_openers().map_err(|e| Refused::Failed(why(&e)))?;
        let mut rows = kinds.into_iter().flat_map(|kind| kind.apps);
        let first = rows.find(|opener| is_with(opener, asked)).ok_or(Refused::NoApp)?;
        // It is asked for a file of a kind it does not name: nothing goes
        // along, and it may change it if it changes any.
        let is_same = |opener: &Opener| opener.launcher == first.launcher && opener.change;
        let change = first.change || rows.any(|opener| is_same(&opener));
        Ok(Opener { change, step: None, related: Vec::new(), ..first })
    }

    // What goes along.

    /// `entry`, a file, with what an app that opens it says it cannot do
    /// without: files beside it, or the folder with the file in it.
    fn with_related(&self, entry: Entry, related: &[String]) -> (Entry, String) {
        let Some((folder, name)) = split(&entry.place).filter(|_| !entry.folder && !entry.copy)
        else {
            return (entry, String::new());
        };
        // A project has a folder of its own. One that lies among all else,
        // as in Downloads, comes alone.
        let home = &self.common.home;
        let is_own =
            |folder: &str| keeper(folder, home).is_none() && !self.common.is_hidden(&entry, folder);
        if related.iter().any(|related| related == RELATED_FOLDER) && is_own(folder) {
            let whole = Entry { place: folder.to_owned(), folder: true, ..entry.clone() };
            return (whole, name.to_owned());
        }
        let Ok(at) = reach(&System, folder) else { return (entry, String::new()) };
        let (stem, _) = stem_and_ending(name);
        let is_file = |name: &String| {
            let facts = System.facts(&at, name).ok().flatten();
            facts.is_some_and(|facts| facts.kind == file_job::files::Kind::File)
        };
        let along = related.iter().filter_map(|related| related.strip_prefix(RELATED_NAME));
        let along = along.map(|ending| format!("{stem}.{ending}"));
        let along = along.filter(|along| along != name).filter(is_file).collect();
        (Entry { along, ..entry }, String::new())
    }

    /// `entry`, which the person chose in a chooser of the app with this
    /// key, with what goes along with it.
    #[must_use]
    pub fn with_along(&self, key: &AppKey, entry: Entry) -> (Entry, String) {
        let related = || -> io::Result<Vec<String>> {
            let openers = self.openers_of(&kind_of(&entry.place)?, entry.name())?;
            let own = openers.apps.into_iter().find(|opener| key_of(opener).as_ref() == Some(key));
            Ok(own.map_or_else(Vec::new, |opener| opener.related))
        };
        // An app that says nothing of the kind gets the file alone.
        let related = if entry.folder { Vec::new() } else { related().unwrap_or_default() };
        self.with_related(entry, &related)
    }

    /// What goes along with the files at `places` if the person chooses them
    /// for the app with this key.
    #[must_use]
    pub fn along(&self, key: &AppKey, places: Vec<String>) -> Vec<Along> {
        let mut along = Vec::new();
        for place in places {
            let file = tickets::File { place, change: true, copy: false };
            let Ok(entry) = self.entry(file, Wants::Files) else { continue };
            let (entry, beneath) = self.with_along(key, entry);
            let folder = split(&entry.place).map_or("/", |(folder, _)| folder);
            along.extend(
                entry.along.iter().map(|name| Along { path: join(folder, name), folder: false }),
            );
            if !beneath.is_empty() {
                along.push(Along { path: entry.place.clone(), folder: true });
            }
        }
        along
    }
}

/// Under which key docd keeps what a confined app has.
fn key_of(opener: &Opener) -> Option<AppKey> {
    let id = with(&opener.launcher).app;
    is_confined(opener).then(|| AppKey { id, key: opener.key.clone().unwrap_or_default() })
}
