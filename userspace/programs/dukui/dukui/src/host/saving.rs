// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When the app's windows are saved and opened again (sections 21.2 and
//! 21.3 of the design). `restore.rs` has the files' forms, `keep.rs` what
//! a window keeps by itself.
//!
//! Every window that is not `.private()` leaves its place in
//! `places.toml`: as it closes, and with the others at each save. The
//! windows whose component implements `Restore` are listed in
//! `windows.toml` too, while they are open. Both are saved 30 seconds
//! after a batch that ran a command, and as the person signs out. An app
//! that ends because its last window closed leaves an empty list.
//!
//! At the start, the windows of the list open in place of the app's first
//! window. A bug that comes with their state would end the app at every
//! start, so a file ([`MARKER`]) says that a restore is under way from
//! before it begins until ten seconds after every window it opened has
//! drawn a frame. An app that starts and finds it opens its first window
//! instead, sets the list aside ([`HELD`]), and offers to try once more.
//! When windows do not come back, look for those files in `.dukui/` of
//! the app's data folder, and in the app's log.

use std::any::TypeId;
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use dukui_platform::{Claim, NAME_MOST, Platform};
use toml::Value;

use super::notices::Told;
use super::opening::MadeWindow;
#[cfg(feature = "testing")]
use super::windows::AppAsk;
use super::windows::{Opening, nanos, or_logged};
use super::{AppHost, WindowHost};
use crate::DateTime;
use crate::chain::{self, Mark, SavedMark};
use crate::context;
use crate::document::Stopped;
use crate::ids::InstanceId;
use crate::keep::{Here, Place};
use crate::layout::Splits;
use crate::log;
use crate::recording::batch::Opened;
use crate::restore::{
    self, Draft, Places, Reopened, Restorer, SavedWindow, SavedWindows, kind_name,
};
use crate::stored::disk::{Disk, digest};
use crate::stored::encode::{Tree, Unknown};
use crate::stored::store::{FileId, OWN};
#[cfg(feature = "testing")]
use crate::testing::Ending;
use crate::window::{MakeRoot, UniqueKey, WindowId as PublicId, WindowKind, WindowSpec};

/// How long after a command the windows are saved.
const SAVE_AFTER: Duration = Duration::from_secs(30);

/// How long the restored windows show before the restore counts as done.
const RESTORED_AFTER: Duration = Duration::from_secs(10);

/// The list of the windows to open again.
const WINDOWS: &str = "windows";

/// A list whose restore did not end, kept for one more try and for a bug
/// report.
const HELD: &str = "windows-held";

/// A copy of the last list with a window whose state could not be read,
/// kept for a bug report.
const UNREAD: &str = "windows-unread";

/// The places of the app's windows.
const PLACES: &str = "places";

/// Says that a restore is under way: it holds the name of its list.
const MARKER: &str = "restoring";

/// Says that an app with documents runs: it holds when that began. A start
/// that finds it follows an end that was not the app's own.
const RUNNING: &str = "running";

/// What a window is saved as.
#[derive(Default)]
pub(super) struct Lasting {
    /// Its component's kind.
    kind: String,
    /// The lasting name its component gives it, if it gives one.
    name: Option<String>,
    /// The options it opened with.
    spec: WindowSpec,
    /// What its component kept in the app's last run under keys that this
    /// build of the app does not know.
    unknown: Option<Unknown>,
}

impl Lasting {
    /// The options the window opened with.
    pub(super) fn spec(&self) -> &WindowSpec {
        &self.spec
    }
}

/// A window of the app's last run, as it opens again.
pub(super) struct Returning {
    place: Place,
    unknown: Option<Unknown>,
}

impl Returning {
    /// A window that kept `place` alone.
    pub(super) fn to(place: Place) -> Returning {
        Returning { place, unknown: None }
    }

    /// The same window, which last kept `place`.
    pub(super) fn at(self, place: Place) -> Returning {
        Returning { place, ..self }
    }
}

/// A saved window that can open again.
struct Ready {
    component: TypeId,
    options: WindowSpec,
    place: Place,
    marks: Vec<SavedMark>,
    /// Its component, or none when it opens as a new window.
    reopened: Option<Reopened>,
    /// What was saved of it, for the app's past, while one is kept.
    noted: Option<String>,
}

/// The restore under way.
struct Restoring {
    /// The list it opens the windows of.
    list: &'static str,
    /// The windows it opened.
    windows: Vec<PublicId>,
    /// When it counts as done, once each of them has drawn a frame.
    done: Option<u64>,
}

/// What the app host keeps to save the app's windows.
#[derive(Default)]
pub(super) struct Saving {
    restorers: Vec<Restorer>,
    /// The files of the windows and of their places, once the app opened
    /// its first window.
    files: Option<(FileId, FileId)>,
    places: Places,
    /// The runtime's count of batches when this was last asked for.
    batches: u64,
    /// When the windows are saved next.
    due: Option<u64>,
    restoring: Option<Restoring>,
    /// The windows of a restore that did not end.
    held: SavedWindows,
}

impl Saving {
    pub(super) fn new(restorers: Vec<Restorer>) -> Saving {
        Saving { restorers, ..Saving::default() }
    }

    fn restorer(&self, kind: &str) -> Option<&Restorer> {
        self.restorers.iter().find(|restorer| restorer.kind == kind)
    }
}

/// The file `name` of DukUI's own in the app's data folder `data`.
fn own_file(data: &Path, name: &str) -> PathBuf {
    data.join(OWN).join(format!("{name}.toml"))
}

/// Logs that `what` failed, unless it did not or there was nothing there.
fn logged(what: &str, done: io::Result<()>) {
    if let Err(error) = done
        && error.kind() != io::ErrorKind::NotFound
    {
        log::info(format_args!("{what}: {error}"));
    }
}

/// Reads `disk`, whose list or places start empty when it holds none.
fn load<T: Default + serde::Serialize + serde::de::DeserializeOwned>(disk: &Disk) -> T {
    let tree = |value: &T| Tree::of(value).unwrap_or(Tree::List(Vec::new()));
    disk.load(tree).value.unwrap_or_default()
}

/// Reads the list of windows in `disk`, at `now`. What another program
/// wrote there is no one's that can be told, so each window of it is
/// marked, as a stored model's state is (section 8.4 of the design).
fn load_windows(disk: &Disk, now: DateTime) -> SavedWindows {
    let loaded = disk.load(|value| Tree::of(value).unwrap_or(Tree::List(Vec::new())));
    let mut saved: SavedWindows = loaded.value.unwrap_or_default();
    if loaded.foreign {
        for window in &mut saved.windows {
            window.marks.push(SavedMark::of_another_program(WINDOWS, Some(now)));
        }
    }
    saved
}

/// `saved` with a window for each draft of the app's documents that none of
/// them has.
fn with_drafts(saved: SavedWindows) -> SavedWindows {
    match context::desk() {
        Some(desk) => desk.with_drafts(saved),
        None => saved,
    }
}

impl<P: Platform> AppHost<P> {
    /// An app with documents runs: its desk is told how the last run ended.
    fn begin_run(&mut self) {
        let Some(desk) = context::desk() else { return };
        let now = self.app.runtime.now();
        let up = Duration::from_nanos((self.app.clock)());
        let marker = self.app.runtime.store().folder().join(OWN).join(RUNNING);
        desk.last_run(fs::read_to_string(&marker).ok().map(|began| {
            let began: Option<DateTime> = began.trim().parse().ok();
            let was_off = began.is_some_and(|began| began + up < now);
            if was_off { Stopped::Computer } else { Stopped::App }
        }));
        self.note_run();
    }

    /// Notes that an app with documents runs, until [`AppHost::end_run`].
    pub(super) fn note_run(&mut self) {
        if context::desk().is_none() {
            return;
        }
        let now = self.app.runtime.now().to_string();
        let folder = self.app.runtime.store().folder().join(OWN);
        let noted = fs::create_dir_all(&folder).and_then(|()| fs::write(folder.join(RUNNING), now));
        logged("that the app runs could not be noted", noted);
    }

    /// The app ends, or may at any time from now on, with nothing lost.
    pub(super) fn end_run(&mut self) {
        if context::desk().is_some() {
            let marker = self.app.runtime.store().folder().join(OWN).join(RUNNING);
            logged("that the app ended could not be noted", fs::remove_file(marker));
        }
    }

    /// Reads what the last run saved, and opens its windows again, the one
    /// the person used last on behalf of whom `claim` says.
    pub(super) fn open_saved(&mut self, claim: Option<&Claim>) {
        self.begin_run();
        let now = self.app.runtime.now();
        self.app.runtime.load_emoji();
        let store = self.app.runtime.store();
        self.app.shared.used_colors.load(store);
        let data = store.folder().to_path_buf();
        let places = store.disk(&format!("{OWN}/{PLACES}"));
        self.saving.places = load(&places);
        let marker = data.join(OWN).join(MARKER);
        let interrupted = fs::read_to_string(&marker).ok();
        if let Some(list) = &interrupted {
            if list != HELD {
                let set_aside = fs::rename(own_file(&data, WINDOWS), own_file(&data, HELD));
                logged("the windows that were not restored could not be set aside", set_aside);
            }
            logged("a restore's record could not be removed", fs::remove_file(&marker));
            let held = load_windows(&Disk::new(own_file(&data, HELD)), now);
            self.saving.held = with_drafts(held);
            if !self.saving.held.windows.is_empty() {
                log::info(format_args!(
                    "the app's windows were not opened again: it quit while it was opening them. \
                     What was saved of them is in {}",
                    own_file(&data, HELD).display()
                ));
                self.app.notices.tell(Told::NotRestored);
            }
        }
        let store = self.app.runtime.store();
        let windows = store.disk(&format!("{OWN}/{WINDOWS}"));
        let mut saved = load_windows(&windows, now);
        if interrupted.is_none() {
            saved = with_drafts(saved);
        }
        self.saving.files = Some((store.own(windows), store.own(places)));
        self.restore(saved, WINDOWS, claim);
    }

    /// Takes the files the windows are kept in without opening any: a
    /// recording has those there were.
    pub(super) fn keep_files(&mut self) {
        self.app.runtime.load_emoji();
        let store = self.app.runtime.store();
        self.app.shared.used_colors.load(store);
        let places = store.disk(&format!("{OWN}/{PLACES}"));
        let windows = store.disk(&format!("{OWN}/{WINDOWS}"));
        self.saving.places = load(&places);
        self.saving.files = Some((store.own(windows), store.own(places)));
    }

    /// The marks on the windows of the last run, for an app that opens none
    /// of them yet. One with no number is on none the service knows.
    pub(super) fn saved_marks(&mut self) -> Vec<Mark> {
        let file = own_file(self.app.runtime.store().folder(), WINDOWS);
        let saved = load_windows(&Disk::new(file), self.app.runtime.now());
        let marks = saved.windows.into_iter().flat_map(|window| window.marks);
        marks.filter(SavedMark::has_number).map(|mark| mark.into_mark().1).collect()
    }

    /// Opens the windows of the restore that did not end, as the person
    /// asked.
    pub(super) fn restore_held(&mut self) {
        let held = std::mem::take(&mut self.saving.held);
        self.restore(held, HELD, Some(&Claim::Person));
    }

    /// Opens the windows `saved` holds, of the list `list`, each after the
    /// one it belongs to. The last of those that open, which the person used
    /// last, comes forward on behalf of whom `claim` says, and the others
    /// behind it.
    fn restore(&mut self, saved: SavedWindows, list: &'static str, claim: Option<&Claim>) {
        if saved.windows.is_empty() || self.saving.restorers.is_empty() {
            return;
        }
        let folder = self.app.runtime.store().folder().join(OWN);
        let recorded =
            fs::create_dir_all(&folder).and_then(|()| fs::write(folder.join(MARKER), list));
        logged("a restore could not be recorded", recorded);
        self.saving.restoring = Some(Restoring { list, windows: Vec::new(), done: None });
        let owners: Vec<Option<usize>> = saved
            .windows
            .iter()
            .map(|window| window.owner.and_then(|owner| usize::try_from(owner).ok()))
            .collect();
        let only = saved.windows.len() == 1;
        let ready = saved.windows.into_iter().map(|window| self.ready(window, list, only));
        let mut waiting: Vec<Option<Ready>> = ready.collect();
        // A window whose owner does not open, or that is said to own
        // itself, does not either: it would close with its owner.
        let mut order: Vec<usize> = Vec::new();
        while let Some(next) = (0..waiting.len()).find(|index| {
            waiting[*index].is_some()
                && !order.contains(index)
                && owners[*index].is_none_or(|owner| order.contains(&owner))
        }) {
            order.push(next);
        }
        let front = order.iter().copied().max();
        let mut opened: Vec<Option<InstanceId>> = vec![None; waiting.len()];
        for index in order {
            let Some(window) = waiting[index].take() else { continue };
            let owner = owners[index].and_then(|owner| opened[owner]);
            if owners[index].is_some() && owner.is_none() {
                continue;
            }
            let claim = if front == Some(index) { claim.cloned() } else { Some(Claim::Nobody) };
            opened[index] = self.restore_window(window, owner, claim);
        }
        // The list is in the order the windows were used in.
        for root in opened.into_iter().flatten() {
            self.app.runtime.window_used(root);
        }
    }

    /// Makes what the window `saved` was kept of, of the list `list`, or
    /// returns none if the window does not open: one the app no longer
    /// restores, or whose state cannot be read, which opens as new if it is
    /// of the app's first kind. An app of a single window has a new one only
    /// if this is the `only` window that was saved.
    fn ready(&mut self, saved: SavedWindow, list: &str, only: bool) -> Option<Ready> {
        let noted = self.app.runtime.is_noted().then(|| toml::to_string(&saved).ok()).flatten();
        let SavedWindow { component: kind, name, options, place, marks, saved, .. } = saved;
        let Some(restorer) = self.saving.restorer(&kind) else {
            log::info(format_args!("the app no longer restores its {kind} windows, as {name}"));
            return None;
        };
        let component = restorer.component;
        let reopened = match (restorer.open)(saved) {
            Ok(reopened) => Some(reopened),
            Err(why) => {
                log::info(format_args!(
                    "the {kind} window {name} opens as a new one, since what was saved of it \
                     cannot be read: {why}"
                ));
                let data = self.app.runtime.store().folder().to_path_buf();
                let copied = fs::copy(own_file(&data, list), own_file(&data, UNREAD));
                logged("the saved windows could not be kept aside", copied.map(drop));
                if !self.opens_afresh(component, only) {
                    return None;
                }
                None
            }
        };
        Some(Ready { component, options: options.sound(), place, marks, reopened, noted })
    }

    /// Opens `window`, which belongs to the window of `owner`, and returns
    /// its root, or none if it did not open.
    fn restore_window(
        &mut self,
        window: Ready,
        owner: Option<InstanceId>,
        claim: Option<Claim>,
    ) -> Option<InstanceId> {
        let Ready { component, options: spec, place, marks, reopened, noted } = window;
        let Some(Reopened { make, unknown }) = reopened else {
            return self.open_afresh(component, claim);
        };
        let public = PublicId::new();
        context::window_asked(public, component, spec.unique.clone());
        let belongs_to = owner.and_then(|owner| self.app.runtime.place_noted(owner));
        if let Some(window) = noted {
            self.app.runtime.note_open(Opened::Again { window, owner: belongs_to });
        }
        let root = self.app.runtime.made_with(chain::window_marks(marks), make);
        let returning = Some(Returning { place, unknown });
        or_logged(self.open_window(
            public,
            root,
            &spec,
            Opening { owner, returning, claim, beside: None },
        ));
        if !self.windows.iter().any(|window| window.root == root) {
            return None;
        }
        if let Some(restoring) = &mut self.saving.restoring {
            restoring.windows.push(public);
        }
        Some(root)
    }

    /// The window that `saved`, of a recording, was kept of, and what it
    /// returns to, or none if the app cannot open it again.
    pub(super) fn window_again(&self, saved: SavedWindow) -> Option<(MadeWindow, Returning)> {
        let SavedWindow { component: kind, options, place, marks, saved, .. } = saved;
        let restorer = self.saving.restorer(&kind)?;
        let Reopened { make, unknown } = (restorer.open)(saved).ok()?;
        let marks = chain::window_marks(marks);
        let make: MakeRoot = Box::new(move |runtime| runtime.made_with(marks, make));
        let window = MadeWindow { component: restorer.component, make, spec: options.sound() };
        Some((window, Returning { place, unknown }))
    }

    /// What the window of `root` is saved as, what it starts with, and the
    /// tables its views read: a window `returning` from the last run has
    /// what it had, and a new one what the last of its name or its kind
    /// left.
    pub(super) fn lasting(
        &mut self,
        root: InstanceId,
        spec: &WindowSpec,
        returning: Option<Returning>,
    ) -> (Lasting, Place, Here) {
        let kind = kind_name(self.app.runtime.component_type(root));
        let name = self.lasting_name(root, &kind);
        self.keep_places();
        let same = |window: &&WindowHost| window.open && window.lasting.kind == kind;
        let shares = |window: &&WindowHost| same(window) && !window.hints.private;
        let bars = match self.windows.iter().find(shares) {
            Some(window) if !spec.private => Rc::clone(&window.here.bars),
            _ => Rc::new(self.saving.places.bars(&kind).into()),
        };
        let (mut place, unknown) = match returning {
            Some(Returning { place, unknown }) => (place, unknown),
            None => {
                let open = self.windows.iter().any(|w| same(&w) && w.lasting.name == name);
                // What was seen in another window is not for a private one
                // to start with, nor the other way about.
                let place = self.saving.places.of(&kind, name.as_deref(), open || spec.private);
                (place, None)
            }
        };
        let splits = Splits::from_saved(std::mem::take(&mut place.splits));
        let here = Here { splits: Rc::new(splits.into()), bars };
        (Lasting { kind, name, spec: spec.clone(), unknown }, place, here)
    }

    /// The name windowd knows a window saved as `lasting` by, under which
    /// it keeps where the window is: its kind with the lasting name its
    /// component gives it. Windows of a kind that gives none, or that
    /// have the same one, are told apart by a number, the first by none. A
    /// private window has no name, so that nothing of it is kept.
    pub(super) fn window_name(&self, lasting: &Lasting) -> Option<String> {
        if lasting.spec.private {
            return None;
        }
        let whole = match &lasting.name {
            Some(name) => format!("{}:{name}", lasting.kind),
            None => lasting.kind.clone(),
        };
        // One of the app's past has a place of its own on the screen.
        let whole = if self.app.past.is_some() { format!("past {whole}") } else { whole };
        // Room is left for a number.
        let whole = if whole.len() > NAME_MOST - 10 { digest(whole.as_bytes()) } else { whole };
        let taken = |name: &String| {
            self.windows.iter().any(|window| window.open && window.named.as_ref() == Some(name))
        };
        let numbered = (2_u32..).map(|number| format!("{whole} {number}"));
        std::iter::once(whole.clone()).chain(numbered).find(|name| !taken(name))
    }

    /// The window at `index` shows something else from now on, which `key`
    /// tells from others: it opens again as that, by another name.
    pub(super) fn is_now_of(&mut self, index: usize, key: Option<UniqueKey>) {
        let root = self.windows[index].root;
        let kind = self.windows[index].lasting.kind.clone();
        let name = self.lasting_name(root, &kind);
        let lasting = &mut self.windows[index].lasting;
        lasting.spec.unique = key;
        if name != lasting.name {
            lasting.name = name;
            self.rename_window(index);
        }
    }

    /// Tells windowd the name of the window at `index` after its component
    /// gave it another.
    fn rename_window(&mut self, index: usize) {
        self.windows[index].named = None;
        let name = self.window_name(&self.windows[index].lasting);
        let window = &mut self.windows[index];
        if let Some(name) = &name
            && let Err(error) = self.app.platform.set_name(window.id, name)
        {
            log::info(format_args!("the window's place is not kept under its new name: {error}"));
        }
        window.named = name;
    }

    /// The lasting name the component of the window of `root` gives it.
    fn lasting_name(&mut self, root: InstanceId, kind: &str) -> Option<String> {
        let name = self.saving.restorer(kind)?.name;
        self.app.runtime.with_component(root, name).flatten()
    }

    /// Keeps the places of the open windows, that of the one used last
    /// at the end.
    fn keep_places(&mut self) {
        for index in self.by_use() {
            self.saving.places.keep_window(&mut self.windows[index]);
        }
    }

    /// Keeps the place `window`, which closed, was left at.
    pub(super) fn keep_place(&mut self, window: &mut WindowHost) {
        self.saving.places.keep_window(window);
    }

    /// The app's open windows, the one the person used last at the end.
    pub(super) fn by_use(&self) -> Vec<usize> {
        let mut open: Vec<usize> =
            (0..self.windows.len()).filter(|&index| self.windows[index].open).collect();
        let used = |root| self.app.runtime.used().iter().position(|used| *used == root);
        open.sort_by_key(|&index| used(self.windows[index].root));
        open
    }

    /// Saves the windows if it is time to at `now`, on the frames' clock,
    /// and ends the restore under way once its windows have shown for long
    /// enough.
    pub(super) fn turn_saving(&mut self, now: u64) {
        if self.saving.files.is_none() {
            return;
        }
        if std::mem::replace(&mut self.saving.batches, self.app.batches) != self.app.batches {
            for index in 0..self.windows.len() {
                let root = self.windows[index].root;
                let kind = self.windows[index].lasting.kind.clone();
                let name = self.lasting_name(root, &kind);
                if name.is_some() && name != self.windows[index].lasting.name {
                    self.windows[index].lasting.name = name;
                    self.rename_window(index);
                }
            }
            self.saving.due.get_or_insert(now.saturating_add(nanos(SAVE_AFTER)));
        }
        if !self.list_stands() && self.saving.due.is_some_and(|due| due <= now) {
            self.save_windows();
        }
        let Some(restoring) = &mut self.saving.restoring else { return };
        if restoring.done.is_none() {
            let shown = |window: &WindowHost| {
                !window.open || window.drawn.is_some() || window.state.suspended
            };
            let mut restored =
                self.windows.iter().filter(|window| restoring.windows.contains(&window.public));
            if restored.all(shown) {
                restoring.done = Some(now.saturating_add(nanos(RESTORED_AFTER)));
            }
        }
        if restoring.done.is_some_and(|done| done <= now) {
            self.end_restore();
        }
    }

    /// When, on the frames' clock, [`AppHost::turn_saving`] has work to do
    /// next.
    pub(super) fn saving_due(&self) -> Option<u64> {
        let restored = self.saving.restoring.as_ref().and_then(|restoring| restoring.done);
        let due = self.saving.due.filter(|_| !self.list_stands());
        due.into_iter().chain(restored).min()
    }

    /// Whether the saved list of windows is not to be written again: while
    /// windows close for a sign-out or a restart, and once they are gone.
    fn list_stands(&self) -> bool {
        self.session.is_closing() || self.leaving.is_some()
    }

    /// The restore ended well: nothing is left of its record, nor of a
    /// list that was held for it.
    fn end_restore(&mut self) {
        let Some(restoring) = self.saving.restoring.take() else { return };
        let data = self.app.runtime.store().folder().to_path_buf();
        let removed = fs::remove_file(data.join(OWN).join(MARKER));
        logged("a restore's record could not be removed", removed);
        if restoring.list == HELD {
            let removed = fs::remove_file(own_file(&data, HELD));
            logged("the windows held for a restore could not be removed", removed);
        }
    }

    /// Saves every window and its place.
    fn save_windows(&mut self) {
        self.saving.due = None;
        self.keep_places();
        let drafts = self.drafts();
        self.write_saved(Some(drafts));
    }

    /// Saves the windows as the person signs out, for the next time they
    /// sign in. The app may end at any time from now on. A list saved
    /// while a window that has closed for the sign-out was open stands.
    pub(super) fn save_for_sign_out(&mut self) {
        self.games_leave();
        if !self.session.closed_some(self.open_count()) {
            self.save_windows();
        }
        self.end_restore();
    }

    /// Has the windows saved at the next turn.
    pub(super) fn save_soon(&mut self) {
        self.saving.due = Some(0);
    }

    /// The app's last window closed: its windows' places are saved, and
    /// none of them opens at its next start, unless they closed for a
    /// sign-out or a restart.
    pub(super) fn save_at_quit(&mut self) {
        let list = (!self.session.is_closing()).then(Vec::new);
        self.write_saved(list);
        self.end_run();
        self.end_restore();
    }

    /// Hands the store the windows of `drafts`, if the list is to be
    /// written, and every place to write.
    fn write_saved(&mut self, drafts: Option<Vec<Draft>>) {
        let Some((windows, places)) = self.saving.files else { return };
        let store = self.app.runtime.store();
        if let Some(drafts) = drafts
            && !self.saving.restorers.is_empty()
        {
            store.put(windows, Box::new(move || restore::list_of(drafts)));
        }
        let kept = self.saving.places.clone();
        store.put(places, Box::new(move || Tree::of(&kept)));
    }

    /// What is saved of each open window that opens again, the one used
    /// last at the end. One that belongs to a window that does not, does
    /// not either.
    fn drafts(&mut self) -> Vec<Draft> {
        let mut saved = self.by_use();
        saved.retain(|&index| {
            let window = &self.windows[index];
            let lasting = &window.lasting;
            !window.hints.private
                && lasting.name.is_some()
                && self.saving.restorer(&lasting.kind).is_some()
        });
        loop {
            let ids: BTreeSet<PublicId> =
                saved.iter().map(|&index| self.windows[index].public).collect();
            let before = saved.len();
            saved.retain(|&index| {
                self.windows[index].owner.is_none_or(|owner| ids.contains(&owner))
            });
            if saved.len() == before {
                break;
            }
        }
        let ids: Vec<PublicId> = saved.iter().map(|&index| self.windows[index].public).collect();
        saved.into_iter().filter_map(|index| self.draft(index, &ids)).collect()
    }

    /// What is saved of the window at `index`, whose owner is one of the
    /// windows `ids`.
    fn draft(&mut self, index: usize, ids: &[PublicId]) -> Option<Draft> {
        let window = &mut self.windows[index];
        let owner = window.owner.and_then(|owner| ids.iter().position(|id| *id == owner));
        let place = window.place();
        let (root, lasting) = (window.root, &window.lasting);
        let saved = SavedWindow {
            component: lasting.kind.clone(),
            name: lasting.name.clone()?,
            options: lasting.spec.clone(),
            owner: owner.and_then(|owner| u32::try_from(owner).ok()),
            place,
            marks: self.app.runtime.window_marks(root),
            saved: Value::Table(toml::Table::new()),
        };
        let unknown = lasting.unknown.clone();
        let save = self.saving.restorer(&lasting.kind)?.save;
        let component = self.app.runtime.with_component(root, save).flatten()?;
        Some(Draft::new(&saved, component, unknown))
    }

    /// Ends the app as `ending` says, with its writes done.
    ///
    /// # Errors
    ///
    /// When the loop cannot run.
    #[cfg(feature = "testing")]
    pub(crate) fn end(&mut self, ending: Ending) -> Result<(), dukui_platform::PlatformError> {
        match ending {
            Ending::Quit => {
                self.app.asks.push(AppAsk::Quit);
                self.turn()?;
                // A window may close only once its last write is done.
                while !self.is_quiet() {
                    let left = self.wake_in();
                    self.wait(std::time::Instant::now() + left)?;
                    self.turn()?;
                }
                for window in self.windows.iter_mut().filter(|window| window.open) {
                    window.enter();
                    window.close(&mut self.app);
                }
                self.run()
            }
            Ending::SignOut => {
                self.signing_out(u32::MAX, false);
                self.turn()?;
                self.finish()
            }
            Ending::Crash => Ok(()),
        }
    }
}

impl Places {
    /// Keeps the place of `window`, unless it is private.
    fn keep_window(&mut self, window: &mut WindowHost) {
        if window.hints.private {
            return;
        }
        let place = window.place();
        let Lasting { kind, name, .. } = &window.lasting;
        self.keep(kind, name.as_deref(), place, &window.here.bars.borrow());
    }
}

impl WindowHost {
    /// What the window keeps now.
    fn place(&mut self) -> Place {
        let place = self.tree.place();
        self.with_splits(place)
    }

    /// What it keeps now, of the elements without an id too.
    pub(super) fn exact_place(&mut self) -> Place {
        let place = self.tree.exact_place();
        self.with_splits(place)
    }

    fn with_splits(&self, place: Place) -> Place {
        let game = self.lasting.spec.kind == WindowKind::Game;
        let full_screen = game.then_some(self.full_screen);
        Place { splits: self.here.splits.borrow().to_save(), full_screen, ..place }
    }
}
