// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which program each process is of, what people call it, and whose it is.
//!
//! Whose a process is says its resource domain, which no program chooses
//! (ADR 0630): `services/NAME`, `people/NAME`, and the two that authd(8)
//! makes beside a person's, `people/=screen-NAME` for the desktop and
//! `people/=system-NAME` for the system's own programs that work for them.
//! What it is called says the bundle's sealed folder or the launcher in the
//! sealed image, by the path of its program. A process deeper in a person's
//! domain runs in a container or as a Linux program, where paths are its own
//! to choose, so it is only ever called by its file name.
//!
//! A name is a program's own to choose too, so of two programs that would show
//! alike each has its folder with it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use dukui::image::Image;
use dukui::prelude::*;
use manifest::bundle;

use crate::read::{self, Process, Sources};

/// Where the system's programs are.
const COMMANDS: &str = "/system/commands/";

/// The program of the system's that is many.
const MANY: &str = "/system/commands/coreutils";

/// The most bytes of an icon, and the pixels it is drawn in: the largest that
/// the window shows, at twice the size.
const ICON_MOST: u64 = 1024 * 1024;
const PIXELS: u16 = 96;

/// The most characters of a name that a program gave itself.
const NAME_MOST: usize = 60;

/// The most programs that are told apart. The rest are one.
const PROGRAMS_MOST: usize = 4000;

/// How many programs that ended are still known, by the number they had.
const ENDED_MOST: usize = 1000;

/// A program, by a number that this window gave it and gives no other.
#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProgramId(pub u32);

/// What tells one program from another.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    /// A bundle, by its folder.
    App(PathBuf),
    /// A program of the person's session, by its path or else its name.
    Mine(String),
    /// One in a container of the person's or for Linux, by its name.
    Boxed(String),
    Service(String),
    /// A program of the system's that is no service.
    System(String),
    /// What draws the desktop.
    Desktop,
    /// All programs of other people.
    Others,
    /// More than are told apart.
    Rest,
}

/// What a program is called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Called {
    /// By this name.
    Plain(String),
    /// By a name that a program of the system's has, so with its folder.
    In(String, String),
    /// The service of this name.
    Service(String),
    Desktop,
    Others,
    Rest,
}

impl Called {
    /// The words that show it.
    pub fn words(&self) -> Text {
        let shown = |name: &str| format::file_name(name).into_owned();
        match self {
            Called::Plain(name) => Text::data(&shown(name)),
            Called::In(name, folder) => {
                t!("monitor-named-in", name = shown(name), folder = shown(folder))
            }
            Called::Service(name) => t!("monitor-named-service", name = shown(name)),
            Called::Desktop => t!("monitor-named-desktop"),
            Called::Others => t!("monitor-named-others"),
            Called::Rest => t!("monitor-named-rest"),
        }
    }
}

/// A program and its processes at one moment.
#[derive(Clone, Debug)]
pub struct Program {
    pub id: ProgramId,
    pub called: Called,
    pub icon: Option<Image>,
    /// Whether it is the person's own, which they may pause: not the desktop,
    /// a service, a program of the system's that others rest on, or this
    /// window and what it runs in.
    pub own: bool,
    /// Whether all of it stands still by a signal, and whether some of it
    /// does.
    pub paused: bool,
    pub partly_paused: bool,
    /// Its processes, the oldest first.
    pub processes: Vec<u64>,
}

impl Program {
    /// Whether it is the person's own and stands still, so that they can have
    /// it go on.
    pub fn is_paused(&self) -> bool {
        self.own && self.paused
    }

    /// Whether any of it stands still and may go on: a shell that was paused
    /// has another one started beside it.
    pub fn may_go_on(&self) -> bool {
        self.own && self.partly_paused
    }
}

/// What is known of a program for as long as the window is there.
#[derive(Clone, Debug)]
struct Known {
    id: ProgramId,
    called: Called,
    icon: Option<Image>,
    /// Whether it is a bundle or has a launcher.
    launched: bool,
    /// The folder of its program, and the words that show it, in small
    /// letters, to compare them with others'.
    folder: String,
    words: String,
    /// The look that it was last seen in.
    seen: u64,
}

/// Tells the programs apart.
#[derive(Debug)]
pub struct Programs {
    /// The launchers of the system's programs, by the path of the program.
    launchers: HashMap<String, launchers::Launcher>,
    applications: Vec<PathBuf>,
    /// The number of this process.
    own: u64,
    known: HashMap<Key, Known>,
    /// How many programs were ever known: each has its number for good.
    numbers: u32,
    /// How many looks were taken.
    looks: u64,
}

/// The parts of a person's domain: their name, what stands before it, and
/// whether the process is in a domain of its own below.
fn person(domain: &str) -> Option<(&str, &str, bool)> {
    let whole = domain.strip_prefix("people/")?;
    let (first, boxed) = whole.split_once('/').map_or((whole, false), |(first, _)| (first, true));
    let apart = first.strip_prefix('=').and_then(|first| first.split_once('-'));
    let (before, name) = apart.unwrap_or(("", first));
    Some((before, name, boxed))
}

impl Programs {
    pub fn new(from: &Sources) -> Programs {
        let (all, passed) = launchers::system(&from.launchers);
        for why in passed {
            eprintln!("monitor: {why}");
        }
        // Of two launchers of one program the first that menus list counts.
        let mut launchers = HashMap::new();
        for system in all.iter().filter(|system| system.launcher.listed).chain(&all) {
            launchers.entry(system.program.clone()).or_insert_with(|| system.launcher.clone());
        }
        Programs {
            launchers,
            applications: from.applications.clone(),
            own: from.own,
            known: HashMap::new(),
            numbers: 0,
            looks: 0,
        }
    }

    /// The program that each of `processes` is of, and the programs.
    pub fn sort(&mut self, processes: &[Process]) -> (HashMap<u64, ProgramId>, Vec<Program>) {
        let by_number: HashMap<u64, &Process> = processes.iter().map(|p| (p.number, p)).collect();
        // This process and all above it, which would stop with it.
        let above = std::iter::successors(by_number.get(&self.own), |p| by_number.get(&p.parent));
        let above: Vec<&Process> = above.copied().take(64).collect();
        let me = above.first().and_then(|own| person(&own.domain)).map(|(_, name, _)| name);
        let account = above.first().map(|own| own.user);
        let above: HashSet<u64> = above.iter().map(|process| process.number).collect();

        let mut of = HashMap::with_capacity(processes.len());
        let mut programs: HashMap<ProgramId, Program> = HashMap::new();
        self.looks += 1;
        self.forget();
        // One that has ended uses nothing, and no signal reaches it.
        let mut oldest: Vec<&Process> = processes.iter().filter(|p| !p.zombie).collect();
        oldest.sort_unstable_by_key(|process| (process.started_ns, process.number));
        for process in oldest {
            let key = self.key(process, me);
            let mine = matches!(key, Key::App(_) | Key::Mine(_) | Key::Boxed(_));
            let known = self.known(key);
            // A command of the system's with no terminal and no launcher is
            // a part of the session, such as the screen reader.
            let systems = process.program.as_deref().is_some_and(|p| p.starts_with(COMMANDS));
            // One that runs as the administrator is not theirs to signal.
            let own = mine
                && known.called != Called::Rest
                && Some(process.user) == account
                && !above.contains(&process.number)
                && (known.launched || !systems || process.terminal);
            of.insert(process.number, known.id);
            let program = programs.entry(known.id).or_insert_with(|| Program {
                id: known.id,
                called: known.called.clone(),
                icon: known.icon.clone(),
                own: true,
                paused: true,
                partly_paused: false,
                processes: Vec::new(),
            });
            program.own &= own;
            program.paused &= process.stopped;
            program.partly_paused |= process.stopped;
            program.processes.push(process.number);
        }
        let mut programs: Vec<Program> = programs.into_values().collect();
        self.tell_apart(&mut programs);
        (of, programs)
    }

    /// Gives each of `programs` whose name another one has its folder too.
    fn tell_apart(&self, programs: &mut [Program]) {
        let known: HashMap<ProgramId, &Known> =
            self.known.values().map(|known| (known.id, known)).collect();
        let mut alike: HashMap<&str, usize> = HashMap::new();
        for words in programs.iter().filter_map(|program| known.get(&program.id)) {
            *alike.entry(&words.words).or_default() += 1;
        }
        for program in programs {
            let Some(known) = known.get(&program.id) else { continue };
            if let Called::Plain(name) = &program.called
                && alike.get(known.words.as_str()).is_some_and(|&count| count > 1)
            {
                program.called = Called::In(name.clone(), known.folder.clone());
            }
        }
    }

    /// Lets go of the programs that ended first, when many did: a computer
    /// that builds software runs thousands of programs in a day.
    fn forget(&mut self) {
        let last = self.looks.saturating_sub(1);
        let mut ended: Vec<u64> =
            self.known.values().map(|known| known.seen).filter(|&seen| seen < last).collect();
        if ended.len() <= ENDED_MOST {
            return;
        }
        ended.sort_unstable();
        let until = ended[ended.len() - ENDED_MOST / 2];
        self.known.retain(|_, known| known.seen >= until);
    }

    /// What tells the program of `process` from the others, for the person
    /// `me`.
    fn key(&self, process: &Process, me: Option<&str>) -> Key {
        let path_or_name = || match &process.program {
            // One file is all of coreutils(1), and a process of it is named
            // as the link that it was started by. The name of a program with
            // a launcher is not taken from it.
            Some(program) if program == MANY => {
                let link = format!("{COMMANDS}{}", process.name);
                if self.launchers.contains_key(&link) { program.clone() } else { link }
            }
            Some(program) => program.clone(),
            None => process.name.clone(),
        };
        if let Some(service) = process.domain.strip_prefix("services/") {
            let name = service.split('/').next().unwrap_or(service);
            return Key::Service(name.to_owned());
        }
        match person(&process.domain) {
            Some((_, name, _)) if Some(name) != me => Key::Others,
            Some(("screen", _, _)) => Key::Desktop,
            Some(("", _, true)) => Key::Boxed(process.name.clone()),
            Some(("", _, false)) => {
                let program = path_or_name();
                match self.applications.iter().find_map(|all| folder_in(all, &program)) {
                    Some(folder) => Key::App(folder),
                    None => Key::Mine(program),
                }
            }
            _ => Key::System(path_or_name()),
        }
    }

    fn known(&mut self, key: Key) -> Known {
        let looks = self.looks;
        let many = self.known.len() >= PROGRAMS_MOST && !self.known.contains_key(&key);
        let key = if many { Key::Rest } else { key };
        if let Some(known) = self.known.get_mut(&key) {
            known.seen = looks;
            return known.clone();
        }
        let id = ProgramId(self.numbers);
        self.numbers = self.numbers.saturating_add(1);
        let mut made = self.look_up(id, &key);
        made.words = format::in_words(&made.called.words()).to_lowercase();
        made.seen = looks;
        self.known.entry(key).or_insert(made).clone()
    }

    fn look_up(&self, id: ProgramId, key: &Key) -> Known {
        let words = String::new;
        let plain = |called| Known {
            id,
            called,
            icon: None,
            launched: false,
            folder: words(),
            words: words(),
            seen: 0,
        };
        match key {
            Key::App(folder) => {
                let app = app(folder);
                let short = || folder.file_name().unwrap_or_default().to_string_lossy();
                let (name, icon) = app.unwrap_or_else(|| (short().into_owned(), None));
                let called = self.called(&name, folder);
                let folder = folder.display().to_string();
                Known { icon, launched: true, folder, ..plain(called) }
            }
            Key::Mine(program) | Key::System(program) => match self.launchers.get(program) {
                Some(launcher) => Known {
                    icon: icon(Path::new(&launcher.icon)),
                    launched: true,
                    folder: COMMANDS.trim_end_matches('/').to_owned(),
                    ..plain(Called::Plain(launcher.name.clone()))
                },
                None => {
                    let path = Path::new(program);
                    let name = path
                        .file_name()
                        .map_or(program.as_str().into(), |name| name.to_string_lossy());
                    let folder = path.parent().unwrap_or(path);
                    let called = self.called(&name, folder);
                    Known { folder: folder.display().to_string(), ..plain(called) }
                }
            },
            Key::Boxed(name) => plain(self.called(name, Path::new(""))),
            Key::Service(name) => plain(Called::Service(name.clone())),
            Key::Desktop => plain(Called::Desktop),
            Key::Others => plain(Called::Others),
            Key::Rest => plain(Called::Rest),
        }
    }

    /// What a program of `folder` that calls itself `name` is called: with
    /// its folder where a program of the system's has that name.
    fn called(&self, name: &str, folder: &Path) -> Called {
        let name: String = name.chars().take(NAME_MOST).collect();
        let like =
            |other: &launchers::Launcher| other.name.to_lowercase() == name.trim().to_lowercase();
        if self.launchers.values().any(like) {
            Called::In(name, folder.display().to_string())
        } else {
            Called::Plain(name)
        }
    }
}

/// The folder of the bundle in `all` that `program` is of.
fn folder_in(all: &Path, program: &str) -> Option<PathBuf> {
    let mut parts = Path::new(program).strip_prefix(all).ok()?.components();
    let folder = parts.next()?;
    // `commands` holds links to the runner and no bundle, and a path that
    // climbs out leads anywhere.
    let climbs = parts.clone().any(|part| !matches!(part, std::path::Component::Normal(_)));
    let bundles = folder.as_os_str() != "commands" && parts.next().is_some() && !climbs;
    bundles.then(|| all.join(folder))
}

/// The name and the icon of the bundle in `folder`, as its manifest has
/// them.
fn app(folder: &Path) -> Option<(String, Option<Image>)> {
    let text = read::text(&folder.join("manifest.json"))?;
    let manifest = bundle::from_json(&text).ok()?;
    let icon = manifest.icon.and_then(|file| icon(&folder.join(file.to_string())));
    Some((manifest.name.to_string(), icon))
}

fn icon(file: &Path) -> Option<Image> {
    let bytes = read::bytes(file, ICON_MOST)?;
    Image::decode_within(&bytes, PIXELS, PIXELS).ok()
}
