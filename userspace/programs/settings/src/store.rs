// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The settings as every page shows and changes them: desktop.json(5) and
//! windowd.json(5), the system's with the person's over them, watched, so
//! that a change made elsewhere shows at once.
//!
//! A change shows as soon as it is made. It is written on another thread,
//! one after the other, and a slider's many values as the one it rests at.
//! After the last write the files are read again, so that what shows is
//! what they hold, also when one could not be written; why it could not is
//! in [`Store::trouble`], which the window shows once.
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
use std::time::Duration;

use dukui::prelude::*;
use dukui::{Attributes, ModelCommands, Sender};
use launchers::Launcher;
use launchers::own::{self, Own};
use serde_json::{Value, json};
use settings_file::desktop::{Desktop, Whose};
use settings_file::windows::Windows;
use settings_file::{Change, Watched, read};
use sysapi::deadline::Deadline;
use sysapi::poll::{PollFd, poll};
use sysapi::time::monotonic_ns;

use crate::change::{Does, Edit, Write};
use crate::computer::Computer;
use crate::key::{File, Files, Held, Key};
use crate::machine::Machine;

/// How long a number stays as it is before it is written: longer than a
/// slider that is dragged takes from one value to the next, and shorter
/// than a person waits for.
const REST: Duration = Duration::from_millis(200);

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
    /// What the menus call it.
    pub name: String,
    /// The other ways to start it.
    pub tasks: Vec<launchers::Task>,
    /// Whether it is one of the person's own.
    pub own: bool,
}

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
    /// Writes the file of a launcher of the person's own.
    WriteOwn(Box<Own>),
    /// Removes the file of the launcher of this name.
    RemoveOwn(String),
    /// Has the page of the person's own launchers open this one's row.
    ShowOwn(Option<String>),
    /// bundled listed the apps that are installed.
    Listed(Vec<Launcher>),
    /// There is no going back to before the last reset.
    Settle,
    /// The person read why something was not written.
    Dismiss,
    /// The app started.
    Begin,
    /// The files are to be looked at.
    Look,
    /// The time at which a number has rested may have come.
    Rested,
    /// A change was written, or was not, and why.
    Wrote(File, Result<Option<Change>, String>),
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
            StoreCommand::WriteOwn(_) => "store.write-own",
            StoreCommand::RemoveOwn(_) => "store.remove-own",
            StoreCommand::ShowOwn(_) => "store.show-own",
            StoreCommand::Listed(_) => "store.listed",
            StoreCommand::Settle => "store.settle",
            StoreCommand::Dismiss => "store.dismiss",
            StoreCommand::Begin => "store.begin",
            StoreCommand::Look => "store.look",
            StoreCommand::Rested => "store.rested",
            StoreCommand::Wrote(..) => "store.wrote",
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
        self.valued(|_| json!(value))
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

/// The one model of the app: every setting, and what is on its way to the
/// files.
pub struct Store {
    files: Files,
    /// The settings of the system's files alone.
    built: Arc<Held>,
    /// The person's files as they are once every change is written.
    texts: [Option<String>; 2],
    /// The settings of both, as they show.
    held: Held,
    /// The number that a slider was moved to last, until it rests.
    resting: Option<(Write, DateTime)>,
    waiting: VecDeque<Write>,
    doing: Doing,
    /// Whether a write was begun whose end was not told.
    writing: bool,
    /// What the keys of the last reset were before it.
    before: Option<Vec<(Key, Option<Value>)>>,
    trouble: Option<Text>,
    follows: bool,
    watched: Watched,
    own: Vec<Own>,
    bundles: Vec<Launcher>,
    times: Vec<(String, u64)>,
    /// The launcher whose row is to open, until the page took it.
    show: Option<String>,
    /// Lets the thread that waits on the files wait again.
    looked: Option<mpsc::Sender<Waited>>,
    /// What the computer has to point with, as it was when the window
    /// opened.
    machine: Machine,
}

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
        let mut watched = Watched::new(paths.chain([files.times.as_path()]), []);
        watched.watch_folder(&files.launchers.0);
        let mut store = Store {
            built: Arc::default(),
            texts: [None, None],
            held: Held::default(),
            resting: None,
            waiting: VecDeque::new(),
            doing: Doing::default(),
            writing: false,
            before: None,
            trouble: None,
            follows,
            watched,
            own: Vec::new(),
            bundles: Vec::new(),
            times: Vec::new(),
            show: None,
            looked: None,
            machine: Machine::of(&files.computer.inputs),
            files,
        };
        store.read_again();
        store
    }

    /// What the computer has to point with.
    #[must_use]
    pub fn machine(&self) -> Machine {
        self.machine
    }

    /// What says and sets the computer's own settings.
    #[must_use]
    pub fn computer(&self) -> &Computer {
        &self.files.computer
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

    /// The person's own value of `key`, if their file has one.
    #[must_use]
    pub fn personal(&self, key: Key) -> Option<Value> {
        let text = self.texts[key.file() as usize].as_deref()?;
        let root: Value = serde_json::from_str(text).ok()?;
        let (group, name) = key.path();
        let within = group.map_or(Some(&root), |group| root.get(group))?;
        within.get(name).cloned()
    }

    /// Whether the last thing done was a reset, which can be undone.
    #[must_use]
    pub fn was_reset(&self) -> bool {
        self.before.is_some()
    }

    /// Why something was not written, until the person has read it.
    #[must_use]
    pub fn trouble(&self) -> Option<&Text> {
        self.trouble.as_ref()
    }

    /// Reads the files.
    fn read_again(&mut self) {
        let mut built = Held::default();
        for file in File::ALL {
            // What cannot be read is as if it were not there. The program
            // that the file is for says it in the system's log, and a
            // change of it here says why it cannot be made.
            let text = |path| read(path).ok().flatten();
            if let Some(text) = text(self.files.system(file)) {
                built.lay(file, &text, Whose::System);
            }
            self.texts[file as usize] = text(self.files.personal(file));
        }
        self.built = Arc::new(built);
        self.lay();
        // What is wrong in a launcher's file the desktop logs.
        self.own = own::read(&self.files.launchers.0).0;
        let times = settings_file::read_within(&self.files.times, TIMES_MOST).ok().flatten();
        let times: Option<std::collections::BTreeMap<String, u64>> =
            times.and_then(|text| serde_json::from_str(&text).ok());
        self.times = times.into_iter().flatten().collect();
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

    /// The launcher whose row is to open.
    #[must_use]
    pub fn show(&self) -> Option<&str> {
        self.show.as_deref()
    }

    /// The person's home folder.
    #[must_use]
    pub fn home(&self) -> &std::path::Path {
        &self.files.home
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

    /// Every app there is: the system's, the person's own and the installed
    /// ones, by name.
    #[must_use]
    pub fn apps(&self) -> Vec<App> {
        let app = |launcher: &Launcher, own| App {
            id: launcher.id.clone(),
            name: launcher.name.clone(),
            tasks: launcher.tasks.clone(),
            own,
        };
        let (system, _) = launchers::system(&self.files.launchers.1);
        let system = system.iter().filter(|s| s.launcher.listed).map(|s| app(&s.launcher, false));
        let own = self.own.iter().map(|own| app(&own.launcher(), true));
        let bundles = self.bundles.iter().filter(|l| l.listed).map(|l| app(l, false));
        let mut apps: Vec<App> = system.chain(own).chain(bundles).take(APPS_MOST).collect();
        apps.sort_by_cached_key(|app| app.name.to_lowercase());
        apps
    }

    /// Writes or removes a launcher's file, and reads them again. A file
    /// that small is written here and not on another thread.
    fn change_own(&mut self, done: Result<(), String>) {
        if let Err(why) = done {
            self.fails(&why);
        }
        self.own = own::read(&self.files.launchers.0).0;
    }

    /// Asks bundled for the installed apps, once.
    fn list_bundles(&self, cx: &mut ModelCx<Store>) {
        let (socket, home) = (self.files.bundled.clone(), self.files.home.clone());
        cx.spawn_blocking(move || listed(&socket, &home).unwrap_or_default(), StoreCommand::Listed);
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
        let (path, built) = (self.files.personal(file).to_owned(), Arc::clone(&self.built));
        Some(Write { file, path, does, built })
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

    /// Writes the number that rests, if one does.
    fn end_rest(&mut self) {
        if let Some((write, _)) = self.resting.take() {
            self.queue(write);
        }
    }

    /// Does `does` to `file`, after what was done before it.
    fn change(&mut self, file: File, does: Does) {
        self.end_rest();
        if let Some(write) = self.shown(file, does) {
            self.queue(write);
        }
    }

    fn set(&mut self, key: Key, value: Value, now: DateTime) {
        if self.is_fixed(key) || self.value(key) == value {
            return;
        }
        let rests = value.is_number();
        let does = Does::Puts(vec![(key, Some(value))]);
        if self.resting.as_ref().is_some_and(|(write, _)| !does.replaces(&write.does)) {
            self.end_rest();
        }
        if !rests {
            self.change(key.file(), does);
        } else if let Some(write) = self.shown(key.file(), does) {
            self.resting = Some((write, now.plus(REST)));
        }
    }

    /// Gives each of `keys` its value, or none of the person's, and one
    /// file one write.
    fn put(&mut self, keys: &[(Key, Option<Value>)]) {
        for file in File::ALL {
            let its = keys.iter().filter(|(key, _)| key.file() == file && !self.is_fixed(*key));
            let its: Vec<_> = its.cloned().collect();
            if !its.is_empty() {
                self.change(file, Does::Puts(its));
            }
        }
    }

    fn reset(&mut self, keys: &[(Key, Option<Value>)]) {
        let before = keys.iter().map(|(key, _)| (*key, self.personal(*key))).collect();
        self.put(keys);
        self.before = Some(before);
    }

    /// Has the next change be written, or reads the files if none is left.
    fn go_on(&mut self, cx: &mut ModelCx<Store>) {
        if self.writing {
            return;
        }
        let Some(write) = self.waiting.pop_front() else { return };
        self.writing = true;
        let file = write.file;
        *locked(&self.doing) = Some(write);
        let doing = Arc::clone(&self.doing);
        let work = move || {
            let mut doing = locked(&doing);
            let done = doing.as_ref().map_or(Ok(None), Write::write);
            *doing = None;
            done
        };
        cx.spawn_blocking(work, move |done| StoreCommand::Wrote(file, done));
    }

    fn wrote(&mut self, file: File, done: Result<Option<Change>, String>) {
        self.writing = false;
        match done {
            Ok(Some(change)) => self.watched.wrote(self.files.personal(file), &change),
            Ok(None) => {}
            Err(why) => self.fails(&why),
        }
        if self.is_at_rest() {
            self.read_again();
        }
    }

    /// Whether nothing is on its way to the files.
    fn is_at_rest(&self) -> bool {
        !self.writing && self.waiting.is_empty() && self.resting.is_none()
    }

    /// Looks at the files, and has the thread wait on them again.
    fn look(&mut self) {
        // While something is on its way they are read after it.
        if !self.watched.changed(monotonic_ns()).is_empty() && self.is_at_rest() {
            self.read_again();
        }
        self.wait();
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
fn listed(socket: &std::path::Path, home: &std::path::Path) -> io::Result<Vec<Launcher>> {
    let uid = std::fs::metadata(home)?.uid();
    let stream = UnixStream::connect(socket)?;
    // bundled answers at once; a list that does not come is given up.
    stream.set_nonblocking(false)?;
    let mut asked = Deadline::new(&stream, Duration::from_secs(5))?;
    asked.write_all(launchers::request(uid, false).as_bytes())?;
    Ok(launchers::read(&mut BufReader::new(asked))?.unwrap_or_default())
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
        let rests = self.resting.as_ref();
        subscriptions![
            // Also behind another window: the number is written there too.
            rests.map(|(_, until)| {
                subscription::at(*until, |_| StoreCommand::Rested).in_background()
            }),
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
                self.change(key.file(), Does::Edits(vec![(key, edit)]));
            }
            StoreCommand::EditAll(edits) if edits.iter().any(|(key, _)| self.is_fixed(*key)) => {}
            StoreCommand::EditAll(edits) => {
                for file in File::ALL {
                    let its = edits.iter().filter(|(key, _)| key.file() == file);
                    let its: Vec<_> = its.cloned().collect();
                    if !its.is_empty() {
                        self.change(file, Does::Edits(its));
                    }
                }
            }
            StoreCommand::Reset(keys) => self.reset(&keys),
            StoreCommand::Undo => {
                if let Some(before) = self.before.take() {
                    self.put(&before);
                }
            }
            StoreCommand::WriteOwn(own) => {
                let done = own::write(&self.files.launchers.0, &own);
                self.change_own(done);
            }
            StoreCommand::RemoveOwn(file) => {
                let done = own::remove(&self.files.launchers.0, &file);
                self.change_own(done);
            }
            StoreCommand::ShowOwn(file) => self.show = file,
            StoreCommand::Listed(bundles) => self.bundles = bundles,
            StoreCommand::Settle => self.before = None,
            StoreCommand::Dismiss => self.trouble = None,
            StoreCommand::Begin => {
                if self.follows {
                    self.list_bundles(cx);
                }
                if self.follows
                    && let Err(why) = self.follow(cx.sender())
                {
                    self.trouble = Some(t!("not-followed", why = Text::data(&why.to_string())));
                }
            }
            StoreCommand::Look => self.look(),
            StoreCommand::Rested => {
                if self.resting.as_ref().is_some_and(|(_, until)| *until <= cx.now()) {
                    self.end_rest();
                }
            }
            StoreCommand::Wrote(file, done) => self.wrote(file, done),
        }
        self.go_on(cx);
    }
}

impl Drop for Store {
    /// Writes what is still on its way, as the window is closed right after
    /// a change.
    fn drop(&mut self) {
        self.end_rest();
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
mod tests;
