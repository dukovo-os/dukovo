// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The settings as every page shows and changes them: desktop.json(5),
//! windowd.json(5) and files.json(5), the system's with the person's over
//! them, watched, so that a change made elsewhere shows at once.
//!
//! A change shows as soon as it is made. It is written on another thread,
//! one after the other. A slider that is dragged writes its number while it
//! moves, at most once in [`PACE`], so that whatever watches the file
//! follows it, and the number it ends on is always written. While the disk
//! is slow, the write that waits takes the newest number.
//!
//! The files are read on other threads too: the one that writes reads them
//! after each write, so that what shows is what they hold, also when one
//! could not be written; why it could not is in [`Store::trouble`], which
//! the window shows once. Only the first reading, before there is anything
//! to draw, is on the thread that draws.
//!
//! Each change is noted with who made it (`settings_file::lately`), and
//! [`crate::changed`] lists the notes. A change that shows in the files and
//! that nobody noted after a moment is noted as nobody's: it is not guessed
//! who made it.
//!
//! A page has nothing to do with any of this: a row sends
//! [`StoreCommand::Set`], and a page's own element [`StoreCommand::Edit`].

use std::collections::VecDeque;
use std::io::{self, BufReader, Write as _};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, SystemTime};

use dukui::prelude::*;
use dukui::{Attributes, ModelCommands, Sender};
use launchers::adds::Adds;
use launchers::own::{self, Own};
use launchers::{Launcher, mark_of};
use serde_json::{Value, json};
use settings_file::desktop::{AreaIcon, Desktop, Whose};
use settings_file::lately::{self, Lately, Who};
use settings_file::windows::Windows;
use settings_file::{Change, Watched, read};
use sysapi::deadline::Deadline;
use sysapi::poll::{PollFd, poll};
use sysapi::time::monotonic_ns;

use crate::change::{self, Does, Edit, Write};
use crate::computer::Computer;
use crate::key::{File, Files, Held, Key};
use crate::machine::Machine;

/// The least time from one write of a number to the next: a drag looks
/// smooth to whatever follows the file, and the disk has ten writes a
/// second at the most.
const PACE: Duration = Duration::from_millis(100);

/// The color filter, and whether it is on, which quick settings and the
/// desktop's keys turn.
pub(crate) const FILTER: Key = Key::Windows("colors.filter");
pub(crate) const FILTERS_ON: Key = Key::Windows("colors.on");

/// A row's change of a key.
#[derive(Clone, Debug, PartialEq)]
pub struct Changes {
    /// The key.
    pub key: Key,
    /// The row's words, which its control has for a name.
    pub label: Text,
    /// Why the row cannot be changed for now, if it cannot.
    pub dimmed: Option<Text>,
    /// What the key is to be.
    pub value: Value,
    /// Whether a number is shown as the hundredths of a whole.
    pub percent: bool,
    /// The sum that a whole number is taken from, for a slider that has its
    /// most at the left.
    pub mirror: Option<u32>,
}

/// An app that can start at a sign-in or by a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    /// Its launcher's ID.
    pub id: String,
    /// The name by which the settings keep what the person said of it
    /// ([`Launcher::said_id`]).
    pub said: String,
    /// What the menus call it.
    pub name: String,
    /// The file of its icon, as its launcher has it: empty when it has none.
    pub icon: String,
    /// The other ways to start it.
    pub tasks: Vec<launchers::Task>,
    /// Whether it is one of the person's own.
    pub own: bool,
    /// Whether another app added it (ADR 1408).
    pub added: bool,
}

impl App {
    /// Whether it runs from its developer's folder, as an app in the making
    /// does.
    #[must_use]
    pub fn is_developed(&self) -> bool {
        !self.own && launchers::is_developed(&self.id)
    }
}

/// What an installed app added to the menus.
#[derive(Clone, Debug, PartialEq)]
pub struct Added {
    /// Its launcher's ID.
    pub id: String,
    /// What the app that added it calls it.
    pub name: String,
    /// The file of its icon, as bundled names it.
    pub icon: String,
    /// What people call the app that added it.
    pub by: String,
}

/// The pixels across that the icon of an app is drawn at: a row's on a screen
/// of three pixels to the point.
const ICON_PIXELS: u16 = 84;

/// The most apps listed: more than any person installs.
const APPS_MOST: usize = 1024;

/// The most bytes of the file of the startup times.
const TIMES_MOST: u64 = 16 * 1024;

/// A share of a whole, 0 to 1, as the hundredths that a file has.
pub(crate) fn hundredths(share: f64) -> Value {
    json!((share.clamp(0.0, 1.0) * 100.0).round() as u32)
}

/// `number` as a file has it: with four digits after the point at the most,
/// not with what is left over of adding tenths.
pub(crate) fn rounded(number: f64) -> Value {
    json!((number * 1e4).round() / 1e4)
}

/// What is done with the settings.
#[derive(Clone, Debug, PartialEq)]
pub enum StoreCommand {
    /// Sets a key.
    Set(Changes),
    /// A box for a key of words, ticked or not: sets the first word or the
    /// second.
    Tick(Changes, [&'static str; 2], bool),
    /// Changes a list, or another value in a part, from what the file has
    /// by then.
    Edit(Key, Edit),
    /// Changes several keys, those of one file in one write, so that no
    /// program reads the file with one of them changed and another not.
    /// None is changed if one is fixed.
    EditAll(Vec<(Key, Edit)>),
    /// Puts each key back as it was built: gives it the value here, or takes
    /// the person's out.
    Reset(Vec<(Key, Option<Value>)>),
    /// Gives the keys of the last [`StoreCommand::Reset`] what they were
    /// before it.
    Undo,
    /// Takes the person's value of each key out, so that the system's holds.
    TakeOut(Vec<Key>),
    /// The names of the screens that are plugged in, as the settings files
    /// name them; none where they cannot be asked for.
    Plugged(Option<Vec<String>>),
    /// Writes the file of a launcher of the person's own.
    WriteOwn(Box<Own>),
    /// Removes the file of the launcher of this name.
    RemoveOwn(String),
    /// Has the page that opens go to this one of what it has: the row of a
    /// launcher of the person's own, or a desktop's picture.
    Point(Option<String>),
    /// The apps that are installed may be others: has bundled list them.
    List,
    /// bundled listed the apps that are installed, or did not answer.
    Listed(Option<Vec<Launcher>>),
    /// bundled said what the installed apps add to the system, or did not
    /// answer.
    Adds(Vec<Adds>),
    /// There is no going back to before the last reset.
    Settle,
    /// The person read why something was not written.
    Dismiss,
    /// The app started.
    Begin,
    /// The files are to be looked at.
    Look,
    /// The time at which the next number is written may have come.
    Paced,
    /// A change was written, or was not, and why, and what the files hold
    /// after it.
    Wrote(File, Result<Option<Change>, String>, Box<OnDisk>),
    /// The files were read, as they were when this many changes and
    /// readings had been.
    Read(u64, Box<OnDisk>),
    /// What nobody noted of the files is to be noted, as whoever changed them
    /// had time to do it.
    Find,
    /// It was, or there was nothing, and these are the notes.
    Noted(Lately),
    /// Puts back the changes with these numbers for the person.
    PutBack(Vec<u64>),
    /// They were put back, or some were not, or why none was.
    WentBack(Result<lately::PutBack, String>),
    /// The files were written for an AI client as this many changes and
    /// readings had been, and hold this.
    Heard(u64, Box<OnDisk>),
    /// An AI client leads the person to this row of this page.
    Lead(&'static str, &'static str),
    /// The window is there.
    Arrived,
}

impl Commands for StoreCommand {
    fn id(&self) -> &'static str {
        match self {
            StoreCommand::Set(_) => "store.set",
            StoreCommand::Tick(..) => "store.tick",
            StoreCommand::Edit(..) => "store.edit",
            StoreCommand::EditAll(..) => "store.edit-all",
            StoreCommand::Reset(_) => "store.reset",
            StoreCommand::Undo => "store.undo",
            StoreCommand::TakeOut(_) => "store.take-out",
            StoreCommand::Plugged(_) => "store.plugged",
            StoreCommand::WriteOwn(_) => "store.write-own",
            StoreCommand::RemoveOwn(_) => "store.remove-own",
            StoreCommand::Point(_) => "store.point",
            StoreCommand::List => "store.list",
            StoreCommand::Listed(_) => "store.listed",
            StoreCommand::Adds(_) => "store.adds",
            StoreCommand::Settle => "store.settle",
            StoreCommand::Dismiss => "store.dismiss",
            StoreCommand::Begin => "store.begin",
            StoreCommand::Look => "store.look",
            StoreCommand::Paced => "store.paced",
            StoreCommand::Wrote(..) => "store.wrote",
            StoreCommand::Read(..) => "store.read",
            StoreCommand::Find => "store.find",
            StoreCommand::Noted(_) => "store.noted",
            StoreCommand::PutBack(_) => "store.put-back",
            StoreCommand::WentBack(_) => "store.went-back",
            StoreCommand::Heard(..) => "store.heard",
            StoreCommand::Lead(..) => "store.lead",
            StoreCommand::Arrived => "store.arrived",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        match self {
            StoreCommand::Set(changes) | StoreCommand::Tick(changes, ..) => {
                Some(changes.label.clone())
            }
            StoreCommand::Undo => Some(t!("undo")),
            StoreCommand::PutBack(_) => Some(t!("lately-put-back")),
            StoreCommand::Dismiss => Some(t!("dismiss")),
            _ => None,
        }
    }
}

impl ModelCommands for StoreCommand {
    type Model = Store;
}

impl StoreCommand {
    /// This with `make` the value it sets.
    fn valued(self, make: impl FnOnce(&Changes) -> Value) -> StoreCommand {
        match self {
            StoreCommand::Set(changes) => {
                let value = make(&changes);
                StoreCommand::Set(Changes { value, ..changes })
            }
            other => other,
        }
    }
}

impl SetsValue<bool> for StoreCommand {
    fn with_value(self, value: bool) -> StoreCommand {
        match self {
            StoreCommand::Tick(changes, words, _) => StoreCommand::Tick(changes, words, value),
            other => other.valued(|_| json!(value)),
        }
    }
}

impl SetsValue<u32> for StoreCommand {
    fn with_value(self, value: u32) -> StoreCommand {
        self.valued(|changes| json!(changes.mirror.map_or(value, |sum| sum.saturating_sub(value))))
    }
}

impl SetsValue<f64> for StoreCommand {
    fn with_value(self, value: f64) -> StoreCommand {
        self.valued(|changes| {
            if changes.percent {
                hundredths(value)
            } else if changes.key.name().ends_with("_ms") {
                // Shown in seconds.
                json!((value * 1000.0).round() as u32)
            } else {
                rounded(value)
            }
        })
    }
}

impl SetsValue<String> for StoreCommand {
    fn with_value(self, value: String) -> StoreCommand {
        self.valued(|changes| changes.key.value_of(&value))
    }
}

/// What the thread that waits on the files waits for.
struct Waited {
    file: OwnedFd,
    due: Option<u64>,
}

/// The change that is being written. The thread that writes holds it
/// meanwhile, so that the store's end waits for it.
type Doing = Arc<Mutex<Option<Write>>>;

/// What the files hold, as a thread read them.
#[derive(Clone, Debug, PartialEq)]
pub struct OnDisk {
    /// The system's files, in the order of [`File::ALL`].
    system: [Option<String>; File::ALL.len()],
    /// The person's.
    personal: [Option<String>; File::ALL.len()],
    own: Vec<Own>,
    /// The launchers of the system's folder.
    system_apps: Vec<Launcher>,
    times: Vec<(String, u64)>,
    /// What was changed lately, and by whom.
    lately: Lately,
}

impl OnDisk {
    /// Reads every file. It waits for the disk.
    pub(crate) fn of(files: &Files) -> OnDisk {
        // What cannot be read is as if it were not there. The program that
        // the file is for says it in the system's log, and a change of it
        // here says why it cannot be made.
        let text = |path| read(path).ok().flatten();
        let times = settings_file::read_within(&files.times, TIMES_MOST).ok().flatten();
        let times: Option<std::collections::BTreeMap<String, u64>> =
            times.and_then(|text| serde_json::from_str(&text).ok());
        let personal = File::ALL.map(|file| text(files.personal(file)));
        OnDisk {
            system: File::ALL.map(|file| text(files.system(file))),
            personal,
            // After the files, since whoever writes one notes it then.
            lately: Lately::read(&files.home).unwrap_or_default(),
            // What is wrong in a launcher's file the desktop logs.
            own: own::read(&files.launchers.0).0,
            system_apps: {
                let (system, _) = launchers::system(&files.launchers.1);
                system.into_iter().map(|system| system.launcher).collect()
            },
            times: times.into_iter().flatten().collect(),
        }
    }
}

/// What the keys of a reset were before it, which undoing it gives back.
struct Before {
    keys: Vec<(Key, Option<Value>)>,
    /// Whether the reset is in the files. Until it is, nothing says that
    /// the page was put back.
    written: bool,
}

/// The one model of the app: every setting, and what is on its way to the
/// files.
pub struct Store {
    files: Files,
    /// The settings of the system's files alone.
    built: Arc<Held>,
    /// The person's files as they are once every change is written.
    texts: [Option<String>; File::ALL.len()],
    /// The settings of both, as they show.
    held: Held,
    /// The number that a slider was moved to last, until it is its turn to
    /// be written.
    paced: Option<Write>,
    /// Before when no further number is written.
    turn: Option<DateTime>,
    waiting: VecDeque<Write>,
    doing: Doing,
    /// Whether a write was begun whose end was not told.
    writing: bool,
    before: Option<Before>,
    /// How many resets reached the files.
    put_backs: u64,
    /// Counts the changes made here and the readings taken, so that a
    /// reading older than what shows is not taken.
    stamp: u64,
    /// Whether a thread reads the files for a change made elsewhere.
    reading: bool,
    /// Whether such a change is still to be read.
    stale: bool,
    trouble: Option<Text>,
    follows: bool,
    watched: Watched,
    own: Vec<Own>,
    /// The launchers of the system's folder.
    system_apps: Vec<Launcher>,
    bundles: Vec<Launcher>,
    /// What the installed apps add to the system.
    adds: Vec<Adds>,
    /// The names of the screens that are plugged in, once a page asked.
    plugged: Option<Vec<String>>,
    /// Whether bundled answered, once it was asked.
    answered: Option<bool>,
    times: Vec<(String, u64)>,
    /// What the page that opened is to go to, until it did.
    show: Option<String>,
    /// Lets the thread that waits on the files wait again.
    looked: Option<mpsc::Sender<Waited>>,
    /// What the computer has to point with, as it was when the window
    /// opened.
    machine: Machine,
    /// The icons that the notification area has here, as the machine was
    /// when the window opened.
    area_icons: Vec<AreaIcon>,
    /// What was changed lately, and by whom.
    lately: Lately,
    /// What the files held before a change that no note told of yet, and
    /// until when whoever made it has time to note it.
    unnoted: Option<Unnoted>,
    /// The page and the row that a client leads the person to, until the
    /// window is there.
    led: Option<(&'static str, &'static str)>,
}

/// What the person's files held, in the order of [`File::ALL`], before a
/// change that nobody noted.
struct Unnoted {
    until: DateTime,
    before: [Option<String>; File::ALL.len()],
}

/// How long whoever changed a file has to note it. A program does so right
/// after it wrote the file, also on a slow disk.
const NOTED_WITHIN: Duration = Duration::from_secs(3);

fn locked(doing: &Doing) -> MutexGuard<'_, Option<Write>> {
    doing.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Store {
    /// The settings of `files`. It follows them if `follows`; a test tells
    /// it itself when to look.
    #[must_use]
    pub fn new(files: Files, follows: bool) -> Store {
        // Watched first, so that a change before they are read is heard.
        let paths =
            File::ALL.into_iter().flat_map(|file| [files.system(file), files.personal(file)]);
        let lately = Lately::file(&files.home);
        let mut watched = Watched::new(paths.chain([files.times.as_path(), &lately]), []);
        watched.watch_folder(&files.launchers.0);
        let mut store = Store {
            built: Arc::default(),
            texts: File::ALL.map(|_| None),
            held: Held::default(),
            paced: None,
            turn: None,
            waiting: VecDeque::new(),
            doing: Doing::default(),
            writing: false,
            before: None,
            put_backs: 0,
            stamp: 0,
            reading: false,
            stale: false,
            trouble: None,
            follows,
            watched,
            own: Vec::new(),
            system_apps: Vec::new(),
            bundles: Vec::new(),
            adds: Vec::new(),
            plugged: None,
            answered: None,
            times: Vec::new(),
            show: None,
            looked: None,
            machine: Machine::of(&files.computer.inputs).with_backlight(&files.computer.backlight),
            area_icons: files.computer.area_icons(),
            lately: Lately::default(),
            unnoted: None,
            led: None,
            files,
        };
        store.take(OnDisk::of(&store.files));
        store
    }

    /// What the computer has to point with.
    #[must_use]
    pub fn machine(&self) -> Machine {
        self.machine
    }

    /// The icons of the notification area that this computer can show.
    #[must_use]
    pub fn area_icons(&self) -> &[AreaIcon] {
        &self.area_icons
    }

    /// Where the files are, and the programs that a page asks.
    #[must_use]
    pub fn at(&self) -> &Files {
        &self.files
    }

    /// What says and sets the computer's own settings.
    #[must_use]
    pub fn computer(&self) -> &Computer {
        &self.files.computer
    }

    /// What was changed lately, and by whom ([`crate::changed`] has it in
    /// words).
    #[must_use]
    pub fn lately(&self) -> &Lately {
        &self.lately
    }

    /// What the person's file `file` has for the key `path`.
    pub(crate) fn has(&self, file: &str, path: &[String]) -> Option<Value> {
        let of = File::ALL.into_iter().find(|of| of.name() == file)?;
        let root: Value = serde_json::from_str(self.texts[of as usize].as_deref()?).ok()?;
        path.iter().try_fold(&root, |at, name| at.get(name)).cloned()
    }

    /// The page and the row that a client leads the person to, if the window
    /// is not there yet.
    pub(crate) fn led(&self) -> Option<(&'static str, &'static str)> {
        self.led
    }

    /// The settings of the system's files alone.
    pub(crate) fn as_built(&self) -> Arc<Held> {
        Arc::clone(&self.built)
    }

    /// What `key` is.
    #[must_use]
    pub fn value(&self, key: Key) -> Value {
        self.held.value(key)
    }

    /// What `key` is as built: as the system's file has it, without the
    /// person's.
    #[must_use]
    pub fn built(&self, key: Key) -> Value {
        self.built.value(key)
    }

    /// Whether the system's file alone sets `key`.
    #[must_use]
    pub fn is_fixed(&self, key: Key) -> bool {
        self.held.is_fixed(key)
    }

    /// Whether `key` is a flag that is on.
    #[must_use]
    pub fn is_on(&self, key: Key) -> bool {
        self.value(key) == json!(true)
    }

    /// Everything that desktop.json sets.
    #[must_use]
    pub fn desktop(&self) -> &Desktop {
        &self.held.desktop
    }

    /// Everything that windowd.json sets.
    #[must_use]
    pub fn windows(&self) -> &Windows {
        &self.held.windows
    }

    /// Everything that files.json sets.
    #[must_use]
    pub fn files(&self) -> &settings_file::files::Files {
        &self.held.files
    }

    /// The person's own value of `key`, if their file has one.
    #[must_use]
    pub fn personal(&self, key: Key) -> Option<Value> {
        let text = self.texts[key.file() as usize].as_deref()?;
        let root: Value = serde_json::from_str(text).ok()?;
        let (group, name) = key.path();
        let within = group.map_or(Some(&root), |group| root.get(group))?;
        within.get(name).cloned()
    }

    /// Whether the last thing done was a reset that is written, which can
    /// be undone.
    #[must_use]
    pub fn was_reset(&self) -> bool {
        self.before.as_ref().is_some_and(|before| before.written)
    }

    /// How many resets were written since the app started.
    #[must_use]
    pub fn put_backs(&self) -> u64 {
        self.put_backs
    }

    /// Why something was not written, until the person has read it.
    #[must_use]
    pub fn trouble(&self) -> Option<&Text> {
        self.trouble.as_ref()
    }

    /// Has `read` be what shows.
    fn take(&mut self, read: OnDisk) {
        let mut built = Held::default();
        for (file, text) in File::ALL.into_iter().zip(read.system) {
            if let Some(text) = text {
                built.lay(file, &text, Whose::System);
            }
        }
        self.built = Arc::new(built);
        self.texts = read.personal;
        self.lately = read.lately;
        self.lay();
        self.own = read.own;
        self.system_apps = read.system_apps;
        self.times = read.times;
        self.stamp += 1;
    }

    /// Lays the person's files over the system's.
    fn lay(&mut self) {
        let mut held = Held::clone(&self.built);
        for (file, text) in File::ALL.into_iter().zip(&self.texts) {
            if let Some(text) = text {
                held.lay(file, text, Whose::Person);
            }
        }
        self.held = held;
    }

    /// The launchers of the person's own.
    #[must_use]
    pub fn own(&self) -> &[Own] {
        &self.own
    }

    /// What the page that opened is to go to: the launcher whose row is to
    /// open, or the word of a desktop.
    #[must_use]
    pub fn show(&self) -> Option<&str> {
        self.show.as_deref()
    }

    /// The launchers of the installed apps.
    pub(crate) fn bundles(&self) -> &[Launcher] {
        &self.bundles
    }

    /// What the installed apps add to the system.
    pub(crate) fn adds(&self) -> &[Adds] {
        &self.adds
    }

    /// bundled's socket.
    #[must_use]
    pub fn bundled(&self) -> &std::path::Path {
        &self.files.bundled
    }

    /// The person's home folder.
    #[must_use]
    pub fn home(&self) -> &std::path::Path {
        &self.files.home
    }

    /// The folder of the system's launchers.
    #[must_use]
    pub fn launchers(&self) -> &std::path::Path {
        &self.files.launchers.1
    }

    /// The folder of the person's own launchers.
    #[must_use]
    pub fn own_folder(&self) -> &std::path::Path {
        &self.files.launchers.0
    }

    /// How long the startup app `id` took to its first window, in
    /// milliseconds, if it was timed.
    #[must_use]
    pub fn took(&self, id: &str) -> Option<u64> {
        self.times.iter().find(|(its, _)| its == id).map(|(_, took)| *took)
    }

    /// A number that is another after every change of what the store has.
    pub(crate) fn stamp(&self) -> u64 {
        self.stamp
    }

    /// The names of the screens that are plugged in, if they are known.
    pub(crate) fn plugged(&self) -> Option<&[String]> {
        self.plugged.as_deref()
    }

    /// Whether the installed apps are known: none until bundled was asked
    /// and answered or did not.
    #[must_use]
    pub fn knows_installed(&self) -> Option<bool> {
        self.answered
    }

    /// Whether the app `id` is on this computer, also one that no list
    /// shows. An installed app is not found while those are not known.
    #[must_use]
    pub fn has_app(&self, id: &str) -> bool {
        self.system_apps.iter().any(|system| system.id == id)
            || self.own.iter().any(|own| own.id() == id)
            || self.bundles.iter().any(|bundle| bundle.id == id)
    }

    /// Whether an app is here that the settings call `said`
    /// ([`Launcher::said_id`]), in the menus or not.
    #[must_use]
    pub fn has_said(&self, said: &str) -> bool {
        self.system_apps.iter().any(|system| system.id == said)
            || self.own.iter().any(|own| own.id() == said)
            || self.bundles.iter().any(|bundle| bundle.said_id() == said)
    }

    /// Whether the app `id` is one of the system's own.
    #[must_use]
    pub fn is_systems(&self, id: &str) -> bool {
        self.system_apps.iter().any(|system| system.id == id)
    }

    /// Every app there is: the system's, the person's own and the installed
    /// ones, by name. One that runs from its developer's folder says so
    /// behind its name, as it does everywhere.
    #[must_use]
    pub fn apps(&self) -> Vec<App> {
        let app = |launcher: &Launcher, own| App {
            id: launcher.id.clone(),
            said: launcher.said_id(),
            name: launcher.name.clone(),
            icon: launcher.icon.clone(),
            tasks: launcher.tasks.clone(),
            own,
            added: launcher.added,
        };
        let system = self.system_apps.iter().filter(|l| l.listed).map(|l| app(l, false));
        let own = self.own.iter().map(|own| app(&own.launcher(), true));
        let bundles = self.bundles.iter().filter(|l| l.listed).map(|l| {
            let mut app = app(l, false);
            if app.is_developed() {
                app.name += mark_of(&app.id);
            }
            app
        });
        let mut apps: Vec<App> = system.chain(own).chain(bundles).take(APPS_MOST).collect();
        apps.sort_by(|a, b| collate::compare(&a.name, &b.name));
        apps
    }

    /// The app with the ID `id`, by which bundled(8) and docd(8) know it: a
    /// bundle by its own, whichever launchers it has, and a program of the
    /// system's by its launcher's.
    #[must_use]
    pub fn app_of(&self, id: &str) -> Option<App> {
        let its = |app: &App| app.id.split_once('/').map_or(&*app.id, |(bundle, _)| bundle) == id;
        self.apps().into_iter().find(|app| !app.own && !app.added && its(app))
    }

    /// What the installed apps added to the menus, by name.
    #[must_use]
    pub fn added(&self) -> Vec<Added> {
        let added = self.bundles.iter().filter(|launcher| launcher.added);
        let mut added: Vec<Added> = added
            .map(|launcher| Added {
                id: launcher.id.clone(),
                name: launcher.name.clone(),
                icon: launcher.icon.clone(),
                by: launchers::added::adder(self.bundles.iter(), launcher)
                    .map_or_else(|| launcher.id.clone(), |by| by.name.clone()),
            })
            .collect();
        added.sort_by(|a, b| collate::compare(&a.name, &b.name));
        added
    }

    /// What the app with the ID `id` is called: its ID when it is not there
    /// any more.
    #[must_use]
    pub fn called(&self, id: &str) -> Text {
        self.app_of(id).map_or_else(|| Text::data(id), |app| Text::data(&app.name))
    }

    /// Writes the launcher `own`, here and not on another thread: its file
    /// is small. A new one takes no file's place, not even that of one that
    /// did not read: its row opens under the name it got.
    fn write_own(&mut self, own: &Own) -> Result<(), String> {
        let folder = &self.files.launchers.0;
        if self.own.iter().any(|its| its.file == own.file) {
            return own::write(folder, own);
        }
        let written = own::write_new(folder, own)?;
        if written.file != own.file {
            self.show = Some(written.file);
        }
        Ok(())
    }

    fn change_own(&mut self, done: Result<(), String>) {
        if let Err(why) = done {
            self.fails(&why);
        }
        self.own = own::read(&self.files.launchers.0).0;
        self.stamp += 1;
    }

    /// Asks bundled for the installed apps, once.
    fn list_bundles(&self, cx: &mut ModelCx<Store>) {
        let (socket, home) = (self.files.bundled.clone(), self.files.home.clone());
        let asks = socket.clone();
        cx.spawn_blocking(move || listed(&socket, &home).ok(), StoreCommand::Listed);
        // One that does not say it has no apps with settings, as an older
        // one, whose page says why once it is open.
        cx.spawn_blocking(
            move || crate::pages::installed::all(&asks).unwrap_or_default(),
            StoreCommand::Adds,
        );
    }

    fn fails(&mut self, why: &str) {
        self.trouble = Some(t!("not-saved", why = Text::data(why)));
    }

    /// Shows what `does` does to `file`, and gives the write of it.
    fn shown(&mut self, file: File, does: Does) -> Option<Write> {
        let text = &mut self.texts[file as usize];
        match does.done(file, text.as_deref(), &self.built) {
            Ok(done) => *text = done,
            Err(why) => {
                let path = self.files.personal(file).display().to_string();
                self.fails(&format!("{path}: {why}"));
                return None;
            }
        }
        self.lay();
        self.stamp += 1;
        let (path, built) = (self.files.personal(file).to_owned(), Arc::clone(&self.built));
        Some(Write { file, path, home: self.files.home.clone(), does, built })
    }

    /// Has `write` be written after those before it.
    fn queue(&mut self, write: Write) {
        match self.waiting.back_mut() {
            Some(last) if last.file == write.file && write.does.replaces(&last.does) => {
                *last = write;
            }
            _ => self.waiting.push_back(write),
        }
    }

    /// Has the number that waits for its turn be written, if one does.
    fn end_wait(&mut self) {
        if let Some(write) = self.paced.take() {
            self.queue(write);
        }
    }

    /// Writes the number that waits, if its turn has come at `now`.
    fn turn_came(&mut self, now: DateTime) {
        if self.paced.is_some() && self.turn.is_none_or(|turn| turn <= now) {
            self.end_wait();
            self.turn = Some(now.plus(PACE));
        }
    }

    /// Does `does` to `file`, after what was done before it, and says
    /// whether it could.
    fn change(&mut self, file: File, does: Does) -> bool {
        self.end_wait();
        let write = self.shown(file, does);
        let done = write.is_some();
        if let Some(write) = write {
            self.queue(write);
        }
        done
    }

    fn set(&mut self, key: Key, value: Value, now: DateTime) {
        // A filter that is chosen is to show, also where it was turned off.
        let shows = key == FILTER && value != "none" && !self.is_fixed(FILTERS_ON);
        let as_is = self.value(key) == value && (!shows || self.value(FILTERS_ON) == json!(true));
        if self.is_fixed(key) || as_is {
            return;
        }
        let number = value.is_number();
        let mut puts = vec![(key, Some(value))];
        if shows {
            puts.push((FILTERS_ON, Some(json!(true))));
        }
        let does = Does::Puts(puts);
        if self.paced.as_ref().is_some_and(|write| !does.replaces(&write.does)) {
            self.end_wait();
        }
        let Some(write) = self.shown(key.file(), does) else { return };
        // The page is no longer as the reset left it.
        self.before = None;
        if number && self.turn.is_some_and(|turn| now < turn) {
            self.paced = Some(write);
            return;
        }
        // What waits for its turn is this key's, and is now out of date.
        self.paced = None;
        if number {
            self.turn = Some(now.plus(PACE));
        }
        self.queue(write);
    }

    /// Gives each of `keys` its value, or none of the person's, and one
    /// file one write. Gives the files that it could not change.
    fn put(&mut self, keys: &[(Key, Option<Value>)]) -> Vec<File> {
        let mut failed = Vec::new();
        for file in File::ALL {
            let its = keys.iter().filter(|(key, _)| key.file() == file && !self.is_fixed(*key));
            let its: Vec<_> = its.cloned().collect();
            if !its.is_empty() && !self.change(file, Does::Puts(its)) {
                failed.push(file);
            }
        }
        failed
    }

    fn reset(&mut self, keys: &[(Key, Option<Value>)]) {
        let before: Vec<_> = keys.iter().map(|(key, _)| (*key, self.personal(*key))).collect();
        let failed = self.put(keys);
        self.before = Some(Before { keys: before, written: false });
        for file in failed {
            self.not_reset(file);
        }
        self.see_reset_written();
    }

    /// Leaves out of what can be undone the keys of `file`, which the last
    /// reset could not change. With none left there is nothing to undo.
    fn not_reset(&mut self, file: File) {
        let Some(before) = self.before.as_mut().filter(|before| !before.written) else { return };
        before.keys.retain(|(key, _)| key.file() != file);
        if before.keys.is_empty() {
            self.before = None;
        }
    }

    /// Notes that the last reset is in the files, once nothing of it is on
    /// its way there.
    fn see_reset_written(&mut self) {
        if !self.is_at_rest() {
            return;
        }
        if let Some(before) = self.before.as_mut().filter(|before| !before.written) {
            before.written = true;
            self.put_backs += 1;
        }
    }

    /// Has the next change be written.
    fn go_on(&mut self, cx: &mut ModelCx<Store>) {
        if self.writing {
            return;
        }
        let Some(write) = self.waiting.pop_front() else { return };
        self.writing = true;
        let file = write.file;
        *locked(&self.doing) = Some(write);
        let (doing, files) = (Arc::clone(&self.doing), self.files.clone());
        let work = move || {
            let mut doing = locked(&doing);
            let done = doing.as_ref().map_or(Ok(None), Write::write);
            *doing = None;
            drop(doing);
            (done, Box::new(OnDisk::of(&files)))
        };
        cx.spawn_blocking(work, move |(done, read)| StoreCommand::Wrote(file, done, read));
    }

    fn wrote(
        &mut self,
        file: File,
        done: Result<Option<Change>, String>,
        read: OnDisk,
        now: DateTime,
    ) {
        self.writing = false;
        match done {
            Ok(Some(change)) => self.watched.wrote(self.files.personal(file), &change),
            Ok(None) => {}
            Err(why) => {
                self.fails(&why);
                // What a reset could not write is none to undo.
                self.not_reset(file);
            }
        }
        if self.is_at_rest() {
            self.see_unnoted(&read.lately, &read.personal, now);
            self.take(read);
        }
        self.see_reset_written();
    }

    /// Whether nothing is on its way to the files.
    fn is_at_rest(&self) -> bool {
        !self.writing && self.waiting.is_empty() && self.paced.is_none()
    }

    /// Looks at the files, and has the thread wait on them again.
    fn look(&mut self) {
        if !self.watched.changed(monotonic_ns()).is_empty() {
            self.stale = true;
        }
        self.wait();
    }

    /// Has a thread read the files, if a change made elsewhere is still to
    /// be read. While something is on its way, the thread that writes it
    /// reads them.
    fn read_if_stale(&mut self, cx: &mut ModelCx<Store>) {
        if !self.stale || self.reading || !self.is_at_rest() {
            return;
        }
        (self.stale, self.reading) = (false, true);
        let (files, stamp) = (self.files.clone(), self.stamp);
        let work = move || Box::new(OnDisk::of(&files));
        cx.spawn_blocking(work, move |read| StoreCommand::Read(stamp, read));
    }

    /// Has what `read` shows and no note tells of be noted, unless whoever
    /// did it does so soon.
    fn see_unnoted(
        &mut self,
        lately: &Lately,
        personal: &[Option<String>; File::ALL.len()],
        now: DateTime,
    ) {
        let differs = |(file, text): (File, &Option<String>)| {
            let is = personal[file as usize].as_deref();
            !lately.unnoted(file.name(), text.as_deref(), is).is_empty()
        };
        if self.unnoted.is_none() && File::ALL.into_iter().zip(&self.texts).any(differs) {
            self.unnoted =
                Some(Unnoted { until: now.plus(NOTED_WITHIN), before: self.texts.clone() });
        }
    }

    /// Has a thread note what nobody did, if the time for that has come.
    fn find(&mut self, cx: &mut ModelCx<Store>) {
        let Some(unnoted) = self.unnoted.take_if(|unnoted| unnoted.until <= cx.now()) else {
            return;
        };
        let files = self.files.clone();
        let work = move || {
            for (file, before) in File::ALL.into_iter().zip(&unnoted.before) {
                let path = files.personal(file);
                let Ok(after) = read(path) else { continue };
                // When it was changed the file itself says.
                let at = std::fs::metadata(path).and_then(|file| file.modified()).ok();
                let at = at.and_then(|at| at.duration_since(SystemTime::UNIX_EPOCH).ok());
                let at = at.map_or_else(change::now, |at| at.as_secs());
                let (before, after) = (before.as_deref(), after.as_deref());
                if let Err(why) = lately::note_found(&files.home, file.name(), at, before, after) {
                    eprintln!("settings: a change was not noted: {why}");
                }
            }
            Lately::read(&files.home).unwrap_or_default()
        };
        cx.spawn_blocking(work, StoreCommand::Noted);
    }

    /// Says what was not put back.
    fn went_back(&mut self, done: Result<lately::PutBack, String>) {
        match done {
            Ok(done) if done.stayed.is_empty() => {}
            Ok(done) => {
                let count = done.stayed.len() as u32;
                self.trouble = Some(t!("lately-stayed", count = count));
            }
            Err(why) => self.trouble = Some(t!("lately-not-back", why = Text::data(&why))),
        }
    }

    /// Takes what a thread read when the count stood at `stamp`, at `now`.
    fn read(&mut self, stamp: u64, read: OnDisk, now: DateTime) {
        self.reading = false;
        if stamp == self.stamp && self.is_at_rest() {
            self.see_unnoted(&read.lately, &read.personal, now);
            self.take(read);
        } else {
            self.stale = true;
        }
    }

    /// Takes what the files held once a client's change was written, at once:
    /// the client may ask for it as soon as it hears that it is done.
    fn heard(&mut self, stamp: u64, read: OnDisk, now: DateTime) {
        // What was changed or read since the count stood at `stamp` may be newer.
        self.stale |= stamp != self.stamp || !self.is_at_rest();
        if self.is_at_rest() {
            self.see_unnoted(&read.lately, &read.personal, now);
            self.take(read);
        }
    }

    /// Has the thread wait on the files. It ends when they cannot be waited
    /// on; what changes elsewhere then shows after the next change here.
    fn wait(&mut self) {
        let Some(looked) = &self.looked else { return };
        let file = self.watched.waited_on().and_then(|file| file.try_clone_to_owned().ok());
        let due = self.watched.due();
        if file.is_none_or(|file| looked.send(Waited { file, due }).is_err()) {
            self.looked = None;
        }
    }

    /// Begins to follow the files.
    fn follow(&mut self, sender: Sender<StoreCommand>) -> io::Result<()> {
        let (looked, waits) = mpsc::channel();
        thread::Builder::new()
            .name("files".into())
            .spawn(move || tell_of_the_files(&waits, &sender))?;
        self.looked = Some(looked);
        self.wait();
        Ok(())
    }
}

/// The installed apps as bundled lists them to the person whose home folder
/// is `home`.
pub(crate) fn listed(
    socket: &std::path::Path,
    home: &std::path::Path,
) -> io::Result<Vec<Launcher>> {
    let uid = std::fs::metadata(home)?.uid();
    let stream = UnixStream::connect(socket)?;
    // bundled answers at once; a list that does not come is given up.
    stream.set_nonblocking(false)?;
    let mut asked = Deadline::new(&stream, Duration::from_secs(5))?;
    asked.write_all(launchers::request(uid, false).as_bytes())?;
    let list = launchers::read(&mut BufReader::new(asked))?;
    list.ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))
}

/// The icon `file` of the launcher `id`, both as the lists have them, if it is
/// one that can be drawn: a program of the system's names a file, and what a
/// bundle has is asked of bundled at `socket`. It waits, so it is not for the
/// thread that draws.
pub(crate) fn icon(socket: &std::path::Path, id: &str, file: &str) -> Option<Image> {
    let bytes = if file.is_empty() {
        return None;
    } else if id.contains('/') {
        app_icon::fetch(socket, id, file)
    } else {
        app_icon::read(file.as_ref())
    };
    Image::decode_within(&bytes.ok()?, ICON_PIXELS, ICON_PIXELS).ok()
}

/// Icons that were fetched, each with what it is kept by.
#[derive(Clone, Debug)]
pub(crate) struct Icons(Arc<[(String, Image)]>);

impl PartialEq for Icons {
    fn eq(&self, other: &Icons) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Icons {
    /// The [`icon`] of each of `wanted`: what it is kept by, the ID of its
    /// launcher and its file. It waits, as that does.
    pub(crate) fn fetch(socket: &std::path::Path, wanted: Vec<[String; 3]>) -> Icons {
        let fetched = wanted.into_iter();
        let fetched = fetched.filter_map(|[by, id, file]| Some((by, icon(socket, &id, &file)?)));
        Icons(fetched.collect())
    }

    /// Each icon that came, with what it is kept by.
    pub(crate) fn each(&self) -> impl Iterator<Item = (String, Image)> {
        self.0.iter().cloned()
    }
}

/// Has the store look each time that something of the files is to be looked
/// at, until it waits no more.
fn tell_of_the_files(waits: &mpsc::Receiver<Waited>, sender: &Sender<StoreCommand>) {
    for Waited { file, due } in waits {
        let left = due.map(|due| Duration::from_nanos(due.saturating_sub(monotonic_ns())));
        let heard = poll(&mut [PollFd::new(file.as_fd(), libc::POLLIN)], left);
        let failed = heard.is_err_and(|why| why.kind() != io::ErrorKind::Interrupted);
        if failed || !sender.send(StoreCommand::Look) {
            return;
        }
    }
}

impl Model for Store {
    type Command = StoreCommand;

    fn start(&self, cx: &mut ModelCx<Store>) {
        cx.run_next(StoreCommand::Begin);
    }

    fn command_state(&self, command: &StoreCommand) -> CommandState {
        let (StoreCommand::Set(changes) | StoreCommand::Tick(changes, ..)) = command else {
            return CommandState::available();
        };
        if self.is_fixed(changes.key) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        match &changes.dimmed {
            Some(why) => CommandState::unavailable(why.clone()),
            None => CommandState::available(),
        }
    }

    fn subscriptions(&self) -> Subscriptions<StoreCommand> {
        let turn = self.paced.as_ref().and(self.turn);
        subscriptions![
            // Also behind another window: the number is written there too.
            turn.map(|turn| subscription::at(turn, |_| StoreCommand::Paced).in_background()),
            self.unnoted
                .as_ref()
                .map(|its| subscription::at(its.until, |_| StoreCommand::Find).in_background()),
        ]
    }

    fn run(&mut self, command: StoreCommand, cx: &mut ModelCx<Store>) {
        match command {
            StoreCommand::Set(Changes { key, value, .. }) => self.set(key, value, cx.now()),
            StoreCommand::Tick(Changes { key, .. }, [on, off], ticked) => {
                self.set(key, json!(if ticked { on } else { off }), cx.now());
            }
            StoreCommand::Edit(key, _) if self.is_fixed(key) => {}
            StoreCommand::Edit(key, edit) => {
                if self.change(key.file(), Does::Edits(vec![(key, edit)])) {
                    self.before = None;
                }
            }
            StoreCommand::EditAll(edits) if edits.iter().any(|(key, _)| self.is_fixed(*key)) => {}
            StoreCommand::EditAll(edits) => {
                for file in File::ALL {
                    let its = edits.iter().filter(|(key, _)| key.file() == file);
                    let its: Vec<_> = its.cloned().collect();
                    if !its.is_empty() && self.change(file, Does::Edits(its)) {
                        self.before = None;
                    }
                }
            }
            StoreCommand::Reset(keys) => self.reset(&keys),
            StoreCommand::Undo => {
                if let Some(before) = self.before.take_if(|before| before.written) {
                    self.put(&before.keys);
                }
            }
            StoreCommand::TakeOut(keys) => {
                let keys: Vec<_> = keys.into_iter().map(|key| (key, None)).collect();
                self.put(&keys);
                self.before = None;
            }
            StoreCommand::Plugged(plugged) => self.plugged = plugged,
            StoreCommand::WriteOwn(own) => {
                let done = self.write_own(&own);
                self.change_own(done);
            }
            StoreCommand::RemoveOwn(file) => {
                let done = own::remove(&self.files.launchers.0, &file);
                self.change_own(done);
            }
            StoreCommand::Point(to) => self.show = to,
            StoreCommand::Listed(bundles) => {
                self.answered = Some(bundles.is_some());
                self.bundles = bundles.unwrap_or_default();
                self.stamp += 1;
            }
            StoreCommand::List => self.list_bundles(cx),
            StoreCommand::Adds(adds) => {
                self.adds = adds;
                self.stamp += 1;
            }
            StoreCommand::Settle => self.before = None,
            StoreCommand::Dismiss => self.trouble = None,
            StoreCommand::Begin => {
                self.list_bundles(cx);
                // What somebody changed while Settings was not there.
                let (lately, texts) = (self.lately.clone(), self.texts.clone());
                self.see_unnoted(&lately, &texts, cx.now());
                if self.follows
                    && let Err(why) = self.follow(cx.sender())
                {
                    self.trouble = Some(t!("not-followed", why = Text::data(&why.to_string())));
                }
            }
            StoreCommand::Look => self.look(),
            StoreCommand::Paced => self.turn_came(cx.now()),
            StoreCommand::Wrote(file, done, read) => self.wrote(file, done, *read, cx.now()),
            StoreCommand::Read(stamp, read) => self.read(stamp, *read, cx.now()),
            StoreCommand::Find => self.find(cx),
            StoreCommand::Noted(lately) => self.lately = lately,
            StoreCommand::PutBack(numbers) => {
                let home = self.files.home.clone();
                let work = move || lately::put_back(&home, &numbers, &Who::Person, change::now());
                cx.spawn_blocking(work, StoreCommand::WentBack);
            }
            StoreCommand::WentBack(done) => {
                self.went_back(done);
                self.stale = true;
            }
            StoreCommand::Heard(stamp, read) => self.heard(stamp, *read, cx.now()),
            StoreCommand::Lead(page, row) => self.led = Some((page, row)),
            StoreCommand::Arrived => self.led = None,
        }
        self.go_on(cx);
        self.read_if_stale(cx);
    }
}

impl Drop for Store {
    /// Writes what is still on its way, as the window is closed right after
    /// a change.
    fn drop(&mut self) {
        self.end_wait();
        // The lock is had once the thread that writes is done.
        let begun = locked(&self.doing).take();
        for write in begun.into_iter().chain(self.waiting.drain(..)) {
            if let Err(why) = write.write() {
                eprintln!("settings: {why}");
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
