// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which apps open the files of a folder, for the menus, and the command
//! that starts one with files (ADR 0760).
//!
//! [`Table`] has the apps of every kind, so that a menu has them the moment
//! it opens. It goes by the names of the files alone, as the rows do: what a
//! file is by what is in it is docd's to say, which opens it
//! ([`Docd::open`](crate::work::Docd::open)).

use std::borrow::Cow;
use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use file_types::system;
use file_work::apps::Start;
use file_work::links::{ACTIVATION_TOKEN, SENT_BY};
use launchers::Launcher;
use launchers::openers::{Opener, Openers, ask};

use crate::kinds::Kind;

/// The launcher of Atlas's preview, the system's own app for pictures, texts
/// and archives until the person chooses another.
pub const PREVIEW: &str = "preview";

/// The command that runs an app's programs, bundle(1).
const BUNDLE: &str = "/system/commands/bundle";
/// The terminal, for a program without a window of its own.
const TERMINAL: &str = "/system/commands/terminal";

/// The apps that open each kind of file, the one that opens it by itself
/// first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    /// Hundreds of kinds have the same apps, which they share.
    kinds: HashMap<Cow<'static, str>, Arc<[Opener]>>,
    /// The programs of the system's among them, by their IDs.
    own: HashMap<String, Launcher>,
    /// The lines that apps add to the menu of files of each kind.
    lines: HashMap<Cow<'static, str>, Arc<[Opener]>>,
}

/// The kind called `name`, by the system's own word if it has one.
fn named(name: String) -> Cow<'static, str> {
    match system().by_type(&name) {
        Some(kind) if kind.name() == name => Cow::Borrowed(kind.name()),
        _ => Cow::Owned(name),
    }
}

/// Whether `launcher` is of a line that an app adds to the menu of files, and
/// not of an app that opens them.
#[must_use]
pub fn is_line(launcher: &str) -> bool {
    launchers::ways::split(launcher).1.is_some()
}

/// Those of `apps` that are among the apps of each other kind of `kinds`
/// too, by what `of` has for one.
fn of_each<'a>(
    kinds: impl IntoIterator<Item = Kind>,
    of: impl Fn(Kind) -> &'a [Opener],
) -> Vec<Opener> {
    let mut kinds = kinds.into_iter();
    let Some(first) = kinds.next() else { return Vec::new() };
    let mut apps = of(first).to_vec();
    for kind in kinds {
        if apps.is_empty() {
            break;
        }
        if kind != first {
            let others = of(kind);
            apps.retain_mut(|app| {
                let there = others.iter().find(|other| other.launcher == app.launcher);
                // It is the first for some of them alone.
                app.step = app.step.filter(|_| there.is_some_and(|there| there.step.is_some()));
                there.is_some()
            });
        }
    }
    apps
}

impl Table {
    /// What bundled(8) says now, for a person who reads `language`. It waits
    /// for the answer.
    ///
    /// # Errors
    ///
    /// When it gives none.
    pub fn read(language: &str) -> io::Result<Table> {
        let kinds = ask::all(Path::new(ask::SOCKET))?;
        // bundled says what is wrong with the system's files.
        let (own, _) = launchers::system(Path::new(launchers::DIR));
        // Without them a menu is whole but for what apps add.
        let lines = ask::lines(Path::new(ask::SOCKET), &[language]).unwrap_or_default();
        Ok(Table::of(kinds, own.into_iter().map(|own| own.launcher)).with_lines(lines))
    }

    /// The table with `lines`, what apps add to the menu of files.
    #[must_use]
    pub fn with_lines(mut self, lines: Vec<Openers>) -> Table {
        self.lines = lines.into_iter().map(|kind| (named(kind.kind), kind.apps)).collect();
        self
    }

    /// The table of `kinds`, where `own` are the programs of the system's.
    #[must_use]
    pub fn of(kinds: Vec<Openers>, own: impl IntoIterator<Item = Launcher>) -> Table {
        Table {
            kinds: kinds.into_iter().map(|kind| (named(kind.kind), kind.apps)).collect(),
            own: own.into_iter().map(|own| (own.id.clone(), own)).collect(),
            lines: HashMap::new(),
        }
    }

    /// What the menus show of `app`, if it is a program of the system's.
    #[must_use]
    pub fn own(&self, app: &Opener) -> Option<&Launcher> {
        self.own.get(&app.launcher)
    }

    /// The apps that open files of the kind `kind`.
    #[must_use]
    pub fn of_kind(&self, kind: Kind) -> &[Opener] {
        let Kind::Known(kind) = kind else { return &[] };
        // What starts something elsewhere is text to an app, if it is that.
        let names = system().opened_as(kind.name());
        let apps = names.iter().find_map(|name| self.kinds.get(&**name));
        apps.map_or(&[], |apps| apps)
    }

    /// Whether files of the kind `kind` open in Atlas's preview.
    #[must_use]
    pub fn are_previewed(&self, kind: Kind) -> bool {
        let first = self.of_kind(kind).iter().find(|app| app.step.is_some());
        first.is_some_and(|app| app.launcher == PREVIEW)
    }

    /// Whether the app with this launcher opens files of some kind.
    #[must_use]
    pub fn opens_files(&self, launcher: &str) -> bool {
        // The others are the schemes of links.
        let mut of_files = self.kinds.iter().filter(|(kind, _)| kind.contains('/'));
        of_files.any(|(_, apps)| apps.iter().any(|app| app.launcher == launcher))
    }

    /// The apps that open links that begin with `scheme`: `https`.
    #[must_use]
    pub fn of_links(&self, scheme: &str) -> &[Opener] {
        self.kinds.get(scheme).map_or(&[], |apps| apps)
    }

    /// The apps that open a file of each of `kinds`. The first one opens
    /// them all by itself if its [`Opener::step`] says so.
    #[must_use]
    pub fn of_all(&self, kinds: impl IntoIterator<Item = Kind>) -> Vec<Opener> {
        of_each(kinds, |kind| self.of_kind(kind))
    }

    /// The lines that apps add to the menu of files of the kind `kind`.
    fn lines_of(&self, kind: Kind) -> &[Opener] {
        // A folder has the lines that look for what it holds.
        if kind == Kind::Folder {
            return self.lines.get("inode/directory").map_or(&[], |lines| lines);
        }
        let Kind::Known(kind) = kind else { return &[] };
        let names = system().opened_as(kind.name());
        let lines = names.iter().find_map(|name| self.lines.get(&**name));
        lines.map_or(&[], |lines| lines)
    }

    /// What the menu of files of `kinds` has of apps: those that open them
    /// all, as [`Table::of_all`] has them, and after these the lines that apps
    /// add for all of them, which [`is_line`] tells from the others.
    #[must_use]
    pub fn of_menu(&self, kinds: impl IntoIterator<Item = Kind>) -> Vec<Opener> {
        let kinds: Vec<Kind> = kinds.into_iter().collect();
        let mut apps = self.of_all(kinds.iter().copied());
        apps.extend(of_each(kinds, |kind| self.lines_of(kind)));
        apps
    }

    /// Every app that opens files of some kind, each once, by its name, and
    /// those that run from folders last.
    #[must_use]
    pub fn every(&self) -> Vec<Opener> {
        // The others are the schemes of links.
        let of_files = self.kinds.iter().filter(|(kind, _)| kind.contains('/'));
        let mut apps: Vec<&Opener> = of_files.flat_map(|(_, apps)| &**apps).collect();
        let key = |app: &&Opener| {
            let developed = launchers::is_developed(&app.launcher);
            (developed, app.name.to_lowercase(), app.launcher.clone())
        };
        apps.sort_by_cached_key(key);
        apps.dedup_by(|one, before| one.launcher == before.launcher);
        apps.into_iter().map(|app| Opener { step: None, ..app.clone() }).collect()
    }
}

/// The files that `start` shows in Atlas's preview; none if it starts another
/// app.
#[must_use]
pub fn previewed(start: &Start) -> Option<&[String]> {
    (start.with.app == PREVIEW).then_some(&start.files)
}

/// The command that starts the app of `start` with its files.
///
/// # Errors
///
/// Why there is none: a program of the system's that is not there.
pub fn command(start: &Start) -> Result<Command, String> {
    let mut words: Vec<String> = Vec::new();
    if start.terminal {
        words.push(TERMINAL.into());
    }
    if let Some(run) = start.with.run_words() {
        words.push(BUNDLE.into());
        words.extend(run);
    } else {
        let own = launchers::system_launcher(Path::new(launchers::DIR), &start.with.app)?;
        words.push(own.program);
        words.extend(own.arguments);
    }
    let mut command = Command::new(&words[0]);
    command.args(&words[1..]).args(&start.files);
    Ok(command)
}

/// Starts the app of `start` with its files. It runs on by itself, and what
/// it says goes nowhere.
///
/// # Errors
///
/// Why it could not be started.
pub fn start(start: &Start) -> Result<(), String> {
    leave(command(start)?).map_err(|why| why.to_string())
}

/// Starts the app of `start` for the program that asked for it: its window
/// comes where the window server judged that `token` brings it, and docd tells
/// it who sent it its link.
///
/// # Errors
///
/// Why it could not be started.
pub fn start_for(start: &Start, token: &str) -> Result<(), String> {
    leave(command_for(start, token)?).map_err(|why| why.to_string())
}

/// The command of [`start_for`].
fn command_for(start: &Start, token: &str) -> Result<Command, String> {
    let mut command = command(start)?;
    command.env(ACTIVATION_TOKEN, token);
    if let Some(sent) = start.asked.as_ref().and_then(|by| by.sent.as_deref()) {
        command.env(SENT_BY, sent);
    }
    Ok(command)
}

/// Starts `program`, which then runs on by itself.
///
/// # Errors
///
/// Why it could not be started.
pub fn leave(mut program: Command) -> io::Result<()> {
    program.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = program.spawn()?;
    // Somebody has to wait for it, or it stays in the list of processes
    // once it ended.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use file_work::apps::{Asker, With};
    use launchers::openers::Step;

    use super::*;
    use crate::kinds;
    use crate::list::What;

    fn app(launcher: &str, step: Option<Step>) -> Opener {
        Opener {
            launcher: launcher.into(),
            key: None,
            name: launcher.to_uppercase(),
            change: true,
            terminal: launcher == "nano",
            step,
            related: Vec::new(),
        }
    }

    fn table() -> Table {
        let kind = |kind: &str, apps: Vec<Opener>| {
            let apps = apps.into();
            Openers { kind: kind.into(), words: String::new(), apps }
        };
        let kinds = vec![
            kind("text/plain", vec![app("org.pen/main", Some(Step::Person)), app("nano", None)]),
            kind("text/markdown", vec![app("nano", None), app("org.pen/main", None)]),
            kind("image/png", vec![app("org.draw/main", Some(Step::First))]),
            kind("https", vec![app("org.web/main", None)]),
        ];
        let nano = Launcher { id: "nano".into(), ..Launcher::default() };
        Table::of(kinds, [nano])
    }

    fn names(apps: &[Opener]) -> Vec<&str> {
        apps.iter().map(|app| app.launcher.as_str()).collect()
    }

    #[test]
    fn a_files_name_tells_the_apps_that_open_it() {
        let table = table();
        let of = |name| names(table.of_kind(kinds::of(name, What::File, None)));
        assert_eq!(of("a.txt"), ["org.pen/main", "nano"]);
        assert_eq!(of("a.png"), ["org.draw/main"]);
        assert_eq!(of("a.jpg"), [""; 0]);
        assert_eq!(of("a"), [""; 0]);
        assert_eq!(of("tool.desktop"), ["org.pen/main", "nano"], "it is read as text");
    }

    #[test]
    fn several_files_have_the_apps_that_open_each() {
        let table = table();
        let kind = |name| kinds::of(name, What::File, None);
        let all = table.of_all([kind("a.txt"), kind("b.txt")]);
        assert_eq!((names(&all), all[0].step), (vec!["org.pen/main", "nano"], Some(Step::Person)));
        let all = table.of_all([kind("a.txt"), kind("b.md")]);
        assert_eq!((names(&all), all[0].step), (vec!["org.pen/main", "nano"], None));
        assert_eq!(table.of_all([kind("a.txt"), kind("b.png")]), []);
        assert_eq!(table.of_all([]), []);
    }

    #[test]
    fn the_menu_of_files_has_the_lines_that_apps_add_for_all_of_them() {
        let line = |launcher: &str| Opener { change: false, ..app(launcher, None) };
        let kind_of = |name| kinds::of(name, What::File, None);
        let kind = |kind: &str, lines: Vec<Opener>| Openers {
            kind: kind.into(),
            words: String::new(),
            apps: lines.into(),
        };
        let (count, print) = ("org.pen/main@file-count", "org.pen/main@file-print");
        let lines = vec![
            kind("text/plain", vec![line(count), line(print)]),
            kind("image/png", vec![line(print)]),
        ];
        let table = table().with_lines(lines);
        let (text, picture) = (kind_of("a.txt"), kind_of("a.png"));
        assert_eq!(names(&table.of_menu([text])), ["org.pen/main", "nano", count, print]);
        assert_eq!(names(&table.of_menu([text, picture])), [print]);
        assert_eq!(names(&table.of_all([text, picture])), Vec::<&str>::new());
        assert!(is_line(count) && !is_line("org.pen/main"));
    }

    #[test]
    fn every_app_is_listed_once() {
        let table = table();
        assert_eq!(names(&table.every()), ["nano", "org.draw/main", "org.pen/main"]);
        let own = table.every().into_iter().filter(|app| table.own(app).is_some());
        assert_eq!(names(&own.collect::<Vec<_>>()), ["nano"]);
        assert_eq!(names(table.of_links("https")), ["org.web/main"]);
    }

    #[test]
    fn an_app_is_started_by_its_bundle_and_a_terminals_in_a_terminal() {
        let start = |app: &str, launcher: Option<&str>, terminal| {
            let launcher = launcher.map(|launcher| format!("{app}/{launcher}"));
            let with = With::of(launcher.as_deref().unwrap_or(app));
            command(&Start {
                with,
                name: "A".into(),
                terminal,
                files: vec!["/documents/1/a".into()],
                asked: None,
            })
        };
        let words = |command: Command| {
            let arguments = command.get_args().map(|word| word.to_str().unwrap().to_owned());
            [command.get_program().to_str().unwrap().to_owned()]
                .into_iter()
                .chain(arguments)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            words(start("org.pen", Some("main"), false).unwrap()),
            [BUNDLE, "run", "--launcher", "main", "org.pen", "/documents/1/a"]
        );
        assert_eq!(words(start("org.pen", Some("main"), true).unwrap())[..2], [TERMINAL, BUNDLE]);
        let line = words(start("org.pen", Some("main@file-count"), false).unwrap());
        let way = ["--task", "@file-count", "org.pen", "/documents/1/a"];
        assert_eq!(line[4..], way, "a line of the menu of files");
        assert!(start("org-none", None, false).is_err());
    }

    #[test]
    fn an_app_that_another_has_started_is_told_its_token_and_the_number_of_its_link() {
        let mut start = Start {
            with: With::of("org.mail/main"),
            name: "Mail".into(),
            terminal: false,
            files: vec!["mailto:ana@example.org".into()],
            asked: Some(Asker { sent: Some("0a".into()), press: Some("not".into()), app: None }),
        };
        let told = |start: &Start| {
            let command = command_for(start, "a1").unwrap();
            let told = command
                .get_envs()
                .map(|(name, value)| (name.to_owned(), value.unwrap().to_owned()));
            told.collect::<Vec<_>>()
        };
        let token = (ACTIVATION_TOKEN.into(), "a1".into());
        assert_eq!(told(&start), [(SENT_BY.into(), "0a".into()), token.clone()]);
        start.asked = Some(Asker::default());
        assert_eq!(told(&start), [token], "a file has none");
    }
}
