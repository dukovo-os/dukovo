// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which app opens a kind of files or links (ADR 0760): what the apps of an
//! account open, what people chose, and the order in which the two are
//! asked.
//!
//! Nothing here reads a manifest, a registry or a file. bundled(8) gives
//! the apps, the first installed first, and keeps each person's
//! [`Choices`]. A file goes by its kind in the system's list (types(5)), or
//! by one that an app brings where the list knows neither the kind nor the
//! name's ending.
//!
//! **Links are nobody's by being there first.** Files go to the first
//! installed app that opens their kind. Links go to what the person or an
//! administrator chose, or to a program of the image; where neither is, only
//! to a bundle that alone opens them and stands in for none that was chosen.
//! Else no app has them by itself, and the desktop asks the person.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use file_types::{ANYTHING, Kind, Kinds};
use launchers::openers::{APP, At, HOLDS, Opener, Openers, Step, check_kind};
use manifest::bundle::adds::FileAction;
use manifest::bundle::launchers::NAME_MAX;
use manifest::bundle::opens::{Opens, OwnType, Role};
use manifest::bundle::settings::value::translations_for;
use manifest::bundle::ways::of_file_action;
use manifest::bundle::{FromFolder, Language, Manifest, Map, Translation};

use super::minisign::PublicKey;
use super::registry::base_id;

/// The most choices kept for one person.
pub const CHOICES_MAX: usize = 4096;

/// The most lines that apps add to the menu of one file.
const FILE_LINES_MAX: usize = 32;

/// What stands for a kind in the line of an app that asked to be chosen.
const ASKED: &str = "-";

/// The scheme of web links, which stands for `http` as well.
const WEB: &str = "https";

/// What an app does with the files of a kind.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Handles {
    change: bool,
    related: Vec<String>,
}

/// An app and what it opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    /// Its launcher: `BUNDLE/LAUNCHER`, and a bare word for a program of
    /// the system's.
    pub launcher: String,
    /// What people call it.
    pub name: String,
    /// The key that signed it, which a program of the system's has not.
    pub key: Option<PublicKey>,
    terminal: bool,
    /// Whether it runs from a folder of a person's: they open files with it
    /// to try it, and it opens nothing by itself.
    from_folder: bool,
    /// By the type, the group of types, or the scheme.
    opens: BTreeMap<String, Handles>,
}

impl App {
    /// The app `launcher`, called `name`, which opens what `opens` says. The
    /// list `kinds` gives each type its one name. A kind that no app opens
    /// is passed over.
    pub fn new<'a>(
        (launcher, name, terminal): (String, String, bool),
        key: Option<PublicKey>,
        opens: impl IntoIterator<Item = &'a Opens>,
        kinds: &Kinds,
    ) -> App {
        let mut all = BTreeMap::new();
        for item in opens {
            let related = item.related.iter().map(|related| related.0.clone()).collect();
            let handles = Handles { change: item.role == Some(Role::Edit), related };
            let types = item.types.iter().filter_map(|name| match kinds.by_type(&name.0) {
                Some(kind) => kind.has_apps().then(|| kind.name()),
                None => Some(name.0.as_str()),
            });
            for kind in types.chain(item.schemes.iter().map(|scheme| one_scheme(&scheme.0))) {
                all.entry(kind.to_owned()).or_insert_with(|| handles.clone());
            }
        }
        App { launcher, name, key, terminal, from_folder: false, opens: all }
    }

    /// The first of `types` that it opens.
    fn handles(&self, types: &[Cow<'_, str>]) -> Option<&Handles> {
        types.iter().find_map(|kind| self.opens.get(&**kind))
    }

    fn opener(&self, handles: &Handles, step: Option<Step>) -> Opener {
        Opener {
            launcher: self.launcher.clone(),
            key: self.key.as_ref().map(PublicKey::encoded),
            name: self.name.clone(),
            change: handles.change,
            terminal: self.terminal,
            step,
            related: handles.related.clone(),
        }
    }
}

/// `https` for `http`: whoever opens one opens the other.
fn one_scheme(scheme: &str) -> &str {
    if scheme == "http" { WEB } else { scheme }
}

/// A line that an app adds to the menu of files (ADR 1291).
#[derive(Clone, Debug, PartialEq, Eq)]
struct FileLine {
    /// The launcher that it starts.
    app: App,
    /// The way that it starts it.
    way: String,
    /// Its words in English, and in the languages that the app has them in.
    name: String,
    said: Map<Language, Translation>,
    /// The types and the groups of types of the files that have it.
    types: BTreeSet<String>,
    /// The names of entries one of which a folder must hold for it.
    folders: Vec<String>,
}

impl FileLine {
    fn is_for(&self, types: &[Cow<'_, str>]) -> bool {
        types.iter().any(|kind| self.types.contains(&**kind))
    }

    /// Its words for a person who reads `languages`, the one they like best
    /// first.
    fn said_in(&self, languages: &[&str]) -> &str {
        let words = translations_for(&self.said, languages);
        let its = words.iter().find_map(|its| its.name.as_ref());
        its.map_or(&self.name, |line| &line.0)
    }
}

/// `lines` as the menu of files of `types` has them, at most
/// [`FILE_LINES_MAX`]: by their apps' names, which each has beside it, so that
/// no line passes for one of the system's or of another app.
fn called(mut lines: Vec<&FileLine>, types: &[Cow<'_, str>], languages: &[&str]) -> Vec<Opener> {
    lines.sort_by_cached_key(|line| (line.app.name.to_lowercase(), line.app.launcher.clone()));
    lines.truncate(FILE_LINES_MAX);
    let related = |line: &FileLine| {
        let folders = line.folders.iter().map(|name| format!("{HOLDS}{name}"));
        // What has no name goes by its launcher, as nothing else tells it.
        let app = [&line.app.name, &line.app.launcher].into_iter().find(|name| !name.is_empty());
        folders.chain(app.map(|app| format!("{APP}{app}"))).collect()
    };
    let opener = |line: &&FileLine| Opener {
        launcher: format!("{}{}", line.app.launcher, line.way),
        name: line.said_in(languages).to_owned(),
        // It may change the file if its app opens such files to do so.
        change: line.app.handles(types).is_some_and(|handles| handles.change),
        related: related(line),
        ..line.app.opener(&Handles { change: false, related: Vec::new() }, None)
    };
    lines.iter().map(opener).collect()
}

/// What a bundle's manifest declares of what it opens.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Declared {
    apps: Vec<App>,
    lines: Vec<FileLine>,
    types: Vec<OwnType>,
}

impl Declared {
    /// What `manifest`, that of the bundle `id` signed by `key`, declares.
    pub fn of(id: &str, key: PublicKey, manifest: &Manifest, kinds: &Kinds) -> Declared {
        let opens = manifest.opens();
        let app = |launcher: manifest::bundle::launchers::Launcher| {
            let name = launcher.name.map_or_else(String::new, |name| name.0);
            let its = opens.iter().filter(|item| item.launcher.as_ref() == Some(&launcher.id));
            let called = (format!("{id}/{}", launcher.id), name, launcher.terminal);
            App::new(called, Some(key), its, kinds)
        };
        let launchers = manifest.launchers();
        let apps: Vec<App> = launchers.iter().cloned().map(app).collect();
        let actions = manifest.entries.iter().flat_map(|entries| &entries.file_actions);
        let line = |action: &FileAction| {
            let its = action.launcher.as_ref().or_else(|| launchers.first().map(|l| &l.id))?;
            let at = launchers.iter().position(|launcher| launcher.id == *its)?;
            let types = action.types.iter().filter_map(|name| match kinds.by_type(&name.0) {
                Some(kind) => kind.has_apps().then(|| kind.name().to_owned()),
                None => Some(name.0.clone()),
            });
            // Of an app's texts only this one is kept.
            let entry = format!("file_actions.{}", action.id);
            let said = manifest.translations.iter().filter_map(|(language, its)| {
                let name = Some(its.entries.get(entry.as_str())?.clone());
                Some((language.clone(), Translation { name, ..Translation::default() }))
            });
            Some(FileLine {
                said: Map(said.collect()),
                app: apps[at].clone(),
                way: of_file_action(&action.id.0),
                name: action.name.0.clone(),
                types: types.collect(),
                folders: action.folders.clone(),
            })
        };
        let lines = actions.filter_map(line).collect();
        let types = manifest.entries.as_ref().map_or_else(Vec::new, |e| e.types.clone());
        Declared { lines, types, apps: apps.into_iter().filter(|a| !a.opens.is_empty()).collect() }
    }

    /// The same of an app that runs from a folder, whose name says so.
    #[must_use]
    pub fn runs_from_folder(mut self) -> Declared {
        for app in &mut self.apps {
            let id = app.launcher.split_once('/').map_or("", |(id, _)| id);
            // On a test machine one may run under the ID of its release.
            let mark = FromFolder::of(id).unwrap_or(FromFolder::Build).mark();
            let name: String = app.name.chars().take(NAME_MAX - mark.len()).collect();
            app.name = name + mark;
            app.from_folder = true;
        }
        self
    }

    /// Whether it opens nothing, adds no line to the menu of files and brings
    /// no types.
    pub fn is_empty(&self) -> bool {
        self.apps.is_empty() && self.lines.is_empty() && self.types.is_empty()
    }
}

/// What is wrong with what `manifest` opens and brings beside the system's
/// list `kinds`, and what may be: bundled passes over the first, so that an
/// app that breaks a rule of a later list still runs.
pub fn flaws(manifest: &Manifest, kinds: &Kinds) -> (Vec<String>, Vec<String>) {
    let (mut wrong, mut odd) = (Vec::new(), Vec::new());
    let types = manifest.entries.as_ref().map_or(&[][..], |entries| &entries.types);
    let names = |own: &'_ OwnType| -> Vec<String> {
        std::iter::once(&own.name).chain(&own.also).map(|name| name.0.clone()).collect()
    };
    for own in types {
        for name in names(own) {
            if let Some(kind) = kinds.by_type(&name) {
                let words = kind.words();
                wrong.push(format!(
                    "entries.types: the system has {name} ({words}), and an app brings only \
                     types it has not: leave it out, and name {} in entries.opens",
                    kind.name()
                ));
            }
        }
        for ending in &own.endings {
            if let Some(kind) = kinds.by_ending(&ending.0) {
                wrong.push(format!(
                    "entries.types: {} cannot have the ending .{}, which the system has for {} \
                     ({})",
                    own.name.0,
                    ending.0,
                    kind.name(),
                    kind.words()
                ));
            }
        }
    }
    let brought: BTreeSet<String> = types.iter().flat_map(names).collect();
    let opened = manifest.opens();
    let opened: BTreeSet<&str> =
        opened.iter().flat_map(|item| &item.types).map(|name| name.0.as_str()).collect();
    for name in opened {
        match kinds.by_type(name) {
            Some(kind) if !kind.has_apps() => wrong.push(format!(
                "entries.opens: no app opens {name} ({}), which runs, installs or starts something",
                kind.words()
            )),
            None if name != ANYTHING && !name.ends_with("/*") && !brought.contains(name) => odd
                .push(format!(
                    "entries.opens: {name} is no type the system knows, so no file is found to be \
                 one: see types(5) for its name, or bring it in entries.types"
                )),
            _ => {}
        }
    }
    (wrong, odd)
}

/// A type that an app brings, with the endings that are its own.
struct Brought<'a> {
    own: &'a OwnType,
    endings: Vec<&'a str>,
}

/// A kind that was asked about.
struct Asked<'a> {
    name: String,
    words: String,
    /// What opens one of these opens it, in this order. None for what no
    /// app opens.
    types: Vec<Cow<'a, str>>,
}

/// A kind that an app is to open by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToOpen<'a> {
    /// The kind's one name.
    pub kind: String,
    /// What a person calls it.
    pub words: String,
    /// The app.
    pub app: &'a App,
    /// What the app is called that the person chose for it before, if that
    /// is another one.
    pub in_place_of: Option<String>,
}

/// The apps of an account, and the kinds there are for it.
pub struct Apps<'a> {
    kinds: &'a Kinds,
    apps: Vec<&'a App>,
    lines: Vec<&'a FileLine>,
    brought: Vec<Brought<'a>>,
}

impl<'a> Apps<'a> {
    /// The programs of the system's, `system`, and the apps of `bundles`,
    /// the first installed first and those that run from folders last.
    ///
    /// No app can bring a type that the list has, nor take an ending from
    /// it, and what two apps bring is of the one installed first.
    pub fn new(kinds: &'a Kinds, system: &'a [App], bundles: &'a [impl AsRef<Declared>]) -> Self {
        let (mut names, mut endings) = (BTreeSet::new(), BTreeSet::new());
        let mut brought = Vec::new();
        for own in bundles.iter().flat_map(|bundle| &bundle.as_ref().types) {
            let its = || std::iter::once(&own.name).chain(&own.also).map(|name| name.0.as_str());
            if its().any(|name| kinds.by_type(name).is_some() || names.contains(name)) {
                continue;
            }
            names.extend(its());
            let free =
                |ending: &&'a str| kinds.by_ending(ending).is_none() && endings.insert(*ending);
            let endings = own.endings.iter().map(|ending| ending.0.as_str()).filter(free);
            brought.push(Brought { own, endings: endings.collect() });
        }
        let apps = system.iter().chain(bundles.iter().flat_map(|bundle| &bundle.as_ref().apps));
        let lines = bundles.iter().flat_map(|bundle| &bundle.as_ref().lines).collect();
        Apps { kinds, apps: apps.collect(), lines, brought }
    }

    /// Every kind of files that some app has a line of the menu of files for
    /// (ADR 1291), with those lines: the apps by their names, and what one
    /// adds in its own order. They are called as a person who reads
    /// `languages` has them.
    pub fn file_lines(&self, languages: &[&str]) -> Vec<Openers> {
        let named: BTreeSet<&str> =
            self.lines.iter().flat_map(|line| &line.types).map(String::as_str).collect();
        let folders = self.folder_lines(languages);
        if named.is_empty() {
            return folders.into_iter().collect();
        }
        // Most kinds are of a few groups, which have the same lines.
        let mut known: HashMap<Vec<Cow<'_, str>>, Arc<[Opener]>> = HashMap::new();
        let brought = self.brought.iter().map(|brought| brought.own.name.0.as_str());
        let kinds = self.kinds.iter().map(|kind| self.listed(kind));
        kinds
            .chain(brought.filter_map(|kind| self.asked(kind, None).ok()))
            .filter(|asked| asked.types.iter().any(|kind| named.contains(&**kind)))
            .map(|asked| {
                let lines = known.entry(asked.types);
                let lines =
                    lines.or_insert_with_key(|types| self.lines_for(types, languages).into());
                Openers { kind: asked.name, words: asked.words, apps: Arc::clone(lines) }
            })
            .chain(folders)
            .collect()
    }

    /// The lines for folders that hold a certain entry, if there are any.
    fn folder_lines(&self, languages: &[&str]) -> Option<Openers> {
        let lines = self.lines.iter().copied().filter(|line| !line.folders.is_empty());
        let apps = called(lines.collect(), &[], languages);
        (!apps.is_empty()).then(|| Openers {
            kind: "inode/directory".to_owned(),
            words: "Folder".to_owned(),
            apps: apps.into(),
        })
    }

    /// The lines for a file that is of all of `types`, at most
    /// [`FILE_LINES_MAX`].
    fn lines_for(&self, types: &[Cow<'_, str>], languages: &[&str]) -> Vec<Opener> {
        let lines = self.lines.iter().copied().filter(|line| line.is_for(types));
        called(lines.collect(), types, languages)
    }

    /// The type an app brings under this name.
    fn brought(&self, name: &str) -> Option<&'a OwnType> {
        let is = |own: &OwnType| own.name.0 == name || own.also.iter().any(|also| also.0 == name);
        self.brought.iter().map(|brought| brought.own).find(|own| is(own))
    }

    /// The type an app brings that the file name `name` tells, by its
    /// longest ending. The list's word goes first.
    fn brought_by_name(&self, name: &str) -> Option<&'a OwnType> {
        if self.kinds.by_name(name).is_some() {
            return None;
        }
        let name = name.to_ascii_lowercase();
        let mut endings = name.match_indices('.').filter(|(at, _)| *at > 0);
        endings.find_map(|(at, _)| {
            let ending = &name[at + 1..];
            let has = |brought: &&Brought<'a>| brought.endings.contains(&ending);
            self.brought.iter().find(has).map(|brought| brought.own)
        })
    }

    /// A kind of the system's list.
    fn listed(&self, kind: &'static Kind) -> Asked<'a> {
        let types = if kind.has_apps() { self.kinds.opened_as(kind.name()) } else { Vec::new() };
        Asked { name: kind.name().into(), words: kind.words().into(), types }
    }

    /// The kind `kind`, or the one an app brings that `name`, the file's,
    /// tells.
    fn asked(&self, kind: &str, name: Option<&str>) -> Result<Asked<'a>, String> {
        check_kind(kind)?;
        if !kind.contains('/') {
            let scheme = one_scheme(kind).to_owned();
            let types = vec![Cow::Owned(scheme.clone())];
            return Ok(Asked { types, name: scheme, words: String::new() });
        }
        let listed = self.kinds.by_type(kind);
        if let Some(kind) = listed.filter(|kind| !kind.has_apps()) {
            return Ok(self.listed(kind));
        }
        let named = name.and_then(|name| self.brought_by_name(name));
        let own = named.or_else(|| self.brought(kind).filter(|_| listed.is_none()));
        let Some(own) = own else {
            if kind == ANYTHING {
                let types = vec![Cow::Borrowed(ANYTHING)];
                return Ok(Asked { name: ANYTHING.into(), words: String::new(), types });
            }
            let kind = listed.ok_or_else(|| format!("there is no kind of files {kind}"))?;
            return Ok(self.listed(kind));
        };
        // What the app says that its type is a kind of, or what the file's
        // first bytes told of it.
        let parent = |name: &str| {
            let of = self.brought(name)?.parent.as_ref().map(|parent| parent.0.as_str());
            of.or_else(|| listed.filter(|_| name == own.name.0).map(Kind::name))
        };
        let types = self.kinds.opened_as_brought(&own.name.0, parent);
        Ok(Asked { name: own.name.0.clone(), words: own.words.0.clone(), types })
    }

    /// The apps that open `kind` at `at`, a file called `name` if that is
    /// known: by `mine`, what the person chose, and `everyones`, what an
    /// administrator chose.
    ///
    /// # Errors
    ///
    /// When there is no such kind.
    pub fn openers(
        &self,
        (kind, name): (&str, Option<&str>),
        at: At,
        mine: &Choices,
        everyones: &Choices,
    ) -> Result<Openers, String> {
        Ok(self.of(self.asked(kind, name)?, at, mine, everyones))
    }

    fn of(&self, asked: Asked<'_>, at: At, mine: &Choices, everyones: &Choices) -> Openers {
        let Asked { name: kind, words, types } = asked;
        Openers { kind, words, apps: self.opening(&types, at, mine, everyones).into() }
    }

    /// The apps that open one of `types`, whoever opens the first of them
    /// first. Those that run from folders come last, and none of them opens
    /// a kind by itself, whatever was chosen: another build may be there the
    /// next time.
    fn opening(
        &self,
        types: &[Cow<'_, str>],
        at: At,
        mine: &Choices,
        everyones: &Choices,
    ) -> Vec<Opener> {
        // A console without a desktop shows the apps of terminals alone.
        let shown = |app: &&&App| at == At::Desktop || app.terminal;
        let shown: Vec<&App> = self.apps.iter().filter(shown).copied().collect();
        let (tried, installed): (Vec<&App>, Vec<&App>) =
            shown.into_iter().partition(|app| app.from_folder);
        let first = types.iter().enumerate().find_map(|(place, kind)| {
            let chosen = |choices: &Choices, step| {
                let choice = choices.chosen.get(&**kind)?;
                let app = installed.iter().copied().find(|app| choice.is_of(app))?;
                Some((app, app.handles(&types[place..])?, step))
            };
            let declares = |systems: bool, step| {
                let by_itself = |app: &&App| {
                    app.key.is_none() == systems && (at == At::Console || !app.terminal)
                };
                let apps = installed.iter().copied().filter(by_itself);
                let mut apps = apps.filter_map(|app| Some((app, app.opens.get(&**kind)?, step)));
                // Of the system's own, the editor of a kind goes before what
                // only shows it. Of bundles, no later one takes a kind over.
                let first = apps.next()?;
                let edits = |(_, handles, _): &(&App, &Handles, Step)| handles.change;
                if !systems || edits(&first) {
                    return Some(first);
                }
                Some(apps.find(edits).unwrap_or(first))
            };
            // Whoever is given a link learns where the person goes, so no
            // bundle has them by being there first: only the one that opens
            // them, where nothing was chosen before.
            let is_settled = || {
                if kind.contains('/') {
                    return true;
                }
                let was_chosen = |choices: &Choices| choices.chosen.contains_key(&**kind);
                let opens = |app: &&&App| {
                    app.key.is_some()
                        && (at == At::Console || !app.terminal)
                        && app.opens.contains_key(&**kind)
                };
                !was_chosen(mine)
                    && !was_chosen(everyones)
                    && installed.iter().filter(opens).count() == 1
            };
            chosen(mine, Step::Person)
                .or_else(|| chosen(everyones, Step::Everyone))
                .or_else(|| declares(true, Step::System))
                .or_else(|| declares(false, Step::First).filter(|_| is_settled()))
        });
        let mut apps: Vec<Opener> = Vec::new();
        if let Some((app, handles, step)) = first {
            apps.push(app.opener(handles, Some(step)));
        }
        for these in [&installed, &tried] {
            for (kind, app) in
                types.iter().flat_map(|kind| these.iter().map(move |app| (kind, app)))
            {
                if let Some(handles) = app.opens.get(&**kind)
                    && !apps.iter().any(|before| before.launcher == app.launcher)
                {
                    apps.push(app.opener(handles, None));
                }
            }
        }
        apps
    }

    /// Every kind that some app names, by itself, by its group or by what
    /// it is a kind of, with the apps that open it: the list's in its order,
    /// then those that apps bring, then links.
    pub fn all(&self, at: At, mine: &Choices, everyones: &Choices) -> Vec<Openers> {
        let named: BTreeSet<&str> =
            self.apps.iter().flat_map(|app| app.opens.keys()).map(String::as_str).collect();
        // Whoever opens anything opens each kind, and names none of them.
        let is_named = |asked: &Asked<'_>| {
            asked
                .types
                .iter()
                .any(|kind| named.contains(&**kind) && (kind != ANYTHING || asked.name == ANYTHING))
        };
        // A type that no app names and no choice is for changes nothing. So
        // nearly all kinds of text are opened as text is, which is worked
        // out once.
        let counts = |kind: &Cow<'_, str>| {
            let is_chosen = |choices: &Choices| choices.chosen.contains_key(&**kind);
            named.contains(&**kind) || is_chosen(mine) || is_chosen(everyones)
        };
        let mut known: HashMap<Vec<Cow<'_, str>>, Arc<[Opener]>> = HashMap::new();
        let mut opening = |mut types: Vec<Cow<'a, str>>| {
            types.retain(counts);
            let apps = known.entry(types);
            let apps =
                apps.or_insert_with_key(|types| self.opening(types, at, mine, everyones).into());
            Arc::clone(apps)
        };
        let brought = self.brought.iter().map(|brought| brought.own.name.0.as_str());
        let schemes = named.iter().copied().filter(|name| !name.contains('/'));
        let others = brought.chain([ANYTHING]).chain(schemes);
        self.kinds
            .iter()
            .map(|kind| self.listed(kind))
            .chain(others.filter_map(|kind| self.asked(kind, None).ok()))
            .filter(is_named)
            .map(|asked| Openers {
                apps: opening(asked.types),
                kind: asked.name,
                words: asked.words,
            })
            .filter(|kind| !kind.apps.is_empty())
            .collect()
    }

    /// The one name of `kind`, and what a person calls it.
    ///
    /// # Errors
    ///
    /// When there is no such kind.
    pub fn named(&self, kind: &str) -> Result<(String, String), String> {
        self.asked(kind, None).map(|asked| {
            let words = shown_words(&asked.name, asked.words);
            (asked.name, words)
        })
    }

    /// The app `launcher`, to be chosen for `kind`.
    ///
    /// # Errors
    ///
    /// When there is no such kind or app, when the app does not open it, and
    /// when it runs from a folder.
    pub fn choice(
        &self,
        (kind, launcher): (&str, &str),
        mine: &Choices,
        everyones: &Choices,
    ) -> Result<ToOpen<'a>, String> {
        let asked = self.asked(kind, None)?;
        let words = shown_words(&asked.name, asked.words.clone());
        let app = self.apps.iter().find(|app| app.launcher == launcher);
        let app = app.ok_or_else(|| format!("{launcher} is no app here that opens files"))?;
        if app.handles(&asked.types).is_none() {
            return Err(format!("{} does not say that it opens {words}", app.name));
        }
        if app.from_folder {
            return Err(format!(
                "{} runs from a folder, and only an installed app opens files by itself: \
                 open one with it by `open --with`",
                app.name
            ));
        }
        let kind = asked.name.clone();
        let before = self.of(asked, At::Desktop, mine, everyones);
        let in_place_of = chosen_first(&before).filter(|before| before.launcher != launcher);
        Ok(ToOpen { kind, words, app, in_place_of: in_place_of.map(|app| app.name.clone()) })
    }

    /// What the apps of the bundle `id` signed by `key` open and do not open
    /// by themselves yet. A group stands for each kind of the list in it.
    ///
    /// Links come first, since most of what a person opens is on the web,
    /// and then what they chose another app for. One that runs from a folder
    /// has none, as it cannot be chosen.
    pub fn wishes(
        &self,
        (id, key): (&str, &PublicKey),
        mine: &Choices,
        everyones: &Choices,
    ) -> Vec<ToOpen<'a>> {
        let bundle = |app: &&&'a App| app.is_of(id, key) && !app.from_folder;
        let mut wishes: Vec<ToOpen<'a>> = Vec::new();
        for app in self.apps.iter().filter(bundle) {
            for kind in app.opens.keys() {
                let group = kind.strip_suffix('*');
                let each: Vec<&str> = match group {
                    Some(group) => {
                        let of_group = |kind: &&Kind| kind.name().starts_with(group);
                        self.kinds.iter().filter(of_group).map(Kind::name).collect()
                    }
                    None => vec![kind],
                };
                for kind in each {
                    let Ok(asked) = self.asked(kind, None) else { continue };
                    let kind = asked.name.clone();
                    let words = shown_words(&kind, asked.words.clone());
                    let opens = self.of(asked, At::Desktop, mine, everyones);
                    let has = opens.first().is_some_and(|first| {
                        first.launcher.split_once('/').is_some_and(|(bundle, _)| bundle == id)
                    });
                    if !has && !wishes.iter().any(|before| before.kind == kind) {
                        let in_place_of = chosen_first(&opens).map(|app| app.name.clone());
                        wishes.push(ToOpen { kind, words, app, in_place_of });
                    }
                }
            }
        }
        wishes.sort_by_key(|wish| (wish.kind.contains('/'), wish.in_place_of.is_none()));
        wishes
    }
}

/// The app of `openers` that opens the kind because the person chose it.
fn chosen_first(openers: &Openers) -> Option<&Opener> {
    openers.first().filter(|opener| opener.step == Some(Step::Person))
}

impl App {
    /// Whether it is of the bundle `id` that `key` signed.
    fn is_of(&self, id: &str, key: &PublicKey) -> bool {
        self.key.as_ref() == Some(key)
            && self.launcher.split_once('/').is_some_and(|(bundle, _)| bundle == id)
    }
}

/// What a person calls the kind `name`: `words`, and for links what they
/// are for.
fn shown_words(name: &str, words: String) -> String {
    match name {
        ANYTHING => "files of a kind that nobody knows".into(),
        WEB => "web links".into(),
        "mailto" => "mail links".into(),
        _ if words.is_empty() => format!("{name}: links"),
        _ => words,
    }
}

/// An app that was chosen for a kind.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Choice {
    launcher: String,
    /// The key of its publisher, which a program of the system's has not.
    /// An app of another key is not the one that was chosen.
    key: Option<PublicKey>,
    since: u64,
}

impl Choice {
    fn is_of(&self, app: &App) -> bool {
        self.launcher == app.launcher && self.key == app.key
    }

    /// The bundle whose app it is.
    fn bundle(&self) -> Option<&str> {
        self.launcher.split_once('/').map(|(bundle, _)| bundle)
    }
}

/// What one person, or an administrator for everyone, chose to open each
/// kind, and which apps have asked to be chosen.
///
/// A choice stays when its app is removed, and counts again once the same
/// publisher's app is there again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choices {
    chosen: BTreeMap<String, Choice>,
    /// The bundles that asked, each with its key and when. One asks once,
    /// whatever the person said.
    asked: BTreeMap<String, (PublicKey, u64)>,
}

impl Choices {
    /// Reads the text of a file of choices: a line `KIND LAUNCHER KEY SINCE`
    /// for each, tab-separated, `-` for the key of a program of the
    /// system's, and a line `- ID KEY SINCE` for each app that asked.
    ///
    /// # Errors
    ///
    /// When a line is not such a line, saying which.
    pub fn read(text: &str) -> Result<Choices, String> {
        let mut choices = Choices::default();
        for (n, line) in text.lines().enumerate() {
            choices.read_line(line).map_err(|why| format!("line {}: {why}", n + 1))?;
        }
        Ok(choices)
    }

    fn read_line(&mut self, line: &str) -> Result<(), String> {
        let fields: Vec<&str> = line.split('\t').collect();
        let [kind, app, key, since] = fields[..] else { return Err("not four fields".into()) };
        let since = since.parse().map_err(|_| "not a time".to_string())?;
        let twice = if kind == ASKED {
            manifest::bundle::check_full_id(app)?;
            self.asked.insert(app.into(), (PublicKey::decode(key)?, since)).is_some()
        } else {
            check_kind(kind)?;
            launchers::check_id(app)?;
            let key = if key == "-" { None } else { Some(PublicKey::decode(key)?) };
            if key.is_none() == app.contains('/') {
                return Err("a bundle's app has a key, and no other".into());
            }
            let choice = Choice { launcher: app.into(), key, since };
            self.chosen.insert(kind.into(), choice).is_some()
        };
        if twice { Err(format!("{app} or {kind} is there twice")) } else { Ok(()) }
    }

    /// The text of the file.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for (kind, Choice { launcher, key, since }) in &self.chosen {
            let key = key.as_ref().map_or_else(|| "-".into(), PublicKey::encoded);
            text += &format!("{kind}\t{launcher}\t{key}\t{since}\n");
        }
        for (id, (key, since)) in &self.asked {
            text += &format!("{ASKED}\t{id}\t{}\t{since}\n", key.encoded());
        }
        text
    }

    /// Whether nothing was chosen and nobody asked.
    pub fn is_empty(&self) -> bool {
        self.chosen.is_empty() && self.asked.is_empty()
    }

    /// Has `app` open `kind`, its one name, from `since`.
    ///
    /// # Errors
    ///
    /// When there are [`CHOICES_MAX`] already.
    pub fn choose(&mut self, kind: &str, app: &App, since: u64) -> Result<(), String> {
        if self.chosen.len() >= CHOICES_MAX && !self.chosen.contains_key(kind) {
            return Err(format!("{CHOICES_MAX} choices are kept already"));
        }
        let choice = Choice { launcher: app.launcher.clone(), key: app.key, since };
        self.chosen.insert(kind.into(), choice);
        Ok(())
    }

    /// Takes back what was chosen for `kind`: the launcher of the app that
    /// was, if one was.
    pub fn take_back(&mut self, kind: &str) -> Option<String> {
        self.chosen.remove(kind).map(|choice| choice.launcher)
    }

    /// Whether the app `id` signed by `key` asked before.
    pub fn has_asked(&self, id: &str, key: &PublicKey) -> bool {
        self.asked.get(id).is_some_and(|(asked, _)| asked == key)
    }

    /// Notes that the app `id` signed by `key` asked at `since`.
    ///
    /// # Errors
    ///
    /// When [`CHOICES_MAX`] did.
    pub fn note_asked(&mut self, id: &str, key: PublicKey, since: u64) -> Result<(), String> {
        if self.asked.len() >= CHOICES_MAX && !self.asked.contains_key(id) {
            return Err(format!("{CHOICES_MAX} apps have asked already"));
        }
        self.asked.insert(id.into(), (key, since));
        Ok(())
    }

    /// Takes back that the app `id` asked, for it to ask another time.
    pub fn take_back_asked(&mut self, id: &str) {
        self.asked.remove(id);
    }

    /// Forgets all that is of the app `id`; whether there was anything.
    pub fn forget(&mut self, id: &str) -> bool {
        self.keep(|bundle, _| bundle != id)
    }

    /// Forgets all that is of the app `id`, any line of it, signed by `key`,
    /// an ID that a catalog took from that key (ADR 0592); whether there was
    /// anything.
    pub fn forget_key(&mut self, id: &str, key: &PublicKey) -> bool {
        self.keep(|bundle, of| base_id(bundle) != base_id(id) || of != key)
    }

    /// Keeps the choices and what was asked of the bundles that `keep` says,
    /// by ID and key; whether any went.
    fn keep(&mut self, keep: impl Fn(&str, &PublicKey) -> bool) -> bool {
        let before = (self.chosen.len(), self.asked.len());
        self.chosen.retain(|_, choice| match (choice.bundle(), &choice.key) {
            (Some(bundle), Some(key)) => keep(bundle, key),
            _ => true,
        });
        self.asked.retain(|id, (key, _)| keep(id, key));
        before != (self.chosen.len(), self.asked.len())
    }

    /// Moves what is of the app `id`, any line of it, signed by `from`, to
    /// `to`, the key its publisher moved it to (ADR 0592); whether there was
    /// anything.
    pub fn move_key(&mut self, id: &str, from: &PublicKey, to: &PublicKey) -> bool {
        let mut moved = false;
        for choice in self.chosen.values_mut() {
            if choice.bundle().is_some_and(|bundle| base_id(bundle) == base_id(id))
                && choice.key.as_ref() == Some(from)
            {
                choice.key = Some(*to);
                moved = true;
            }
        }
        for (asked, (key, _)) in &mut self.asked {
            if base_id(asked) == base_id(id) && key == from {
                *key = *to;
                moved = true;
            }
        }
        moved
    }

    /// Gives what is of the app `from` to the app `to`, the line that takes
    /// its place (ADR 0917); whether there was anything.
    pub fn move_app(&mut self, from: &str, to: &str) -> bool {
        let mut moved = false;
        for choice in self.chosen.values_mut() {
            if let Some((bundle, launcher)) = choice.launcher.split_once('/')
                && bundle == from
            {
                choice.launcher = format!("{to}/{launcher}");
                moved = true;
            }
        }
        if let Some(asked) = self.asked.remove(from) {
            self.asked.entry(to.into()).or_insert(asked);
            moved = true;
        }
        moved
    }
}

#[cfg(test)]
mod tests;
