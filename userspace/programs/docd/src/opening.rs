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

use file_job::files::{Files, reach};
use file_job::system::System;
use file_job::why::why;
use file_types::{ANYTHING, Kind, Look, Opening};
use file_work::apps::{
    self, Along, Asker, NotOpened, NotOpenedWhy, Openers, Opens, Refused, Start, WHICH_MAX, Which,
    With,
};
use file_work::holding::Holding;
use file_work::names::stem_and_ending;
use file_work::places::keeper;
use file_work::said::Why;
use file_work::{join, split};
use launchers::openers::holds;
use launchers::openers::{Opener, Openers as Lines};
use manifest::bundle::opens::{RELATED_FOLDER, RELATED_NAME};

use crate::documents::open_file;
use crate::handing::{Given, Handing, Wants, theirs};
use crate::hands::Entry;
use crate::tickets;
use crate::who::AppKey;

/// The type of a folder, which no app opens by itself.
const FOLDER: &str = "inode/directory";

/// The line of the menu of files of the kind `kind` that `asked` names.
fn line_of(lines: &[Lines], kind: &str, asked: &With) -> Option<Opener> {
    let its = lines.iter().filter(|lines| lines.kind == kind);
    let mut apps = its.flat_map(|lines| &*lines.apps);
    apps.find(|line| With::of(&line.launcher) == *asked).cloned()
}

/// A file to be opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    /// How the program that asked names it.
    pub named: String,
    /// The file.
    pub file: tickets::File,
}

/// What the file at `place` is.
fn look(place: &str) -> io::Result<Look<'static>> {
    let (folder, name) = split(place).ok_or(io::ErrorKind::InvalidInput)?;
    let folder = reach(&System, folder)?;
    Look::at(file_types::system(), &open_file(&folder, name, false)?, name)
}

/// The media type of what `look` is.
fn type_of<'a>(look: &Look<'a>) -> &'a str {
    look.kind.map_or(ANYTHING, Kind::name)
}

/// Whether `opener` is what `asked` names.
fn is_with(opener: &Opener, asked: &With) -> bool {
    let is = With::of(&opener.launcher);
    is.app == asked.app && (asked.launcher.is_none() || is.launcher == asked.launcher)
}

/// Whether an app is confined: all but the system's own programs are.
fn is_confined(opener: &Opener) -> bool {
    opener.launcher.contains('/')
}

/// Where a link goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkGoes {
    /// To this app.
    To(Start),
    /// To one of several, or to one in place of another that is gone.
    ToOneOf(Which),
}

/// Where `link` goes that `found` says who opens, if anything does. An app of
/// terminals is one of several only where the person names it.
fn way_of(found: &launchers::openers::Openers, link: String, asked: Asker) -> Option<LinkGoes> {
    if let Some(opener) = found.first() {
        return Some(LinkGoes::To(Start {
            with: With::of(&opener.launcher),
            name: opener.name.clone(),
            terminal: opener.terminal,
            files: vec![link],
            asked: Some(asked),
        }));
    }
    let could = found.apps.iter().filter(|opener| !opener.terminal).take(WHICH_MAX);
    let apps: Vec<_> =
        could.map(|opener| (With::of(&opener.launcher), opener.name.clone())).collect();
    let kind = found.kind.clone();
    (!apps.is_empty()).then_some(LinkGoes::ToOneOf(Which { kind, link, apps, asked }))
}

/// The files that go to one app.
struct Goes {
    opener: Opener,
    files: Vec<(Entry, String)>,
    /// How the program that asked names them.
    named: Vec<String>,
}

impl Handing {
    /// The apps that open the file `name` that is `look`.
    fn openers_of(&self, look: &Look, name: &str) -> io::Result<launchers::openers::Openers> {
        let kind = look.opened_as();
        // The name says what a file is, and not that it is read as text.
        self.bundled.openers(kind, (kind == type_of(look)).then_some(name))
    }

    /// Where `link`, of `scheme`, goes for who asked for it: to the app that
    /// opens such links by itself, or to one of those that could, which the
    /// person is to say.
    ///
    /// # Errors
    ///
    /// [`Refused::NoApp`] when none opens them.
    pub fn link(&self, link: String, scheme: &str, asked: Asker) -> Result<LinkGoes, Refused> {
        // Whoever opens `https` opens `http`.
        let kind = if scheme == "http" { "https" } else { scheme };
        let found = self.bundled.openers(kind, None);
        let found = found.map_err(|error| Refused::Failed(why(&error)))?;
        way_of(&found, link, asked).ok_or(Refused::NoApp)
    }

    /// Which apps open the file at `place`.
    ///
    /// # Errors
    ///
    /// Why that cannot be said.
    pub fn openers(&self, place: &str) -> Result<Openers, Refused> {
        let failed = |error: &io::Error| Refused::Failed(why(error));
        let look = look(place).map_err(|e| failed(&e))?;
        let name = split(place).map_or("", |(_, name)| name);
        let found = self.openers_of(&look, name).map_err(|e| failed(&e))?;
        let goes_first = look.opening == Opening::App;
        let apps = found.apps.iter().enumerate().map(|(at, opener)| apps::Opener {
            with: With::of(&opener.launcher),
            name: opener.name.clone(),
            change: opener.change,
            terminal: opener.terminal,
            first: goes_first && at == 0 && opener.step.is_some(),
            confined: is_confined(opener),
        });
        let apps = apps.collect();
        // What acts is called what it is, and not a text.
        let own = look.kind.filter(|kind| kind.name() != look.opened_as());
        let (kind, words) = own.map_or_else(
            || (found.kind.clone(), found.words.clone()),
            |own| (own.name().to_owned(), own.words().to_owned()),
        );
        Ok(Openers { kind, words, apps })
    }

    /// Hands `files` to the apps that open them, or all to the app `asked`,
    /// if there is one, and says which apps to start. With `read_only` none
    /// may be changed. `by` is the app that asks for it, or that it is done
    /// for, if it is one.
    ///
    /// # Errors
    ///
    /// [`Refused::NoApp`] when `asked` is no app that opens files.
    pub fn open(
        &self,
        files: Vec<Named>,
        asked: Option<&With>,
        read_only: bool,
        by: Option<&AppKey>,
    ) -> Result<Opens, Refused> {
        let is_line = asked.is_some_and(|asked| asked.way.is_some());
        // The menu is the person's: no app has another do such a thing.
        if is_line && by.is_some() {
            return Err(Refused::NoApp);
        }
        let lines = is_line.then(|| self.bundled.file_lines()).transpose();
        let lines = lines.map_err(|error| Refused::Failed(why(&error)))?.unwrap_or_default();
        let other = asked.map(|asked| self.any_opener(asked, &lines)).transpose()?;
        let mut goes: BTreeMap<String, Goes> = BTreeMap::new();
        let mut opens = Opens::default();
        for Named { named, file } in files {
            match self.goes(file, asked.zip(other.as_ref()), &lines, read_only, by) {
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
            let with = With::of(&opener.launcher);
            let given = match key_of(&opener) {
                Some(key) if by == Some(&key) => self.hand_own(&key, None, files, true),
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
                asked: None,
            });
        }
        Ok(opens)
    }

    /// The app that `file` goes to, `asked` if there is one, and what it is
    /// handed. A line that an app adds to the menu of files is one of
    /// `lines`, and gets no file of a kind that it is not for.
    fn goes(
        &self,
        file: tickets::File,
        asked: Option<(&With, &Opener)>,
        lines: &[Lines],
        read_only: bool,
        by: Option<&AppKey>,
    ) -> Result<(Opener, (Entry, String)), NotOpenedWhy> {
        let failed = |refused| {
            NotOpenedWhy::Failed(match refused {
                Refused::Failed(why) => why,
                _ => Why::Denied,
            })
        };
        let entry = self.entry(file, Wants::Any).map_err(failed)?;
        let home = &self.common.home;
        let has_one = |folder: &str, line: &Opener| Holding::new(holds(line), home).has(folder);
        let opener = if entry.folder {
            let (asked, other) = asked.ok_or_else(|| NotOpenedWhy::NoApp(FOLDER.to_owned()))?;
            if asked.way.is_some() {
                // A line of the menu is for a folder only by what it holds.
                let line = line_of(lines, FOLDER, asked);
                let fits = line.filter(|line| has_one(&entry.place, line));
                fits.ok_or_else(|| NotOpenedWhy::NoApp(FOLDER.to_owned()))?
            } else {
                other.clone()
            }
        } else {
            let of = |error: io::Error| NotOpenedWhy::Failed(why(&error));
            let look = look(&entry.place).map_err(of)?;
            if asked.is_none() && look.opening != Opening::App {
                return Err(NotOpenedWhy::Acts(type_of(&look).to_owned()));
            }
            let openers = self.openers_of(&look, entry.name()).map_err(of)?;
            match asked {
                Some((asked, _)) if asked.way.is_some() => {
                    let line = line_of(lines, &openers.kind, asked);
                    let fits = line.filter(|line| {
                        let folder = split(&entry.place).map_or("/", |(folder, _)| folder);
                        holds(line).next().is_none() || has_one(folder, line)
                    });
                    fits.ok_or_else(|| NotOpenedWhy::NoApp(openers.kind.clone()))?
                }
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
        // An app gets no file by having it opened, nor the right to change
        // one: both are the person's to give. A copy is its own.
        let own = by.filter(|by| !entry.copy && With::of(&opener.launcher).app == by.id);
        let has = |by| self.common.hands.has(by, &entry.place, false);
        if !own.is_none_or(has) {
            return Err(NotOpenedWhy::Asks);
        }
        // Another app gets to change what the desktop goes by only from one
        // that may.
        let may_change = |by| {
            self.may_change(by, &entry.place) || own.is_none() && !self.is_guarded(&entry.place)
        };
        let may_change = entry.copy || by.is_none_or(may_change);
        let change = entry.change && opener.change && !read_only && may_change;
        let entry = self.with_related(Entry { change, ..entry }, &opener.related, by);
        Ok((opener, entry))
    }

    /// The app that `asked` names, whatever it opens, or the one of `lines`
    /// that it names.
    fn any_opener(&self, asked: &With, lines: &[Lines]) -> Result<Opener, Refused> {
        if asked.way.is_some() {
            let mut lines = lines.iter().flat_map(|kind| &*kind.apps);
            let line = lines.find(|line| With::of(&line.launcher) == *asked);
            return line.cloned().ok_or(Refused::NoApp);
        }
        let kinds = self.bundled.all_openers().map_err(|e| Refused::Failed(why(&e)))?;
        let mut rows = kinds.iter().flat_map(|kind| &*kind.apps);
        let first = rows.find(|opener| is_with(opener, asked)).ok_or(Refused::NoApp)?;
        // It is asked for a file of a kind it does not name: nothing goes
        // along, and it may change it if it changes any.
        let is_same = |opener: &Opener| opener.launcher == first.launcher && opener.change;
        let change = first.change || rows.any(is_same);
        Ok(Opener { change, step: None, related: Vec::new(), ..first.clone() })
    }

    // What goes along.

    /// `entry`, a file, with what an app that opens it says it cannot do
    /// without: files beside it, or the folder with the file in it.
    ///
    /// The person who opens a file is told so where they choose. An app that
    /// opens one, `by`, chooses nothing for them: along goes only what that
    /// app has, or it would get the folder of a file by opening the file with
    /// itself.
    fn with_related(
        &self,
        entry: Entry,
        related: &[String],
        by: Option<&AppKey>,
    ) -> (Entry, String) {
        let Some((folder, name)) = split(&entry.place).filter(|_| !entry.folder && !entry.copy)
        else {
            return (entry, String::new());
        };
        // A project has a folder of its own. One that lies among all else,
        // as in Downloads, comes alone.
        let home = &self.common.home;
        let is_own =
            |folder: &str| keeper(folder, home).is_none() && !self.common.is_hidden(&entry, folder);
        let may_go = |place: &str, change: bool| {
            by.is_none_or(|by| self.common.hands.has(by, place, change))
        };
        if related.iter().any(|related| related == RELATED_FOLDER)
            && is_own(folder)
            && may_go(folder, entry.change)
        {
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
        let along = along.filter(|along| along != name && may_go(&join(folder, along), false));
        let along = along.filter(is_file).collect();
        (Entry { along, ..entry }, String::new())
    }

    /// `entry`, which the person chose in a chooser of the app with this
    /// key, with what goes along with it.
    #[must_use]
    pub fn with_along(&self, key: &AppKey, entry: Entry) -> (Entry, String) {
        let related = || -> io::Result<Vec<String>> {
            let openers = self.openers_of(&look(&entry.place)?, entry.name())?;
            let own = openers.apps.iter().find(|opener| key_of(opener).as_ref() == Some(key));
            Ok(own.map_or_else(Vec::new, |opener| opener.related.clone()))
        };
        // An app that says nothing of the kind gets the file alone.
        let related = if entry.folder { Vec::new() } else { related().unwrap_or_default() };
        self.with_related(entry, &related, None)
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
    let id = With::of(&opener.launcher).app;
    is_confined(opener).then(|| AppKey { id, key: opener.key.clone().unwrap_or_default() })
}

#[cfg(test)]
mod tests {
    use launchers::openers::Step;

    use super::*;

    const LINK: &str = "http://example.org/";

    fn could(launcher: &str, terminal: bool, step: Option<Step>) -> Opener {
        Opener {
            launcher: launcher.into(),
            key: Some("RWQkey".into()),
            name: "Web".into(),
            change: false,
            terminal,
            step,
            related: Vec::new(),
        }
    }

    fn goes_of(apps: Vec<Opener>) -> Option<LinkGoes> {
        let kind = "https".to_owned();
        let found = launchers::openers::Openers { kind, words: String::new(), apps: apps.into() };
        way_of(&found, LINK.into(), Asker::default())
    }

    #[test]
    fn a_link_goes_to_the_app_that_has_it_and_else_the_person_is_asked() {
        let has = could("org.one/main", false, Some(Step::Person));
        let Some(LinkGoes::To(start)) = goes_of(vec![has, could("org.two/main", false, None)])
        else {
            panic!()
        };
        assert_eq!((start.with, start.files), (With::of("org.one/main"), vec![LINK.to_owned()]));
        // One that is left in place of another is asked about as well.
        for apps in 1..20 {
            let all = (0..apps).map(|n| could(&format!("org.a{n}/main"), false, None));
            let Some(LinkGoes::ToOneOf(which)) = goes_of(all.collect()) else { panic!() };
            assert_eq!((which.kind.as_str(), which.link.as_str()), ("https", LINK));
            assert_eq!(which.apps.len(), apps.min(WHICH_MAX));
            assert_eq!(which.apps[0].0, With::of("org.a0/main"));
        }
        assert_eq!(goes_of(vec![could("org.text/main", true, None)]), None);
        assert_eq!(goes_of(Vec::new()), None);
    }
}
