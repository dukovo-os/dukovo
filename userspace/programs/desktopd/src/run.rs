// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Run box without its drawing: what it offers for what is typed, what
//! a line asks to be started, and the commands that ran before.
//!
//! A line is split as Nukesh splits one, and nothing in it is expanded: what
//! only a shell does is refused in words. The history is
//! `~/.local/state/desktopd/run.json`, the person's alone. A line typed with
//! a space before it is not kept, as in a shell.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use dukui::{Text, t};
use launchers::System;
use launchers::run::Command;
use nukesh::NotWords;
use serde::{Deserialize, Serialize};
use window_protocols::shell::How;

use crate::apps::Apps;
use crate::store;
use crate::text::Language;

/// The history's place below the home folder.
pub const PERSONAL: &str = ".local/state/desktopd/run.json";

/// The most characters of a line: many times what a person types, and what
/// a command has room for with every character at its longest.
pub const LINE_MOST: usize = 4096;

/// The most commands that are kept: more are not looked through.
const RAN_MOST: usize = 20;

/// The most that the box offers at once.
pub const OFFERS_MOST: usize = 20;

/// The most bytes of the history, which its lines at their longest fit in.
const FILE_MOST: u64 = 1024 * 1024;

/// The most programs that are listed, several times what the system has, and
/// the most entries of a folder that are looked at to complete a path.
const PROGRAMS_MOST: usize = 8192;
const FOLDER_MOST: usize = 4096;

/// A command that ran.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ran {
    /// As it was typed.
    pub line: String,
    /// When, in seconds since 1970.
    pub at: u64,
}

/// The history's file.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Record {
    ran: Vec<Ran>,
}

/// The commands that ran, the last one first.
#[derive(Debug)]
pub struct History {
    file: PathBuf,
    ran: Vec<Ran>,
    /// How many [`Save`]s were made, and the last that is in the file.
    saves: u64,
    last: Arc<Mutex<u64>>,
}

/// The history as it was, to be written.
#[derive(Debug)]
pub struct Save {
    file: PathBuf,
    bytes: Vec<u8>,
    number: u64,
    last: Arc<Mutex<u64>>,
}

impl Save {
    /// Writes it, unless a later one was. It waits for the disk, and is not
    /// for the thread that draws.
    ///
    /// # Errors
    ///
    /// Why it was not written.
    pub fn write(self) -> io::Result<()> {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if self.number > *last {
            store::replace(&self.file, &self.bytes)?;
            *last = self.number;
        }
        Ok(())
    }
}

fn clean(line: &str) -> bool {
    let fits = line.chars().count() <= LINE_MOST && !line.contains(char::is_control);
    fits && !line.trim().is_empty()
}

impl History {
    /// The history in `file`, or an empty one. The words say why a file that
    /// is there was not taken.
    #[must_use]
    pub fn load(file: PathBuf) -> (History, Option<String>) {
        let read = match store::read(&file, FILE_MOST) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|why| why.to_string()),
            Err(why) if why.kind() == io::ErrorKind::NotFound => Ok(Record::default()),
            Err(why) => Err(why.to_string()),
        };
        let (mut record, wrong) = match read {
            Ok(record) => (record, None),
            Err(why) => (Record::default(), Some(format!("{}: {why}", file.display()))),
        };
        record.ran.retain(|ran| clean(&ran.line));
        record.ran.truncate(RAN_MOST);
        (History { file, ran: record.ran, saves: 0, last: Arc::default() }, wrong)
    }

    /// The commands, the last one first.
    #[must_use]
    pub fn ran(&self) -> &[Ran] {
        &self.ran
    }

    /// `line` ran at `at`. Says whether it is kept.
    fn add(&mut self, line: &str, at: u64) -> bool {
        if line.starts_with(char::is_whitespace) || !clean(line) {
            return false;
        }
        let line = line.trim_end().to_owned();
        self.ran.retain(|ran| ran.line != line);
        self.ran.insert(0, Ran { line, at });
        self.ran.truncate(RAN_MOST);
        true
    }

    /// Takes `line` out, or every one.
    pub fn forget(&mut self, line: Option<&str>) {
        self.ran.retain(|ran| line.is_some_and(|line| ran.line != line));
    }

    /// What is to be written for the file to hold it.
    pub fn save(&mut self) -> Save {
        self.saves += 1;
        let record = serde_json::json!({ "ran": self.ran });
        let bytes = record.to_string().into_bytes();
        Save { file: self.file.clone(), bytes, number: self.saves, last: Arc::clone(&self.last) }
    }
}

/// The programs that a name alone starts, each with whether it is one of the
/// system's commands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Programs(BTreeMap<String, bool>);

fn runs(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
}

impl Programs {
    /// The programs in `folders`, the first folder that has one counting, of
    /// which `system` is that of the system's commands. It waits for the
    /// disk, and is not for the thread that draws.
    #[must_use]
    pub fn read(folders: &[PathBuf], system: &Path) -> Programs {
        let mut programs = BTreeMap::new();
        for folder in folders {
            let Ok(entries) = fs::read_dir(folder) else { continue };
            for entry in entries.flatten() {
                if programs.len() >= PROGRAMS_MOST {
                    return Programs(programs);
                }
                let Ok(name) = entry.file_name().into_string() else { continue };
                if !name.contains(char::is_control) && runs(&entry.path()) {
                    programs.entry(name).or_insert(folder == system);
                }
            }
        }
        Programs(programs)
    }

    /// Those whose name starts with `start` and goes on.
    fn from<'a>(&'a self, start: &'a str) -> impl Iterator<Item = &'a str> {
        let from = self.0.range(start.to_owned()..).map(|(name, _)| name.as_str());
        from.take_while(move |name| name.starts_with(start)).filter(move |name| *name != start)
    }
}

/// What `line` ends in: what goes before its last word, and that word
/// without the backslashes that a space in it needs. None where a quote is
/// in the line: it is the person's to close.
fn last_word(line: &str) -> Option<(&str, String)> {
    let (mut start, mut word, mut escaped) = (0, String::new(), false);
    for (at, letter) in line.char_indices() {
        match letter {
            '\'' | '"' if !escaped => return None,
            '\\' if !escaped => {
                escaped = true;
                continue;
            }
            letter if letter.is_whitespace() && !escaped => {
                (start, word) = (at + letter.len_utf8(), String::new());
            }
            letter => word.push(letter),
        }
        escaped = false;
    }
    Some((&line[..start], word))
}

/// `name` as a part of a line that reads as itself.
fn written(name: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "/._-+@,:%".contains(c);
    let written = name.chars().flat_map(|c| (!plain(c)).then_some('\\').into_iter().chain([c]));
    written.collect()
}

/// A folder to look in to complete the path that a line ends in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    /// Its whole path, with a `/` at its end.
    path: String,
    /// What a line has before what is in it, with the path as it is shown.
    before: String,
    /// Whether programs count too, as they do where the line's program is.
    programs: bool,
    /// Whether the files that a program hides count.
    hidden: bool,
}

impl Folder {
    /// The folder that the end of `line` is in, for a person at `home`,
    /// where commands start, and what the lines of [`Folder::read`] start
    /// with that go on from `line`.
    #[must_use]
    pub fn of(line: &str, home: &Path) -> Option<(Folder, String)> {
        let (before, word) = last_word(line)?;
        let (folder, name) = word.rsplit_once('/')?;
        let home = home.to_str()?.trim_end_matches('/');
        // Nothing in a line is expanded, so the home folder has its path.
        let shown = match folder.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{home}{rest}/"),
            _ => format!("{folder}/"),
        };
        let path = if shown.starts_with('/') { shown.clone() } else { format!("{home}/{shown}") };
        let before = before.trim_start();
        let folder = Folder {
            path,
            programs: before.is_empty(),
            before: format!("{before}{}", written(&shown)),
            hidden: name.starts_with('.'),
        };
        let start = format!("{}{}", folder.before, written(name));
        Some((folder, start))
    }

    /// The lines that go on into what is in it, in the order of their names.
    /// It waits for the disk, or for the network behind a folder, and is not
    /// for the thread that draws.
    #[must_use]
    pub fn read(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(&self.path) else { return Vec::new() };
        let entries = entries.flatten().take(FOLDER_MOST).filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let path = entry.path();
            let shown = !name.contains(char::is_control) && name.starts_with('.') == self.hidden;
            let end = match () {
                () if !shown => return None,
                () if path.is_dir() => "/",
                () if self.programs && runs(&path) => "",
                () => return None,
            };
            Some(format!("{}{}{end}", self.before, written(&name)))
        });
        let mut lines: Vec<String> = entries.collect();
        lines.sort();
        lines
    }
}

/// Something the box offers under its field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Offer {
    /// A command that ran.
    Ran(Ran),
    /// An app.
    App {
        /// Its launcher's ID.
        id: String,
        /// Its name.
        name: String,
    },
    /// A line that goes on from what is typed, to a program or a folder.
    Line(String),
}

impl Offer {
    /// The line it stands for, if it is no app.
    #[must_use]
    pub fn line(&self) -> Option<&str> {
        match self {
            Offer::Ran(Ran { line, .. }) | Offer::Line(line) => Some(line),
            Offer::App { .. } => None,
        }
    }

    /// Its words in the list.
    #[must_use]
    pub fn words(&self) -> &str {
        match self {
            Offer::App { name, .. } => name,
            Offer::Ran(Ran { line, .. }) | Offer::Line(line) => line,
        }
    }
}

/// What there is to offer.
#[derive(Clone, Copy, Debug)]
pub struct Known<'a> {
    /// The commands that ran.
    pub ran: &'a [Ran],
    /// The apps.
    pub apps: &'a Apps,
    /// The programs, once they are listed.
    pub programs: Option<&'a Programs>,
    /// The lines that [`Folder::read`] gave of the folder that was typed
    /// last, for a person at `home`.
    pub paths: &'a [String],
    /// The person's home folder.
    pub home: &'a Path,
    /// How the names of apps compare.
    pub language: &'a Language,
}

/// Whether the box could start `line` at all: it has words that need no
/// shell, and what a command may hold.
#[must_use]
pub fn may_be_run(line: &str) -> bool {
    nukesh::words(line).is_ok_and(|words| {
        !words.is_empty() && Command { folder: String::new(), words }.check().is_ok()
    })
}

impl Known<'_> {
    /// What the box offers for `line`: what ran before, then the apps, the
    /// programs and the paths that go on from it. An empty line has what ran
    /// alone.
    #[must_use]
    pub fn offers(&self, line: &str) -> Vec<Offer> {
        let line = line.trim_start();
        let ran = self.ran.iter().filter(|ran| ran.line.starts_with(line)).cloned();
        let mut offers: Vec<Offer> = ran.map(Offer::Ran).collect();
        if line.is_empty() {
            return offers;
        }
        let typed = self.language.plain(line);
        // At any word of the name, with the words behind it.
        let starts = |name: &str| {
            let mut words = name.match_indices(' ').map(|(at, _)| at).chain([0]);
            let from = |at: usize| self.language.plain(&name[at..]).starts_with(&typed);
            !typed.is_empty() && words.any(from)
        };
        let apps = self.apps.listed().filter(|app| starts(&app.launcher.name));
        offers.extend(apps.map(|app| Offer::App {
            id: app.launcher.id.clone(),
            name: app.launcher.name.clone(),
        }));
        let programs = self.programs.into_iter().flat_map(|programs| programs.from(line));
        let start = Folder::of(line, self.home).map(|(_, start)| start);
        let on = |path: &&str| start.as_deref().is_some_and(|start| path.starts_with(start));
        let paths = self.paths.iter().map(String::as_str).filter(on);
        let there: HashSet<String> =
            offers.iter().filter_map(Offer::line).map(str::to_owned).collect();
        let more = programs.chain(paths).filter(|more| *more != line && !there.contains(*more));
        offers.extend(more.take(OFFERS_MOST).map(|line| Offer::Line(line.to_owned())));
        offers.truncate(OFFERS_MOST);
        offers
    }

    /// The app that `line` names whole.
    fn app(&self, line: &str) -> Option<String> {
        let typed = self.language.plain(line.trim());
        let mut apps = self.apps.listed();
        let app = apps.find(|app| self.language.plain(&app.launcher.name) == typed);
        app.map(|app| app.launcher.id.clone())
    }
}

/// A command that the box asks to be started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// Which it is of those that the desk was asked for, from 1.
    pub number: u64,
    /// As it was typed.
    pub line: String,
    /// The folder it starts in and its words.
    pub command: Command,
    /// Whether it runs in a terminal that stays once it ended.
    pub terminal: bool,
    /// As whom.
    pub how: How,
    /// The box that asked for it.
    pub asker: Asker,
}

impl Asked {
    /// What its only word is the path of, for a person at `home`: a folder
    /// opens in the file manager, and starts no program.
    #[must_use]
    pub fn path(&self, home: &Path) -> Option<PathBuf> {
        let [word] = self.command.words.as_slice() else { return None };
        let below = match word.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => rest.trim_start_matches('/'),
            _ if word.contains('/') => word,
            _ => return None,
        };
        // Without a `.` in it or a slash at its end.
        Some(home.join(below).components().collect())
    }
}

/// The box that asked for a command, which is open for as long as it holds
/// the other end of this.
#[derive(Clone, Debug, Default)]
pub struct Asker(Weak<()>);

impl Asker {
    /// The box that holds `open`.
    #[must_use]
    pub fn of(open: &Arc<()>) -> Asker {
        Asker(Arc::downgrade(open))
    }

    /// Whether the box is still open.
    #[must_use]
    pub fn is_there(&self) -> bool {
        self.0.strong_count() > 0
    }
}

impl PartialEq for Asker {
    fn eq(&self, other: &Asker) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

impl Eq for Asker {}

/// What a line asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Wanted {
    /// Nothing: it is empty.
    Nothing,
    /// The app with this ID.
    App(String),
    /// These words, and whether their program only prints, so that it runs
    /// in a terminal.
    Command(Command, bool),
    /// Nothing yet: what it asks for is told by the list of programs, which
    /// is not there.
    Unlisted,
    /// Nothing that can be done, and why.
    Wrong(Text),
}

/// What the desk knows of the Run box.
#[derive(Debug)]
pub struct Runs {
    /// The commands that ran.
    pub history: History,
    /// The folder of the system's commands.
    commands: PathBuf,
    /// The programs, once they are listed.
    pub programs: Option<Arc<Programs>>,
    /// The names of the system's programs that open a window.
    windows: HashSet<String>,
    /// The IDs of the system's launchers by the names of the programs they
    /// are for.
    launchers: HashMap<String, String>,
    /// The system's launchers that open a window.
    opens: Vec<System>,
    /// The commands that are being started, by their request's number.
    starting: HashMap<u32, Asked>,
    /// The number of the last command, and what came of it once it is known.
    pub asked: u64,
    /// What came of it, once it is known.
    pub came: Option<Result<(), Text>>,
}

impl Runs {
    /// With the history in the home folder `home`, and what is wrong in it.
    #[must_use]
    pub fn new(home: &Path, commands: &Path) -> (Runs, Option<String>) {
        let (history, wrong) = History::load(home.join(PERSONAL));
        let runs = Runs {
            history,
            commands: commands.to_owned(),
            programs: None,
            windows: HashSet::new(),
            launchers: HashMap::new(),
            opens: Vec::new(),
            starting: HashMap::new(),
            asked: 0,
            came: None,
        };
        (runs, wrong)
    }

    /// The system's launchers are `system`.
    pub fn list(&mut self, system: &[System]) {
        let opens = system.iter().filter(|system| !system.launcher.terminal);
        self.opens = opens.cloned().collect();
        let name = |path: &str| path.rsplit('/').next().unwrap_or_default().to_owned();
        self.windows = self.opens.iter().map(|system| name(&system.program)).collect();
        // One that runs a command again and again is for that command, which
        // is the last whole path among its words.
        let of = |system: &System| {
            let paths = system.arguments.iter().rev().find(|word| word.starts_with('/'));
            (name(paths.unwrap_or(&system.program)), system.launcher.id.clone())
        };
        self.launchers = system.iter().map(of).collect();
    }

    /// The launcher of the system's that is for the program of `line`, whose
    /// icon the line has.
    #[must_use]
    pub fn launcher_of(&self, line: &str) -> Option<&str> {
        let program = line.split_whitespace().next()?;
        self.launchers.get(program.rsplit('/').next()?).map(String::as_str)
    }

    /// The launcher of the system's that starts just what `asked` does, and
    /// its page if the command names one. What a launcher started shows as
    /// its app, and what a command started as a program that nobody knows
    /// (ADR 1200), as all do that run as the administrator.
    #[must_use]
    pub fn launch_of(&self, asked: &Asked) -> Option<(String, Option<String>)> {
        if asked.terminal || asked.how != How::Person || !asked.command.folder.is_empty() {
            return None;
        }
        let (program, arguments) = asked.command.words.split_first()?;
        let named = self.programs.as_ref().and_then(|programs| programs.0.get(program));
        // A program of the person's own may have the name of the system's.
        let path = if named == Some(&true) { self.commands.join(program) } else { program.into() };
        let command = [&[path.to_str()?.to_owned()], arguments].concat();
        let page = (!arguments.is_empty()).then(|| arguments.join("/"));
        let starts = |system: &System, page: Option<&str>| {
            system.command(page).is_some_and(|starts| starts == command)
        };
        self.opens.iter().find_map(|system| {
            let id = || system.launcher.id.clone();
            if starts(system, None) {
                return Some((id(), None));
            }
            page.clone().filter(|page| starts(system, Some(page))).map(|page| (id(), Some(page)))
        })
    }

    /// What `line` asks for. A name that starts nothing is found here, so
    /// that the box says it at once; what is wrong with a path, the service
    /// that starts it says.
    #[must_use]
    pub fn wanted(&self, line: &str, known: &Known<'_>) -> Wanted {
        let words = match nukesh::words(line) {
            Ok(words) if words.is_empty() => return Wanted::Nothing,
            Ok(words) => words,
            Err(NotWords::Open(quote)) => {
                return Wanted::Wrong(t!("run-open", quote = quote.to_string()));
            }
            Err(NotWords::Shell) => return Wanted::Wrong(t!("run-shell")),
        };
        let Some(programs) = known.programs else { return Wanted::Unlisted };
        let program = words[0].clone();
        let found = programs.0.get(&program);
        if found.is_none() && !program.contains('/') && program != "~" {
            return known.app(line).map_or_else(
                || Wanted::Wrong(t!("run-not-there", program = Text::data(&program))),
                Wanted::App,
            );
        }
        // A command of the system's by its path is the one that its name
        // starts.
        let by_path = Path::new(&program).strip_prefix(&self.commands).ok();
        let by_path = by_path.and_then(Path::to_str).filter(|name| !name.contains('/'));
        let of_system = match by_path {
            Some(name) => programs.0.contains_key(name),
            None => found == Some(&true),
        };
        let prints = of_system && !self.windows.contains(by_path.unwrap_or(&program));
        let command = Command { folder: String::new(), words };
        match command.check() {
            Ok(()) => Wanted::Command(command, prints),
            Err(why) => Wanted::Wrong(Text::data(why)),
        }
    }

    /// `asked` is being started by the request `token`.
    pub fn starts(&mut self, token: u32, asked: Asked) {
        (self.asked, self.came) = (asked.number, None);
        self.starting.insert(token, asked);
    }

    /// Whether the request `token` is of a box that closed since it asked.
    #[must_use]
    pub fn is_left(&self, token: u32) -> bool {
        self.starting.get(&token).is_some_and(|asked| !asked.asker.is_there())
    }

    /// The request `token` was answered at `at`, with why it was refused if
    /// it was. Says whether it was one of the box's, and whether the history
    /// is another by it.
    pub fn answered(&mut self, token: u32, refused: Option<&str>, at: u64) -> (bool, bool) {
        let Some(asked) = self.starting.remove(&token) else { return (false, false) };
        if asked.number == self.asked {
            self.came = Some(refused.map_or(Ok(()), |why| Err(Text::data(why))));
        }
        (true, refused.is_none() && self.history.add(&asked.line, at))
    }
}

/// The field with what is offered under it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    line: String,
    offers: Vec<Offer>,
    chosen: Option<usize>,
    /// Why what was asked last was not done, until something else is typed.
    pub wrong: Option<Text>,
}

impl Field {
    /// What is typed.
    #[must_use]
    pub fn line(&self) -> &str {
        &self.line
    }

    /// What is offered.
    #[must_use]
    pub fn offers(&self) -> &[Offer] {
        &self.offers
    }

    /// Which of it the arrows went to.
    #[must_use]
    pub fn chosen(&self) -> Option<usize> {
        self.chosen
    }

    /// The person typed `line`.
    pub fn typed(&mut self, line: &str, known: &Known<'_>) {
        // A text of several lines, pasted, is one command.
        self.line = line.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        (self.wrong, self.chosen) = (None, None);
        self.offers = known.offers(&self.line);
    }

    /// Something else is known.
    pub fn refresh(&mut self, known: &Known<'_>) {
        let chosen = self.chosen.and_then(|at| self.offers.get(at)).cloned();
        self.offers = known.offers(&self.line);
        self.chosen = self.offers.iter().position(|offer| Some(offer) == chosen.as_ref());
    }

    /// An arrow was pressed, down or up. Above the first is the field.
    pub fn step(&mut self, down: bool) {
        let last = self.offers.len().checked_sub(1);
        self.chosen = match (self.chosen, down) {
            (None, true) => last.map(|_| 0),
            (None, false) => last,
            (Some(at), true) => last.map(|last| (at + 1).min(last)),
            (Some(at), false) => at.checked_sub(1),
        };
    }

    /// The line that Tab makes of what is typed: the chosen one, or the
    /// first that goes on from it. A space before it, with which it is not
    /// kept, stays.
    #[must_use]
    pub fn completed(&self) -> Option<String> {
        let typed = self.line.trim_start();
        let other = |line: &&str| *line != typed;
        let line = match self.chosen {
            Some(at) => self.offers.get(at)?.line().filter(other),
            None if typed.is_empty() => None,
            None => self.offers.iter().filter_map(Offer::line).find(other),
        };
        let space = &self.line[..self.line.len() - typed.len()];
        line.map(|line| format!("{space}{line}"))
    }

    /// What Enter goes by: the chosen offer, or what is typed.
    #[must_use]
    pub fn picked(&self) -> Option<&Offer> {
        self.chosen.and_then(|at| self.offers.get(at))
    }
}

#[cfg(test)]
mod tests;
