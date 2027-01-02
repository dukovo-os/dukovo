// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Launchers that an app adds to the menus while it runs
//! (`dukovo_launchers_v1`, ADR 1408), such as a browser's for each web app.
//!
//! **Who may.** A bundle's app whose manifest has `entries.added_launchers`,
//! as bundled(8) says in its list ([`AddedLaunchers::set_list`]). The app is
//! the one that the runner of its sandbox vouched for when it connected
//! ([`crate::clients`]), and it adds to its own bundle and hears of that
//! alone. What starts is for the manifest to say, so an app chooses a
//! launcher's name, words and picture, and no command.
//!
//! **The card.** Each is put to the person on one of windowd's cards
//! ([`crate::cards`]), with the picture in a frame of its own, so that it
//! passes for none of the card's. One that is there and would stay as it is
//! is answered at once. After a card that brought no yes the app has to wait
//! before it asks for that launcher again, and after the third in a row
//! before it asks for any ([`Pauses`]).
//!
//! **Keeping.** bundled keeps what the person allowed. Asking it, and making
//! a PNG of the picture, is done on a thread of its own ([`worker`]), and the
//! app is told `added` once bundled's list has the launcher.
//!
//! **Removing.** The list also names the launchers that are gone. Each object
//! of their app is told of each, also one that the app binds later, until the
//! app says that it let go of it ([`AddedLaunchers::let_go`]) and bundled
//! forgets it.
//!
//! **How much.** What an app has under way is counted, as it sends faster
//! than the thread works: so many objects ([`OBJECTS_MOST`]), so many
//! launchers that wait, whose pictures are in memory, and one removal of each
//! of its launchers. More is refused as full.
//!
//! When a launcher does not come or go, `log desktop windowd` says why.
//! The tests are in `added_launchers/tests.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CString;
use std::os::fd::{BorrowedFd, OwnedFd, RawFd};
use std::path::PathBuf;
use std::sync::Arc;

use launchers::Launcher;
use launchers::added::{OF_APP_MAX, OF_PERSON_MAX, SOCKET};
use manifest::bundle::launchers::{NAME_MAX, SUMMARY_MAX, check_added_id, check_name};
use manifest::unseen::seen;
use smithay::reexports::wayland_server::DisplayHandle;
use smithay::reexports::wayland_server::backend::protocol::{Argument, Message};
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, GlobalHandler, GlobalId, Handle, ObjectData, ObjectId,
};
use sysapi::time::monotonic_ns;
use window_frame::consent::Icon;
use window_protocols::launchers::{LAUNCHERS, Reason, SIDES, TEXT_MOST, object};

use crate::cards::{Button, Cards, Id, Owner, Part, Place, Sheet, Told, Words};
use crate::clients::Peer;
use crate::consent::shown;
use crate::global_shortcuts::Pauses;
use crate::log;
use crate::look::Dress;
use crate::screen_picture::taking::Pixels;
use crate::shell::Shell;
use crate::shell_protocol::belongs::Launchers;
use crate::shell_protocol::pixels::InFile;

#[cfg(test)]
mod tests;
mod worker;

use worker::{Done, Job, Picture, Worker};

/// How many launchers of one app wait for the person at the most.
const ASKED_MOST: usize = 8;

/// How many objects of one app there are at the most, each of which is told
/// of every launcher of its app.
const OBJECTS_MOST: usize = 16;

/// How many cards in a row bring no yes before the app has to wait with any
/// launcher, and not with those alone: a person who wants no app of one site
/// may want that of the next.
const REFUSED_MOST: u32 = 3;

/// The place of the button that says yes on a card.
const YES: usize = 0;

/// What a program did wrong, which ends its connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// An ID is no such word, or a text is too long or not UTF-8.
    BadText,
    /// A picture is of no size that is taken, or not in a sealed file that
    /// has all of it.
    BadPicture,
}

/// A program's object.
#[derive(Debug)]
struct Bound {
    id: ObjectId,
    /// The bundle's ID, if the program is an app.
    bundle: Option<String>,
    /// Whether it was told which launchers its app has.
    ready: bool,
    /// Those of the list that are gone and that it was told of.
    told: BTreeSet<String>,
}

/// How far a launcher is that an app wants.
#[derive(Debug)]
enum Step {
    /// Its picture is being made.
    Pictured,
    /// The person is asked. `old` is what the launcher that it would change
    /// is called, `card` its card, once the cards have it, and `shown`
    /// whether that has shown.
    Asked { picture: Picture, old: Option<String>, card: Option<Id>, shown: bool },
    /// bundled is asked to keep it, or does and its list is yet to have it.
    Kept { file: String },
}

/// A launcher that an app wants.
#[derive(Debug)]
struct Wanted {
    /// Its number, by which the worker knows it.
    number: u64,
    object: ObjectId,
    bundle: String,
    /// What the app calls it: its ID in the bundle.
    word: String,
    name: String,
    summary: String,
    step: Step,
}

impl Wanted {
    fn id(&self) -> String {
        full(&self.bundle, &self.word)
    }

    /// Whether `launcher` is this one with the picture `file`.
    fn is(&self, launcher: &Launcher, file: &str) -> bool {
        launcher.added
            && launcher.id == self.id()
            && launcher.name == self.name
            && launcher.summary == self.summary
            && launcher.icon == file
    }

    /// The card that asks the person for it, which the app called `app`
    /// wants, in place of the one of its ID that is called `old`, if the app
    /// has such a one.
    fn sheet(&self, app: &str, picture: &Picture, old: Option<&str>) -> Sheet {
        let (asks, buttons) = match old {
            None => (" wants to add an app to the Super menu.", ["Add", "Don't add"]),
            Some(_) => {
                (" wants to change an app it added to the Super menu.", ["Change", "Don't change"])
            }
        };
        let line =
            |label: &str, value: &str| Part::Line { label: label.into(), value: value.into() };
        let mut parts = vec![
            Part::Sentence(Words::new().name(app).say(asks)),
            Part::Pictured {
                side: picture.side,
                pixels: picture.pixels.clone(),
                words: Words::new().name(&self.name),
            },
        ];
        if !self.summary.is_empty() {
            parts.push(line("What it says it is", &self.summary));
        }
        if let Some(old) = old.filter(|old| *old != self.name) {
            parts.push(line("Its name now", old));
        }
        Sheet {
            about: "New app",
            locked: false,
            icon: Icon::Note,
            parts,
            buttons: vec![Button::yes(buttons[YES]), Button::no(buttons[1])],
            default: 1,
            takes_key: false,
        }
    }
}

/// A launcher that an app removes.
#[derive(Debug)]
struct Removing {
    /// Its full ID.
    id: String,
    /// The objects that asked, each once.
    objects: Vec<ObjectId>,
    /// Whether bundled removed it, and its list is yet to say so.
    done: bool,
}

/// The full ID of the launcher `word` of `bundle`.
fn full(bundle: &str, word: &str) -> String {
    format!("{bundle}/{word}")
}

/// What `launcher`, one of `bundle`, is called in it, if it is one.
fn word_of<'a>(launcher: &'a Launcher, bundle: &str) -> Option<&'a str> {
    launcher.id.split_once('/').filter(|(its, _)| *its == bundle).map(|(_, word)| word)
}

/// `text` as the menus show it: on one line, without what does not show, and
/// cut where it is longer than `most` characters.
fn fitted(text: &str, most: usize) -> String {
    let line = seen(&text.split_whitespace().collect::<Vec<_>>().join(" "));
    let line = line.trim();
    if line.chars().count() <= most {
        return line.to_owned();
    }
    let cut: String = line.chars().take(most - 1).collect();
    // What joined two characters of which one is cut has no use any more.
    format!("{}…", seen(&cut).trim_end())
}

fn text(of: &str) -> Argument<ObjectId, RawFd> {
    Argument::Str(Some(Box::new(CString::new(of).unwrap_or_default())))
}

/// The global's and each program's objects, and the launchers that apps want.
#[derive(Debug)]
pub struct AddedLaunchers {
    display: DisplayHandle,
    objects: Vec<Bound>,
    wanted: Vec<Wanted>,
    /// The number of the last that was wanted.
    last: u64,
    /// The pictures that the worker has to make, by the number of their
    /// launcher, and the app of each: also of one that is wanted no more.
    pictures: BTreeMap<u64, String>,
    removing: Vec<Removing>,
    /// The cards of those whose app is gone or wants them no more.
    gone: Vec<Id>,
    /// The apps that wait for their next card, whatever it asks for.
    app_pauses: Pauses,
    /// The launchers, by their full ID, that wait for their next card.
    pauses: Pauses,
    /// The bundles' launchers, once bundled said them.
    list: Option<Vec<Launcher>>,
    /// Those that are gone and that their app let go of, until the list has
    /// them no more.
    let_go: BTreeSet<String>,
    /// Where bundled answers.
    socket: PathBuf,
    worker: Option<Worker>,
}

impl AddedLaunchers {
    /// No launcher, for a desktop that serves on `display`.
    pub fn new(display: &DisplayHandle) -> AddedLaunchers {
        AddedLaunchers {
            display: display.clone(),
            objects: Vec::new(),
            wanted: Vec::new(),
            last: 0,
            pictures: BTreeMap::new(),
            removing: Vec::new(),
            gone: Vec::new(),
            app_pauses: Pauses::from_the(REFUSED_MOST),
            pauses: Pauses::default(),
            list: None,
            let_go: BTreeSet::new(),
            socket: SOCKET.into(),
            worker: None,
        }
    }

    /// Sends the event `opcode` with `args` from `object`. An object whose
    /// program is gone hears nothing.
    fn tell(&self, object: &ObjectId, opcode: u16, args: Vec<Argument<ObjectId, RawFd>>) {
        let event = Message { sender_id: object.clone(), opcode, args: args.into_iter().collect() };
        let _ = self.display.backend_handle().send_event(event);
    }

    fn refuse(&self, object: &ObjectId, word: &str, reason: Reason) {
        self.tell(object, object::REFUSED, vec![text(word), Argument::Uint(reason as u32)]);
    }

    /// Has `job` done on the thread, which is started for the first. Returns
    /// whether it will be.
    fn does(&mut self, job: Job) -> bool {
        if self.worker.is_none() {
            match Worker::start(self.socket.clone()) {
                Ok(worker) => self.worker = Some(worker),
                Err(why) => log::say(&format!("apps add no launchers: {why}")),
            }
        }
        self.worker.as_ref().is_some_and(|worker| worker.does(job))
    }

    /// What to wait on until [`AddedLaunchers::hear`] has something to hear.
    pub fn waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.worker.as_ref().map(Worker::waited_on)
    }

    /// The launchers of the app of `bundle`, those that it added too.
    fn of_app<'a>(&'a self, bundle: &'a str) -> impl Iterator<Item = &'a Launcher> {
        self.list.iter().flatten().filter(move |one| word_of(one, bundle).is_some())
    }

    /// The launcher of the full ID `id` as the list has it, if an app added
    /// it.
    fn added(&self, id: &str) -> Option<&Launcher> {
        self.list.iter().flatten().find(|launcher| launcher.added && launcher.id == id)
    }

    /// Whether the list says that the launcher `word` of `bundle` is gone.
    fn is_gone(&self, bundle: &str, word: &str) -> bool {
        self.of_app(bundle).any(|one| one.removed.iter().any(|gone| gone == word))
    }

    /// A program made the object `id`. An app is the bundle `bundle`. One
    /// object too many is told nothing, and what it asks is refused.
    pub fn bound(&mut self, id: ObjectId, bundle: Option<String>) {
        if self.objects.iter().filter(|bound| bound.bundle == bundle).count() < OBJECTS_MOST {
            self.objects.push(Bound { id, bundle, ready: false, told: BTreeSet::new() });
            self.tell_list(self.objects.len() - 1);
        }
    }

    /// The object `id` is gone at `now_ns`, or its program is: what it asked
    /// the person is taken back.
    pub fn unbound(&mut self, now_ns: u64, id: &ObjectId) {
        self.objects.retain(|bound| bound.id != *id);
        self.take_back(now_ns, |wanted| wanted.object == *id);
    }

    /// The bundles' launchers are `list`, as bundled lists them.
    pub fn set_list(&mut self, list: &[Launcher]) {
        self.list = Some(list.to_vec());
        for at in 0..self.objects.len() {
            self.tell_list(at);
        }
        let stays = self.let_go.iter().filter(|id| {
            id.split_once('/').is_some_and(|(bundle, word)| self.is_gone(bundle, word))
        });
        self.let_go = stays.cloned().collect();
        // The person removed what the app would change, in Settings or the
        // Super menu, while the card waits.
        let changes: Vec<u64> = self
            .wanted
            .iter()
            .filter(|wanted| matches!(wanted.step, Step::Asked { old: Some(_), .. }))
            .filter(|wanted| self.is_gone(&wanted.bundle, &wanted.word))
            .map(|wanted| wanted.number)
            .collect();
        for wanted in self.take_out(|wanted| changes.contains(&wanted.number)) {
            self.refuse(&wanted.object, &wanted.word, Reason::Declined);
        }
        self.end_removed();
        self.end_kept();
    }

    /// Ends the removals that bundled did and its list shows.
    fn end_removed(&mut self) {
        let mut removing = std::mem::take(&mut self.removing);
        removing.retain(|one| !one.done || self.added(&one.id).is_some());
        self.removing = removing;
    }

    /// Tells the apps of what they want and bundled keeps that it is there,
    /// once the list has it.
    fn end_kept(&mut self) {
        let there = |wanted: &Wanted| match &wanted.step {
            Step::Kept { file } => self.has(wanted, file),
            _ => false,
        };
        let ends: Vec<usize> =
            (0..self.wanted.len()).filter(|at| there(&self.wanted[*at])).collect();
        for at in ends.into_iter().rev() {
            self.end(at, Ok(()));
        }
    }

    /// Tells the object at place `at`, if the list has its app, which
    /// launchers the app added, once, and those that are gone, each once. An
    /// app that is not in the list, as while it is installed anew, is told
    /// nothing.
    fn tell_list(&mut self, at: usize) {
        let bound = &self.objects[at];
        let Some(bundle) = &bound.bundle else { return };
        if !self.of_app(bundle).any(|one| one.adds) {
            return;
        }
        let removed = self.of_app(bundle).flat_map(|one| &one.removed);
        let gone: BTreeSet<String> =
            removed.filter(|word| !self.let_go.contains(&full(bundle, word))).cloned().collect();
        let mut events = Vec::new();
        if !bound.ready {
            let added = self.of_app(bundle).filter(|one| one.added);
            let words = added.filter_map(|one| word_of(one, bundle));
            events.extend(words.map(|word| (object::LISTED, Some(word))));
        }
        let untold = gone.iter().filter(|word| !bound.told.contains(*word));
        events.extend(untold.map(|word| (object::REMOVED, Some(word.as_str()))));
        if !bound.ready {
            events.push((object::READY, None));
        }
        for (opcode, word) in events {
            self.tell(&bound.id, opcode, word.into_iter().map(text).collect());
        }
        let bound = &mut self.objects[at];
        (bound.ready, bound.told) = (true, gone);
    }

    /// Whether the list has `wanted` with the picture `file`.
    fn has(&self, wanted: &Wanted, file: &str) -> bool {
        self.of_app(&wanted.bundle).any(|launcher| wanted.is(launcher, file))
    }

    /// Takes out what `is` finds of what apps want, and has its cards gone.
    fn take_out(&mut self, is: impl Fn(&Wanted) -> bool) -> Vec<Wanted> {
        let out: Vec<Wanted> = self.wanted.extract_if(.., |wanted| is(wanted)).collect();
        self.gone.extend(out.iter().filter_map(|wanted| match wanted.step {
            Step::Asked { card, .. } => card,
            _ => None,
        }));
        out
    }

    /// As [`AddedLaunchers::take_out`], where an app takes it back at
    /// `now_ns`: a card that shows counts against the app.
    fn take_back(&mut self, now_ns: u64, is: impl Fn(&Wanted) -> bool) -> Vec<Wanted> {
        let out = self.take_out(is);
        for wanted in &out {
            if matches!(wanted.step, Step::Asked { shown: true, .. }) {
                self.app_pauses.took_back(now_ns, &wanted.bundle);
            }
        }
        out
    }

    /// The program of the object `id` adds at `now_ns` the launcher `word`,
    /// called `name` and with the words `summary`. Its picture is in `file`,
    /// with `side` pixels on a side.
    ///
    /// # Errors
    ///
    /// What the program did wrong.
    pub fn add(
        &mut self,
        now_ns: u64,
        id: &ObjectId,
        [word, name, summary]: [&str; 3],
        (file, side): (OwnedFd, u32),
    ) -> Result<(), Fault> {
        check_added_id(word).map_err(|_| Fault::BadText)?;
        if name.len() > TEXT_MOST || summary.len() > TEXT_MOST {
            return Err(Fault::BadText);
        }
        if !SIDES.contains(&side) {
            return Err(Fault::BadPicture);
        }
        let bytes = InFile::new(file, (side, side), side * 4).and_then(|file| file.read());
        let pixels = Pixels { size: (side, side), bytes: bytes.map_err(|_| Fault::BadPicture)? };
        let Some(bound) = self.objects.iter().find(|bound| bound.id == *id) else {
            self.refuse(id, word, Reason::Full);
            return Ok(());
        };
        let bundle = match self.may_add(bound, word) {
            Ok(bundle) => bundle.to_owned(),
            Err(reason) => {
                self.refuse(id, word, reason);
                return Ok(());
            }
        };
        let (name, summary) = (fitted(name, NAME_MAX), fitted(summary, SUMMARY_MAX));
        self.take_back(now_ns, |wanted| wanted.object == *id && wanted.word == word);
        self.last += 1;
        let number = self.last;
        if check_name(&name).is_err() || !self.does(Job::Picture { number, pixels }) {
            self.refuse(id, word, Reason::Failed);
            return Ok(());
        }
        self.pictures.insert(number, bundle.clone());
        let (object, word, step) = (id.clone(), word.to_owned(), Step::Pictured);
        self.wanted.push(Wanted { number, object, bundle, word, name, summary, step });
        Ok(())
    }

    /// The bundle of `bound`, if it may add the launcher `word`, or why not.
    fn may_add<'a>(&self, bound: &'a Bound, word: &str) -> Result<&'a str, Reason> {
        let bundle = bound.bundle.as_deref().ok_or(Reason::NotDeclared)?;
        if self.of_app(bundle).next().is_none() {
            return Err(Reason::Failed);
        }
        if !self.of_app(bundle).any(|launcher| launcher.adds) {
            return Err(Reason::NotDeclared);
        }
        let id = full(bundle, word);
        let same = self.of_app(bundle).find(|launcher| launcher.id == id);
        let of_person = self.list.iter().flatten().filter(|launcher| launcher.added).count();
        let of_app = self.of_app(bundle).filter(|launcher| launcher.added).count();
        let made = self.pictures.values().filter(|its| *its == bundle).count();
        let others = self.wanted.iter().filter(|wanted| !matches!(wanted.step, Step::Pictured));
        let waiting = made + others.filter(|wanted| wanted.bundle == bundle).count();
        match same {
            // It is the manifest's.
            Some(launcher) if !launcher.added => Err(Reason::Failed),
            None if of_app >= OF_APP_MAX || of_person >= OF_PERSON_MAX => Err(Reason::Full),
            _ if waiting >= OF_APP_MAX => Err(Reason::Full),
            _ => Ok(bundle),
        }
    }

    /// The program of the object `id` removes at `now_ns` its app's launcher
    /// `word`.
    ///
    /// # Errors
    ///
    /// What the program did wrong.
    pub fn remove(&mut self, now_ns: u64, id: &ObjectId, word: &str) -> Result<(), Fault> {
        check_added_id(word).map_err(|_| Fault::BadText)?;
        let Some(bound) = self.objects.iter().find(|bound| bound.id == *id) else {
            self.refuse(id, word, Reason::Full);
            return Ok(());
        };
        let Some(bundle) = bound.bundle.clone() else {
            self.refuse(id, word, Reason::NotDeclared);
            return Ok(());
        };
        let whole = full(&bundle, word);
        let mut there = self.added(&whole).is_some();
        for wanted in
            self.take_back(now_ns, |wanted| wanted.bundle == bundle && wanted.word == word)
        {
            there |= matches!(wanted.step, Step::Kept { .. });
            self.refuse(&wanted.object, word, Reason::Failed);
        }
        if !there {
            self.tell(id, object::REMOVED, vec![text(word)]);
            return Ok(());
        }
        // The list says that it is gone, and then the app is told: once,
        // however often it asked.
        if let Some(one) = self.removing.iter_mut().find(|one| one.id == whole) {
            if !one.objects.contains(id) {
                one.objects.push(id.clone());
            }
        } else if self.does(Job::Remove { id: whole.clone() }) {
            self.removing.push(Removing { id: whole, objects: vec![id.clone()], done: false });
        } else {
            self.refuse(id, word, Reason::Failed);
        }
        Ok(())
    }

    /// The program of the object `id` let go of what it kept for its app's
    /// launcher `word`, which is gone: nobody has to be told of it any more.
    ///
    /// # Errors
    ///
    /// What the program did wrong.
    pub fn let_go(&mut self, id: &ObjectId, word: &str) -> Result<(), Fault> {
        check_added_id(word).map_err(|_| Fault::BadText)?;
        let bound = self.objects.iter().find(|bound| bound.id == *id);
        let Some(bundle) = bound.and_then(|bound| bound.bundle.as_deref()) else {
            return Ok(());
        };
        let whole = full(bundle, word);
        if self.is_gone(bundle, word) && self.let_go.insert(whole.clone()) {
            // The log says where it is not done: the app is then told again
            // once the desktop is started anew.
            self.does(Job::LetGo { id: whole });
        }
        Ok(())
    }

    /// Hears at `now_ns` what came of what the thread does.
    pub fn hear(&mut self, now_ns: u64) {
        for done in self.worker.as_mut().map_or_default(Worker::done) {
            match done {
                Done::Pictured(number, picture) => {
                    self.pictures.remove(&number);
                    self.pictured(now_ns, number, picture);
                }
                Done::Kept(_, true) => self.end_kept(),
                Done::Kept(number, false) => {
                    let at = self.wanted.iter().position(|wanted| wanted.number == number);
                    if let Some(at) = at {
                        self.end(at, Err(Reason::Failed));
                    }
                }
                Done::Removed(id, went) => self.removed(&id, went),
            }
        }
    }

    /// bundled removed the launcher of the full ID `id`, or `went` is false.
    fn removed(&mut self, id: &str, went: bool) {
        let Some(at) = self.removing.iter().position(|one| one.id == id) else { return };
        if went {
            self.removing[at].done = true;
            return self.end_removed();
        }
        let one = self.removing.remove(at);
        let word = id.split_once('/').map_or("", |(_, word)| word);
        for object in &one.objects {
            self.refuse(object, word, Reason::Failed);
        }
    }

    /// Ends what the app wants at place `at`, and tells it that it has it or
    /// why not.
    fn end(&mut self, at: usize, came: Result<(), Reason>) {
        let wanted = self.wanted.remove(at);
        match came {
            Ok(()) => self.tell(&wanted.object, object::ADDED, vec![text(&wanted.word)]),
            Err(reason) => self.refuse(&wanted.object, &wanted.word, reason),
        }
    }

    /// The picture of what is wanted as `number` is made: `picture`, or it
    /// makes none. The person is asked at `now_ns`, unless it is there.
    fn pictured(&mut self, now_ns: u64, number: u64, picture: Option<Picture>) {
        let at = self.wanted.iter().position(|wanted| wanted.number == number);
        let Some(at) = at else { return };
        let Some(picture) = picture else { return self.end(at, Err(Reason::Failed)) };
        let wanted = &self.wanted[at];
        let id = wanted.id();
        // One that is about to go is not there.
        let goes = self.removing.iter().any(|one| one.id == id);
        if !goes && self.has(wanted, &picture.file) {
            return self.end(at, Ok(()));
        }
        if self.app_pauses.holds(now_ns, &wanted.bundle) || self.pauses.holds(now_ns, &id) {
            return self.end(at, Err(Reason::Declined));
        }
        let asked = |other: &&Wanted| {
            other.bundle == wanted.bundle && matches!(other.step, Step::Asked { .. })
        };
        if self.wanted.iter().filter(asked).count() >= ASKED_MOST {
            return self.end(at, Err(Reason::Full));
        }
        let there = self.added(&id).filter(|_| !goes);
        let old = there.map(|launcher| launcher.name.clone());
        self.wanted[at].step = Step::Asked { picture, old, card: None, shown: false };
    }

    /// Has the `cards` ask what waits for the person at `now_ns`, and no more
    /// what does not. Each names the app as the menus do, by `launchers`.
    pub fn settle(&mut self, now_ns: u64, launchers: &Launchers, dress: &Dress, cards: &mut Cards) {
        for gone in std::mem::take(&mut self.gone) {
            cards.withdraw(dress, now_ns, gone);
        }
        for wanted in &mut self.wanted {
            let Step::Asked { picture, old, card: None, .. } = &wanted.step else { continue };
            let app = launchers.name_of(&wanted.bundle);
            let app = shown(app.as_deref().unwrap_or(&wanted.bundle));
            let sheet = wanted.sheet(&app, picture, old.as_deref());
            let owner = Owner::App(wanted.bundle.clone());
            let asked = cards.ask(now_ns, owner, Place::Patient, sheet);
            if let Step::Asked { card, .. } = &mut wanted.step {
                *card = Some(asked);
            }
        }
    }

    /// Of the card `id`, `told` was told at `now_ns`. Returns whether it is a
    /// card of these.
    pub fn told(&mut self, now_ns: u64, id: Id, told: Told) -> bool {
        let is_this = |wanted: &Wanted| matches!(wanted.step, Step::Asked { card: Some(card), .. } if card == id);
        let Some(at) = self.wanted.iter().position(is_this) else { return false };
        match told {
            Told::Shown => {
                if let Step::Asked { shown, .. } = &mut self.wanted[at].step {
                    *shown = true;
                }
            }
            Told::Answered(answer) if answer.button == YES => self.allowed(at),
            Told::Answered(_) | Told::Unanswered => self.declined(now_ns, at),
            // The person did not leave it unanswered: they were not there,
            // or it never showed.
            Told::Waited | Told::Away => self.end(at, Err(Reason::Declined)),
        }
        true
    }

    /// The person allows what is wanted at place `at`.
    fn allowed(&mut self, at: usize) {
        let wanted = &mut self.wanted[at];
        let step = std::mem::replace(&mut wanted.step, Step::Pictured);
        let Step::Asked { picture, .. } = step else { return };
        wanted.step = Step::Kept { file: picture.file };
        self.app_pauses.forget(&wanted.bundle);
        self.pauses.forget(&wanted.id());
        let job = Job::Keep {
            number: wanted.number,
            id: wanted.id(),
            name: wanted.name.clone(),
            summary: wanted.summary.clone(),
            png: picture.png,
        };
        if !self.does(job) {
            self.end(at, Err(Reason::Failed));
        }
    }

    /// The card of what is wanted at place `at` brought no yes at `now_ns`:
    /// the app has the next one for it after a pause, and after so many in a
    /// row the next for any. What waits and would have to is refused with it.
    fn declined(&mut self, now_ns: u64, at: usize) {
        let (bundle, id) = (self.wanted[at].bundle.clone(), self.wanted[at].id());
        self.end(at, Err(Reason::Declined));
        self.pauses.begin(now_ns, &id);
        self.app_pauses.begin(now_ns, &bundle);
        let all = self.app_pauses.holds(now_ns, &bundle);
        let waits = |wanted: &Wanted| {
            matches!(wanted.step, Step::Asked { .. })
                && (wanted.id() == id || all && wanted.bundle == bundle)
        };
        for wanted in self.take_out(waits) {
            self.refuse(&wanted.object, &wanted.word, Reason::Declined);
        }
    }
}

/// What a program that has the global is given: the global itself, which each
/// object is made from, and the object's data. Neither keeps anything: what
/// an object knows is in [`AddedLaunchers`].
#[derive(Debug)]
struct Offer;

/// Offers the global on `display`. It stays for as long as the display does.
pub fn offer(display: &DisplayHandle) -> GlobalId {
    display.backend_handle().create_global::<Shell>(&LAUNCHERS, LAUNCHERS.version, Arc::new(Offer))
}

impl GlobalHandler<Shell> for Offer {
    fn bind(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        client: ClientId,
        _global: GlobalId,
        id: ObjectId,
    ) -> Arc<dyn ObjectData<Shell>> {
        let data: Option<Arc<dyn ClientData>> = handle.get_client_data(client).ok();
        let peer = data.as_ref().and_then(|data| data.downcast_ref::<Peer>());
        let bundle = peer.and_then(Peer::app).map(str::to_owned);
        shell.added_launchers.bound(id, bundle);
        self
    }
}

/// What a request asks of `launchers`, or what the program did wrong.
fn asked(launchers: &mut AddedLaunchers, request: Message<ObjectId, OwnedFd>) -> Result<(), Fault> {
    fn read(text: &CString) -> Result<&str, Fault> {
        text.to_str().map_err(|_| Fault::BadText)
    }
    let now_ns = monotonic_ns();
    let Message { sender_id, opcode, args } = request;
    let mut args = args.into_iter();
    let mut next = || args.next();
    match (opcode, next(), next(), next(), next(), next()) {
        (object::REMOVE, Some(Argument::Str(Some(word))), ..) => {
            launchers.remove(now_ns, &sender_id, read(&word)?)
        }
        (object::LET_GO, Some(Argument::Str(Some(word))), ..) => {
            launchers.let_go(&sender_id, read(&word)?)
        }
        (
            object::ADD,
            Some(Argument::Str(Some(word))),
            Some(Argument::Str(Some(name))),
            Some(Argument::Str(Some(summary))),
            Some(Argument::Fd(file)),
            Some(Argument::Uint(side)),
        ) => {
            let texts = [read(&word)?, read(&name)?, read(&summary)?];
            launchers.add(now_ns, &sender_id, texts, (file, side))
        }
        // `destroy` has no arguments and is told of in `destroyed`.
        _ => Ok(()),
    }
}

impl ObjectData<Shell> for Offer {
    fn request(
        self: Arc<Self>,
        handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        request: Message<ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn ObjectData<Shell>>> {
        let id = request.sender_id.clone();
        match asked(&mut shell.added_launchers, request) {
            Ok(()) => {}
            Err(Fault::BadText) => {
                let said = c"an ID is no word of a launcher, or a text is too long or not UTF-8";
                handle.post_error(id, object::BAD_TEXT, said.to_owned());
            }
            Err(Fault::BadPicture) => {
                let said = c"the picture is of another size, or not whole in a sealed file";
                handle.post_error(id, object::BAD_PICTURE, said.to_owned());
            }
        }
        None
    }

    fn destroyed(
        self: Arc<Self>,
        _handle: &Handle,
        shell: &mut Shell,
        _client: ClientId,
        id: ObjectId,
    ) {
        shell.added_launchers.unbound(monotonic_ns(), &id);
    }
}
