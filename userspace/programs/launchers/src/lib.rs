// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Launchers (launchers(5), ADR 1203): the apps the desktop's menus show,
//! as bundled(8) writes them and the window server and desktopd read
//! them.
//!
//! A bundle's come from bundled. The request [`request`] gives is
//! answered with a list that [`read`] reads: with `follow`, the whole
//! list again each time it changes. A list is lines of tab-separated
//! fields, a `launcher` line for each, its `keyword` and `task` lines
//! after it, and `end`. One that runs from its developer's folder has a
//! `folder` line too, one of an app that may add launchers itself (ADR
//! 1408) an `adds` line, with a `removed` line for each that is gone and the
//! app was not told of, and one that an app added an `added` line. An
//! `error` line says why there is no list.
//!
//! The answer to [`icon_request`] is one `ok` line with a read-only
//! descriptor to the icon. A reader takes it with recvmsg(2), as
//! `sysapi::net::receive_with_fds` does: a plain read(2) takes the line
//! and drops the descriptor.
//!
//! The system's own launchers are files in [`DIR`], which [`system`]
//! reads and nothing else here touches.
//!
//! The person's own launchers are files in their home folder, which
//! [`own`] reads and writes, and [`run`] is a command of theirs on its way
//! to authd(8), which starts it.
//!
//! Having bundled keep one that an app adds is in [`added`]. Which of them
//! open a kind of files is in [`openers`], and what each app may do in
//! [`permitted`]. No app changes what is in [`trusted`].
//!
//! What goes wrong shows in the system log, which `log` shows: a reader
//! names each file it passes over, and bundled each bundle.

#![forbid(unsafe_code)]

pub mod added;
pub mod adds;
mod ask;
pub mod clear;
pub mod openers;
pub mod own;
pub mod permitted;
pub mod run;
mod system;
pub mod trusted;
pub mod which;

use std::io::{self, BufRead, Read};
use std::path::Path;

use manifest::bundle::FromFolder;
use manifest::bundle::launchers::{
    ADDED_ID_MAX, ID_MAX, KEYWORD_MAX, KEYWORDS_MAX, NAME_MAX, SUMMARY_MAX, TASKS_MAX,
    check_added_id, check_launcher_id,
};
use manifest::bundle::{id_said, said_of};

/// The ways to start an app that are asked for in the place of a task.
pub use manifest::bundle::ways;

pub use crate::system::{
    DIR, FILE_MAX, FILES_MAX, System, system, system_launcher, system_openers,
};

/// The most launchers a list holds: 32 bundles with every launcher a
/// bundle may have, and far more than a menu is of use with.
pub const LIST_MAX: usize = 512;

/// The longest line of a list, which the longest launcher line fits in.
pub const LINE_MAX: usize = 4096;

/// The most characters of a version and of a publisher's name, as long as
/// a bundle's own are shown.
const VERSION_MAX: usize = 64;
const PUBLISHER_MAX: usize = 200;

/// The most bytes of an icon's path.
const ICON_MAX: usize = 512;

/// The most bytes of the path of a developer's folder, as many as bundled
/// takes.
const FOLDER_MAX: usize = 1024;

/// How many characters say which build is in a developer's folder: a
/// SHA-256 hash in hexadecimal.
const BUILD_LEN: usize = 64;

/// The line of a launcher that its app added, and that of one whose app may
/// add others.
const ADDED: &str = "added";
const ADDS: &str = "adds";

/// The line with the ID in its app of one that the person removed.
const REMOVED: &str = "removed";

/// An app as a menu shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launcher {
    /// `BUNDLE/LAUNCHER` for a bundle's, such as
    /// `org.dukovo.mosaic/main`, `own/NAME` for one of the person's own,
    /// and a bare word for the system's.
    pub id: String,
    /// What people call it.
    pub name: String,
    /// What it does, in one line.
    pub summary: String,
    /// The words it is found by besides its name.
    pub keywords: Vec<String>,
    /// Its icon, an SVG file, or empty when it has none: for a bundle's,
    /// the path in the bundle that `launcher-icon` takes, for the
    /// system's, the file's own path, and for the person's own, what their
    /// file says ([`own::Own::icon`]).
    pub icon: String,
    /// Whether it runs in a terminal window.
    pub terminal: bool,
    /// Other ways to start it.
    pub tasks: Vec<Task>,
    /// Whether menus list it: an unlisted one is started only by what
    /// names it.
    pub listed: bool,
    /// Whether an update of its bundle is listed and not installed.
    pub update_waits: bool,
    /// Whether it is everyone's, the system's own included, and not the
    /// person's alone.
    pub everyones: bool,
    /// Who publishes its bundle, for "App details"; empty for the
    /// system's.
    pub publisher: String,
    /// The number of its maker among those that the bundle's ID had on this
    /// computer, from 0 ([`Launcher::said_id`]).
    pub maker: u32,
    /// Its bundle's version; empty for the system's.
    pub version: String,
    /// Where its developer runs it from, for one that is not installed
    /// (ADR 1244): the desktop marks it.
    pub developed: Option<Developed>,
    /// Whether its app added it while it ran, as the person agreed to (ADR
    /// 1408): it is theirs alone, and goes without its app. Its name and
    /// its words are the app's own.
    pub added: bool,
    /// Whether its app may add launchers.
    pub adds: bool,
    /// The IDs, in the app, of those that the app added and that are gone
    /// since, until the app was told. The first launcher of such an app has
    /// them.
    pub removed: Vec<String>,
}

/// The folder an app runs from, which its developer works on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Developed {
    /// The folder's whole path.
    pub folder: String,
    /// The hash of the list of its files, which another build changes: the
    /// app's icon may be another then, under the same version and name.
    pub build: String,
}

impl Launcher {
    /// The name by which the settings keep what the person said of it, such as
    /// that it starts at sign-in: its ID, and for the app of a later maker that
    /// maker's number in it ([`said_of`], ADR 1291).
    #[must_use]
    pub fn said_id(&self) -> String {
        match self.id.split_once('/') {
            Some((bundle, launcher)) => format!("{}/{launcher}", said_of(bundle, self.maker)),
            None => self.id.clone(),
        }
    }

    /// The name by which what the person said of its bundle is kept, if it is
    /// a bundle's.
    #[must_use]
    pub fn said_bundle(&self) -> Option<String> {
        let (bundle, _) = self.id.split_once('/').filter(|(its, _)| *its != own::OWN)?;
        Some(said_of(bundle, self.maker))
    }
}

/// The launcher ID in `said`, a name of [`Launcher::said_id`]. That another
/// maker's app has the ID now it does not tell: compare the name with that of
/// the launcher for what an app may.
#[must_use]
pub fn id_in(said: &str) -> String {
    match said.split_once('/') {
        Some((bundle, launcher)) => format!("{}/{launcher}", id_said(bundle)),
        None => said.to_owned(),
    }
}

/// Whether the launcher ID `id` is of an app that runs from its developer's
/// folder, which its bundle's ID says (ADR 1244).
#[must_use]
pub fn is_developed(id: &str) -> bool {
    id.split_once('/').is_some_and(|(bundle, _)| manifest::bundle::is_developed(bundle))
}

/// What stands behind the name of the app `id`, of a launcher or a bundle,
/// that runs from a folder, wherever a person meets it: whether it is their
/// own build or somebody else's package.
#[must_use]
pub fn mark_of(id: &str) -> &'static str {
    let bundle = id.split_once('/').map_or(id, |(bundle, _)| bundle);
    FromFolder::of(bundle).map_or("", FromFolder::mark)
}

/// The path `folder` as a person reads it: from `~` where it is in their
/// home folder `home`.
#[must_use]
pub fn from_home(folder: &str, home: &Path) -> String {
    match Path::new(folder).strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => folder.into(),
    }
}

/// Another way to start a launcher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    /// Its ID, unique in its launcher.
    pub id: String,
    /// Its name.
    pub name: String,
}

/// The request for the launchers of the account `uid`, with its newline;
/// with `follow`, for the list again each time it changes.
#[must_use]
pub fn request(uid: u32, follow: bool) -> String {
    let follow = if follow { "\tfollow" } else { "" };
    format!("launchers\t{uid}{follow}\n")
}

/// The request for the icon `file` of the launcher `id`, with its
/// newline. Both are as a list has them.
#[must_use]
pub fn icon_request(id: &str, file: &str) -> String {
    format!("launcher-icon\t{id}\t{file}\n")
}

/// The request that keeps the launcher `id`, which an app wants to add and
/// the person agreed to (ADR 1408), called `name` and with the words
/// `summary`. It goes with one descriptor, of its picture, a PNG.
#[must_use]
pub fn add_request(id: &str, name: &str, summary: &str) -> String {
    let [name, summary] = [field(name, NAME_MAX), field(summary, SUMMARY_MAX)];
    format!("launcher-add\t{id}\t{name}\t{summary}\n")
}

/// The request that removes the launcher `id`, which an app added. The list
/// says so until the app was told ([`told_request`]).
#[must_use]
pub fn remove_request(id: &str) -> String {
    format!("launcher-remove\t{id}\n")
}

/// The request that says that the app was told that its launcher `id` is
/// gone.
#[must_use]
pub fn told_request(id: &str) -> String {
    format!("launcher-told\t{id}\n")
}

/// Checks a launcher's full ID: `BUNDLE/LAUNCHER`, `own/NAME`, or one word.
/// An app may have added the bundle's launcher itself, whose ID can be longer.
///
/// # Errors
///
/// When `id` is none of them, saying what is wrong.
pub fn check_id(id: &str) -> Result<(), String> {
    match id.split_once('/') {
        Some((own::OWN, name)) => check_launcher_id(name),
        Some((bundle, launcher)) => {
            manifest::bundle::check_full_id(bundle)?;
            check_added_id(launcher)
        }
        None => check_launcher_id(id),
    }
}

/// `text` as a field of a line: its control characters left out, cut to
/// `max` characters.
fn field(text: &str, max: usize) -> String {
    text.chars().filter(|c| !c.is_control()).take(max).collect()
}

/// The list's lines: at most [`LIST_MAX`] launchers, and `end`.
#[must_use]
pub fn write(launchers: &[Launcher]) -> Vec<u8> {
    let mut out = String::new();
    for l in launchers.iter().take(LIST_MAX) {
        let fields = [
            "launcher".into(),
            l.id.clone(),
            if l.everyones { "everyone" } else { "me" }.into(),
            if l.listed { "listed" } else { "unlisted" }.into(),
            if l.terminal { "terminal" } else { "window" }.into(),
            if l.update_waits { "update" } else { "current" }.into(),
            field(&l.version, VERSION_MAX),
            field(&l.publisher, PUBLISHER_MAX),
            // A path cut short would name another file.
            if l.icon.len() > ICON_MAX { String::new() } else { field(&l.icon, ICON_MAX) },
            field(&l.name, NAME_MAX),
            field(&l.summary, SUMMARY_MAX),
        ];
        out += &fields.join("\t");
        out.push('\n');
        if l.maker != 0 {
            out += &format!("maker\t{}\n", l.maker);
        }
        if let Some(Developed { folder, build }) = &l.developed {
            // A path cut short would name another folder. The line without
            // one still says that the app is being developed.
            let folder = if folder.len() > FOLDER_MAX { "" } else { folder };
            out += &format!("folder\t{}\t{build}\n", field(folder, FOLDER_MAX));
        }
        for (_, word) in [(l.added, ADDED), (l.adds, ADDS)].iter().filter(|(is, _)| *is) {
            out += word;
            out.push('\n');
        }
        for id in l.removed.iter().take(added::OF_APP_MAX) {
            out += &format!("{REMOVED}\t{}\n", field(id, ADDED_ID_MAX));
        }
        for word in l.keywords.iter().take(KEYWORDS_MAX) {
            out += &format!("keyword\t{}\n", field(word, KEYWORD_MAX));
        }
        for task in l.tasks.iter().take(TASKS_MAX) {
            out += &format!("task\t{}\t{}\n", field(&task.id, ID_MAX), field(&task.name, NAME_MAX));
        }
    }
    out += "end\n";
    out.into_bytes()
}

fn bad(why: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why.into())
}

/// The next line of `input` without its newline, or none at its end.
fn line(input: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut line = Vec::new();
    if input.by_ref().take(LINE_MAX as u64 + 1).read_until(b'\n', &mut line)? == 0 {
        return Ok(None);
    }
    if line.pop() != Some(b'\n') {
        return Err(bad("a line of the launchers is cut short or too long"));
    }
    String::from_utf8(line).map(Some).map_err(|_| bad("a line of the launchers is not text"))
}

/// `text`, which is at most `max` characters without a control character.
fn text(text: &str, max: usize) -> io::Result<String> {
    if text.chars().count() > max || text.chars().any(char::is_control) {
        return Err(bad("a launcher's text is too long or holds a control character"));
    }
    Ok(text.into())
}

/// Which of `yes` and `no` the word is.
fn either(word: &str, yes: &str, no: &str) -> io::Result<bool> {
    match word {
        _ if word == yes => Ok(true),
        _ if word == no => Ok(false),
        _ => Err(bad(format!("a launcher says neither {yes} nor {no}"))),
    }
}

/// Reads the next list from `input`; none when it ends before one starts.
///
/// # Errors
///
/// When `input` fails, when the answer is an `error` line, with what it
/// says, and when a line is not of a list.
pub fn read(input: &mut impl BufRead) -> io::Result<Option<Vec<Launcher>>> {
    let mut launchers: Vec<Launcher> = Vec::new();
    let mut started = false;
    while let Some(line) = line(input)? {
        started = true;
        if let Some(why) = line.strip_prefix("error ") {
            return Err(io::Error::other(field(why, LINE_MAX)));
        }
        let fields: Vec<&str> = line.split('\t').collect();
        match fields.as_slice() {
            ["end"] => return Ok(Some(launchers)),
            ["launcher", rest @ ..] => {
                if launchers.len() == LIST_MAX {
                    return Err(bad("the list holds too many launchers"));
                }
                launchers.push(launcher(rest)?);
            }
            ["maker", number] => {
                let last = launchers.last_mut().filter(|l| l.maker == 0);
                let last = last.ok_or_else(|| bad("a maker no launcher takes"))?;
                let number = number.parse().ok().filter(|number| *number != 0);
                last.maker = number.ok_or_else(|| bad("a maker that is no later one"))?;
            }
            ["folder", folder, build] => {
                let last = launchers.last_mut().filter(|l| l.developed.is_none());
                let last = last.ok_or_else(|| bad("a folder no launcher takes"))?;
                last.developed = Some(developed(folder, build)?);
            }
            [word @ (ADDED | ADDS)] => {
                let last = launchers.last_mut();
                let last = last.ok_or_else(|| bad(format!("{word} before any launcher")))?;
                let says = if *word == ADDED { &mut last.added } else { &mut last.adds };
                *says = true;
            }
            [REMOVED, id] => {
                let last = launchers.last_mut();
                let last = last.filter(|l| l.adds && l.removed.len() < added::OF_APP_MAX);
                let last = last.ok_or_else(|| bad("a removed launcher of no app that adds any"))?;
                check_added_id(id).map_err(bad)?;
                last.removed.push((*id).into());
            }
            ["keyword", word] => {
                let last = launchers.last_mut().filter(|l| l.keywords.len() < KEYWORDS_MAX);
                let last = last.ok_or_else(|| bad("a keyword no launcher takes"))?;
                last.keywords.push(text(word, KEYWORD_MAX)?);
            }
            ["task", id, name] => {
                let last = launchers.last_mut().filter(|l| l.tasks.len() < TASKS_MAX);
                let last = last.ok_or_else(|| bad("a task no launcher takes"))?;
                check_launcher_id(id).map_err(bad)?;
                last.tasks.push(Task { id: (*id).into(), name: text(name, NAME_MAX)? });
            }
            _ => return Err(bad("a line that is not of a list of launchers")),
        }
    }
    if started {
        return Err(bad("the list of launchers ends before its end"));
    }
    Ok(None)
}

/// What the fields after `folder` say.
fn developed(folder: &str, build: &str) -> io::Result<Developed> {
    if build.len() != BUILD_LEN || !build.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(bad("the build in a developer's folder is not a hash"));
    }
    if folder.len() > FOLDER_MAX {
        return Err(bad("a developer's folder has too long a path"));
    }
    Ok(Developed { folder: text(folder, FOLDER_MAX)?, build: build.into() })
}

/// The launcher that the fields after `launcher` say.
fn launcher(fields: &[&str]) -> io::Result<Launcher> {
    let &[id, whose, listed, place, update, version, publisher, icon, name, summary] = fields
    else {
        return Err(bad("a launcher line with another number of fields"));
    };
    check_id(id).map_err(bad)?;
    if icon.len() > ICON_MAX {
        return Err(bad("a launcher's icon has too long a path"));
    }
    Ok(Launcher {
        id: id.into(),
        name: text(name, NAME_MAX)?,
        summary: text(summary, SUMMARY_MAX)?,
        keywords: Vec::new(),
        icon: text(icon, ICON_MAX)?,
        terminal: either(place, "terminal", "window")?,
        tasks: Vec::new(),
        listed: either(listed, "listed", "unlisted")?,
        update_waits: either(update, "update", "current")?,
        everyones: either(whose, "everyone", "me")?,
        publisher: text(publisher, PUBLISHER_MAX)?,
        maker: 0,
        version: text(version, VERSION_MAX)?,
        developed: None,
        added: false,
        adds: false,
        removed: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_said_of_an_app_goes_by_its_id_and_its_later_maker() {
        let of = |id: &str, maker| Launcher { id: id.into(), maker, ..Launcher::default() };
        let names = |l: &Launcher| {
            assert_eq!(id_in(&l.said_id()), l.id);
            (l.said_id(), l.said_bundle())
        };
        let chat = |bundle: &str| (format!("{bundle}/main"), Some(bundle.to_owned()));
        assert_eq!(names(&of("org.example.chat/main", 0)), chat("org.example.chat"));
        assert_eq!(names(&of("org.example.chat/main", 1)), chat("org.example.chat~2"));
        assert_eq!(names(&of("org.example.node@22/main", 2)), chat("org.example.node@22~3"));
        for alone in ["terminal", "own/build"] {
            assert_eq!(names(&of(alone, 0)), (alone.to_owned(), None));
        }
    }

    #[test]
    fn a_later_maker_is_said_once_and_the_first_not_at_all() {
        let later = Launcher { maker: 3, ..mosaic() };
        let said = write(&[later.clone(), mosaic()]);
        assert_eq!(read(&mut &*said).unwrap().unwrap(), [later, mosaic()]);
        let text = String::from_utf8(said).unwrap();
        assert_eq!(text.matches("maker\t").count(), 1);
        for wrong in ["maker\t0\n", "maker\tx\n", "maker\t3\nmaker\t4\n"] {
            let wrong = text.replace("maker\t3\n", wrong);
            assert!(read(&mut wrong.as_bytes()).is_err(), "{wrong}");
        }
        assert!(read(&mut "maker\t3\nend\n".as_bytes()).is_err());
    }

    fn mosaic() -> Launcher {
        Launcher {
            id: "org.dukovo.mosaic/main".into(),
            name: "Mine Mosaic".into(),
            summary: "Clear the board without a guess".into(),
            keywords: vec!["mines".into(), "puzzle".into()],
            icon: "icons/mosaic.svg".into(),
            terminal: false,
            tasks: vec![Task { id: "daily".into(), name: "Today's board".into() }],
            listed: true,
            update_waits: true,
            everyones: false,
            publisher: "Dukovo catalog".into(),
            maker: 0,
            version: "1.0.0".into(),
            developed: None,
            added: false,
            adds: false,
            removed: Vec::new(),
        }
    }

    /// A browser, and a web app that it added.
    fn browser() -> [Launcher; 2] {
        let app = Launcher { listed: true, publisher: "Example".into(), ..Launcher::default() };
        [
            Launcher {
                id: "org.example.browser/main".into(),
                name: "Browser".into(),
                everyones: true,
                adds: true,
                removed: vec!["mail".into(), "a".repeat(64)],
                ..app.clone()
            },
            Launcher {
                id: format!("org.example.browser/{}-2", "a".repeat(32)),
                name: "Maps".into(),
                summary: "maps.example.org".into(),
                added: true,
                ..app
            },
        ]
    }

    fn notes() -> Launcher {
        Launcher {
            id: "org.example.notes.dev/main".into(),
            name: "Notes".into(),
            keywords: vec!["write".into()],
            listed: true,
            developed: Some(Developed {
                folder: "/home/dana/my notes".into(),
                build: "a7".repeat(32),
            }),
            ..Launcher::default()
        }
    }

    fn logs() -> Launcher {
        Launcher {
            id: "logs".into(),
            name: "Logs".into(),
            terminal: true,
            everyones: true,
            ..Launcher::default()
        }
    }

    #[test]
    fn only_a_bundles_id_says_that_an_app_runs_from_a_folder() {
        for id in ["org.example.notes.dev/main", "org.example.notes.dev@2/main"] {
            assert!(is_developed(id), "{id}");
            assert_eq!(mark_of(id), " (developing)");
        }
        let package = "org.example.notes.dev-package@2/main";
        assert!(is_developed(package));
        assert_eq!(mark_of(package), " (package)");
        for id in ["org.example.notes/main", "org.example.notes/main.dev", "own/a.dev", "x.dev"] {
            assert!(!is_developed(id), "{id}");
        }
    }

    #[test]
    fn a_folder_of_the_persons_home_reads_from_the_home_folder() {
        for (folder, shown) in [
            ("/users/dana/notes", "~/notes"),
            ("/users/dana/work/my notes", "~/work/my notes"),
            ("/users/dana", "~"),
            ("/users/danae/notes", "/users/danae/notes"),
            ("/data/notes", "/data/notes"),
            ("", ""),
        ] {
            assert_eq!(from_home(folder, Path::new("/users/dana")), shown);
        }
    }

    #[test]
    fn a_list_reads_as_it_was_written() {
        let [app, page] = browser();
        let lists = [vec![mosaic(), notes(), logs()], vec![app, page], Vec::new()];
        let bytes: Vec<u8> = lists.iter().flat_map(|list| write(list)).collect();
        let mut input = bytes.as_slice();
        for list in &lists {
            assert_eq!(read(&mut input).unwrap().as_ref(), Some(list));
        }
        assert_eq!(read(&mut input).unwrap(), None);
    }

    #[test]
    fn a_written_field_holds_no_control_character_and_no_more_than_its_length() {
        let odd = Launcher {
            name: format!("a\tb\n{}", "c".repeat(60)),
            icon: "i".repeat(ICON_MAX + 1),
            ..mosaic()
        };
        let far = Developed { folder: "/f".repeat(FOLDER_MAX), build: "b".repeat(BUILD_LEN) };
        let deep = Launcher { developed: Some(far), ..notes() };
        let read = read(&mut write(&[odd, deep]).as_slice()).unwrap().unwrap();
        assert_eq!(read[0].name, format!("ab{}", "c".repeat(NAME_MAX - 2)));
        assert_eq!(read[0].icon, "");
        assert_eq!(read[1].developed.as_ref().unwrap().folder, "");
    }

    #[test]
    fn bad_lines_are_refused() {
        let good = String::from_utf8(write(&[mosaic()])).unwrap();
        let first = good.lines().next().unwrap();
        let long = "x".repeat(LINE_MAX);
        let build = "b".repeat(BUILD_LEN);
        let bad = [
            "end".to_string(),
            "nonsense\nend\n".into(),
            "keyword\tmines\nend\n".into(),
            "task\tdaily\tToday\nend\n".into(),
            "added\nend\n".into(),
            "adds\nend\n".into(),
            format!("{first}\nremoved\tmaps\nend\n"),
            format!("{first}\nadds\nremoved\tMaps\nend\n"),
            format!("{first}\n"),
            format!("{first}\textra\nend\n"),
            good.replace("\tme\t", "\tthem\t"),
            good.replace("org.dukovo.mosaic/main", "Mosaic"),
            good.replace("org.dukovo.mosaic/main", "org.dukovo.mosaic/a b"),
            good.replace("Mine Mosaic", "Mine\u{1b}Mosaic"),
            good.replace("Mine Mosaic", &"n".repeat(NAME_MAX + 1)),
            format!("folder\t/f\t{build}\nend\n"),
            format!("{first}\nfolder\t/f\nend\n"),
            format!("{first}\nfolder\t/f\t{}\nend\n", &build[1..]),
            format!("{first}\nfolder\t/f\t{}\nend\n", build.replace('b', "x")),
            format!("{first}\nfolder\t/f\u{1b}\t{build}\nend\n"),
            format!("{first}\nfolder\t/{}\t{build}\nend\n", "f".repeat(FOLDER_MAX)),
            format!("{first}\n{}end\n", format!("folder\t/f\t{build}\n").repeat(2)),
            format!("{first}\n{}end\n", "keyword\tw\n".repeat(KEYWORDS_MAX + 1)),
            format!("{first}\n{}end\n", "task\ta\tA\n".repeat(TASKS_MAX + 1)),
            format!("{long}\nend\n"),
            format!("{}end\n", format!("{first}\n").repeat(LIST_MAX + 1)),
        ];
        for text in bad {
            assert!(read(&mut text.as_bytes()).is_err(), "{}", &text[..text.len().min(120)]);
        }
    }

    #[test]
    fn an_id_is_a_bundle_s_the_person_s_own_or_the_system_s() {
        for id in ["org.dukovo.mosaic/main", "org.python.python@3.13/main", "own/notes", "logs"] {
            assert_eq!(check_id(id), Ok(()), "{id}");
        }
        // Only an app adds one of a long ID.
        let long = "a".repeat(ID_MAX + 1);
        assert_eq!(check_id(&format!("org.example.browser/{long}")), Ok(()));
        assert!(check_id(&long).is_err() && check_id(&format!("own/{long}")).is_err());
        for id in ["own/", "own/My notes", "own/a/b", "theirs/notes", "/notes", "own/../x", ""] {
            assert!(check_id(id).is_err(), "{id}");
        }
    }

    #[test]
    fn an_error_line_says_why_there_is_no_list() {
        let why = read(&mut b"error bundled is busy: try again\n".as_slice()).unwrap_err();
        assert_eq!(why.to_string(), "bundled is busy: try again");
    }
}
