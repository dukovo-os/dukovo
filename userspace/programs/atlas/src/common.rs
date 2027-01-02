// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What every window of Atlas shares: the person's settings of files, the
//! views of their folders and the folders used last, the drives, the places
//! on other computers, what people here share, the connection to docd with
//! the work under way, and what was cut.
//!
//! Each window holds the same `Shared<Common>`. A window asks for a change
//! with a [`CommonCommand`]; it counts at once, in every window, and is
//! written to the disk behind it. When the disk does not take it, what the
//! file holds counts again and [`Common::unwritten`] says so.

use std::cell::{Cell, Ref, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::Arc;

use dukui::prelude::*;
use dukui::{FileRef, Notification};
use file_kit::Language;
use file_kit::drag::Dragged;
use file_kit::drives::{self, Drive, Drives, Room};
use file_kit::household::{self, Household};
use file_kit::lately::{self, Lately};
use file_kit::list::{Only, Setup};
use file_kit::menus::Menu;
use file_kit::menus::{Template, own_templates};
use file_kit::naming;
use file_kit::network::Network;
use file_kit::opening::Table;
use file_kit::phones::{self, Phones};
use file_kit::places::{Places, Where, network_of, phone_of};
use file_kit::search::Finder;
use file_kit::settings::{self, Change, Settings};
use file_kit::views::{self, View, Views};
use file_kit::work::{Docd, Jobs, JobsNews, Step};
use file_work::apps::With;
use file_work::ask::Back;
use file_work::drives::{Ask, Refused};
use file_work::network::{Computer, Place};
use file_work::phones::Phone;
use file_work::places::EVERYONE;
use file_work::plan::{Item as Planned, Seen};
use file_work::shared::Off;
use launchers::openers::Opener;
use settings_file::files::{Files, Look, When};

use crate::apps::{self, Apps};
use crate::asking::{self, Asked, Asking, At};
use crate::network::Others;
use crate::pane::Pane;
use crate::plugged::{self, Plugged};
use crate::sharing::Ways;

/// What the windows share.
pub struct Common {
    places: Places,
    language: Language,
    docd: Docd,
    settings: Settings,
    views: Views,
    lately: Lately,
    apps: Apps,
    /// The apps that open files of each kind.
    openers: Table,
    /// Where bundled(8) is asked.
    bundled: Arc<Path>,
    drives: Drives,
    /// Who is asked for files that are looked for.
    finder: Finder,
    /// What the drives are asked for.
    asking: Asking,
    plugged: Plugged,
    /// The other computers.
    others: Others,
    /// Where it is read who is here, and what is shared.
    household_files: household::Files,
    household: Arc<Household>,
    /// The name of this computer.
    computer: String,
    /// What shares folders with other computers.
    ways: Ways,
    jobs: Jobs,
    back: Back,
    templates: Vec<Template>,
    /// The paths that were cut and wait to be pasted.
    cut: HashSet<String>,
    /// What [`Common::take_up_files`] noted last.
    taken_up: RefCell<HashMap<String, Seen>>,
    /// What is being dragged, or was last. A window notes it when it says
    /// what a drag carries, which is no command: whoever is asked for the
    /// place under the pointer is only told the kinds of things that come.
    dragged: RefCell<Option<Dragged>>,
    /// Whether the person asked for the window with the work, which then
    /// stays when the work is done. It is noted as that window is made,
    /// also where one is open and only comes forward.
    work_asked_for: Cell<bool>,
    unwritten: Option<Text>,
    /// What is still to be written, one after the other: the first is being
    /// written.
    writes: VecDeque<Write>,
}

/// Something to be written to the disk.
enum Write {
    Settings(settings::Write),
    Views(file_kit::views::Write),
    Folder(lately::Write),
    /// It is being written, and is of the settings or not.
    UnderWay {
        of_settings: bool,
    },
}

/// What changes for all windows.
#[derive(Commands)]
#[commands(prefix = "atlas-common", model = Common)]
pub enum CommonCommand {
    /// The files of the settings were read.
    #[command(internal)]
    Settings(settings::News),
    /// The person changed a setting here.
    #[command(internal)]
    Change(Change),
    /// The person changed the view of a place.
    #[command(internal)]
    Keep(Where, View),
    /// Every folder is to have this look.
    #[command(internal)]
    LookForAll(Look),
    /// The views of the folders were read: Settings may have forgotten them.
    #[command(internal)]
    Views(views::News),
    /// A window opened this place.
    #[command(internal)]
    Opened(Where),
    /// The person looked for this and found it.
    #[command(internal)]
    LookedFor(String),
    /// The drives changed, or the room on them.
    #[command(internal)]
    Drives(drives::News),
    /// The system changed, or the person came back to Atlas.
    #[command(internal)]
    System(SystemEvent),
    /// This is asked of a drive.
    #[command(internal)]
    Drive(Asked),
    /// The drive with this name did what it was asked for, or did not.
    #[command(internal)]
    DriveAnswered(String, Result<(), Refused>),
    /// A window said why the drive with this name did not.
    #[command(internal)]
    DriveSaid(String),
    /// docd told something of emptying the Trash of the drive with this
    /// name, which is ejected after it.
    #[command(internal)]
    Emptied(String, Step),
    /// The phones and cameras that are there changed.
    #[command(internal)]
    Phones(phones::News),
    /// The phone or the place on another computer whose folder this is said
    /// how much room it has.
    #[command(internal)]
    Room(String, Option<Room>),
    /// The places on other computers that the person keeps changed.
    #[command(internal)]
    Kept(Arc<[Place]>),
    /// remote-files said how the places on other computers stand.
    #[command(internal)]
    Places(Arc<[Place]>),
    /// These computers share files.
    #[command(internal)]
    Computers(Arc<[Computer]>),
    /// Who is here changed, or what they share with each other.
    #[command(internal)]
    Household(Arc<Household>),
    /// The work under way changed.
    #[command(internal)]
    Jobs(JobsNews),
    /// What Undo and Redo do changed.
    #[command(internal)]
    Back(Box<Back>),
    /// The person's own templates were read.
    #[command(internal)]
    Templates(Vec<Template>),
    /// An app came, went or was updated.
    #[command(internal)]
    AppsChanged,
    /// The installed apps were read.
    #[command(internal)]
    Apps(apps::News),
    /// What opens files of each kind was read, or could not be.
    #[command(internal)]
    Openers(Option<Table>),
    /// These paths were cut, or, for none, are no longer.
    #[command(internal)]
    Cut(Vec<String>),
    /// One change was written, or was not.
    #[command(internal)]
    Written(Result<(), String>),
    /// The person read that a change was not written.
    #[command(internal)]
    Read,
}

impl Common {
    /// What the windows of the person share whose home `places` knows and
    /// whose number is `uid`. It reads a few small files.
    #[must_use]
    pub fn new(places: Places, uid: u32) -> Common {
        let computer = sysapi::system::host_name().unwrap_or_default();
        let household_files = household::Files::of(uid);
        Common {
            settings: Settings::read(&places),
            views: Views::read(&places),
            lately: Lately::read(&places),
            apps: Apps::new(places.home()),
            openers: Table::default(),
            bundled: Path::new(uninstall::SOCKET).into(),
            drives: Drives::new(uid),
            finder: Finder::of(uid, places.home()),
            asking: Asking::default(),
            plugged: Plugged::new(uid),
            others: Others::new(Network::of(uid, places.home(), &computer)),
            // Known from the start, so that a new window is not drawn once
            // more when it is told.
            household: Household::read(&household_files).into(),
            household_files,
            ways: Ways::of(uid, &computer),
            computer,
            language: Language::of_person(),
            places,
            docd: Docd::of(uid),
            jobs: Jobs::default(),
            back: Back::default(),
            templates: Template::of_the_system().into(),
            cut: HashSet::new(),
            taken_up: RefCell::default(),
            dragged: RefCell::new(None),
            work_asked_for: Cell::new(false),
            unwritten: None,
            writes: VecDeque::new(),
        }
    }

    /// The same with `docd` for the work on files, not the one of the
    /// person that runs this.
    #[must_use]
    pub fn served_by(self, docd: Docd) -> Common {
        Common { docd, ..self }
    }

    /// The same with other `drives` than the computer's.
    #[cfg(test)]
    pub(crate) fn with_drives(self, drives: Drives) -> Common {
        Common { drives, ..self }
    }

    /// The same with `finder` to find files with, not the one of the person
    /// that runs this.
    #[must_use]
    pub fn finding_with(self, finder: Finder) -> Common {
        Common { finder, ..self }
    }

    /// The same with other computers as `network` tells of them.
    #[cfg(test)]
    pub(crate) fn with_network(self, network: Network) -> Common {
        Common { others: Others::new(network), ..self }
    }

    /// The same with the people and the shares that `files` tell of.
    #[cfg(test)]
    pub(crate) fn with_household(self, files: household::Files) -> Common {
        Common { household: Household::read(&files).into(), household_files: files, ..self }
    }

    /// The same with other ways to share folders.
    #[cfg(test)]
    pub(crate) fn with_ways(self, ways: Ways) -> Common {
        Common { ways, ..self }
    }

    /// The same with a bundled that answers at `socket`.
    #[cfg(test)]
    pub(crate) fn with_bundled(self, socket: &Path) -> Common {
        Common { bundled: socket.into(), ..self }
    }

    /// The same with what opens files as `openers` says.
    #[cfg(test)]
    pub(crate) fn with_openers(self, openers: Table) -> Common {
        Common { openers, ..self }
    }

    /// The names of folders.
    #[must_use]
    pub fn places(&self) -> &Places {
        &self.places
    }

    /// The connection to docd.
    #[must_use]
    pub fn docd(&self) -> &Docd {
        &self.docd
    }

    /// Who is asked for files that are looked for.
    #[must_use]
    pub fn finder(&self) -> &Finder {
        &self.finder
    }

    /// The settings of files.
    #[must_use]
    pub fn files(&self) -> &Files {
        self.settings.get()
    }

    /// Whether one press opens a file or a drive, and not two.
    #[must_use]
    pub fn one_press(&self) -> bool {
        self.settings.one_press()
    }

    /// Whether the files that were opened lately are listed.
    #[must_use]
    pub fn lists_recent(&self) -> bool {
        self.settings.lists_recent()
    }

    /// The person's language.
    #[must_use]
    pub fn language(&self) -> &Language {
        &self.language
    }

    /// The installed apps.
    #[must_use]
    pub fn apps(&self) -> &Apps {
        &self.apps
    }

    /// The apps that open files of each kind.
    #[must_use]
    pub fn openers(&self) -> &Table {
        &self.openers
    }

    /// Where bundled(8) is asked.
    #[must_use]
    pub fn bundled(&self) -> &Arc<Path> {
        &self.bundled
    }

    /// The icon of the app `app`, if it has one.
    #[must_use]
    pub fn icon_of(&self, app: &Opener) -> Option<FileRef> {
        let With { app: id, launcher, .. } = With::of(&app.launcher);
        if launcher.is_some() {
            return self.apps.by_id(&id)?.icon.clone();
        }
        let icon = &self.openers.own(app)?.icon;
        icon.starts_with('/').then(|| FileRef::at(icon))
    }

    /// The drives of this computer.
    #[must_use]
    pub fn drives(&self) -> &Drives {
        &self.drives
    }

    /// The names that the drive takes on which the folder at `path` is.
    #[must_use]
    pub fn names_at(&self, path: &str) -> file_work::names::Names {
        naming::rules(self.drives.of(path))
    }

    /// The drive with the device `device`.
    #[must_use]
    pub fn drive(&self, device: &str) -> Option<&Drive> {
        self.drives.all().iter().find(|drive| drive.said.device == device)
    }

    /// The drive whose top folder is the one at `path`.
    #[must_use]
    pub fn top_of_drive(&self, path: &str) -> Option<&Drive> {
        self.drives.all().iter().find(|drive| drive.path() == Some(path))
    }

    /// Whether the folder at `path` is the top one of a drive or of a phone,
    /// or the one for everyone, over which is This computer.
    #[must_use]
    pub fn is_top(&self, path: &str) -> bool {
        self.top_of_drive(path).is_some() || phone_of(path) == Some(path) || path == EVERYONE
    }

    /// The places on other computers, and those computers.
    #[must_use]
    pub fn others(&self) -> &Others {
        &self.others
    }

    /// The file that says which folders are shared on the network:
    /// shares.toml(5).
    pub(crate) fn shares_file(&self) -> &std::path::Path {
        &self.household_files.served
    }

    /// Who is here, and what they share with each other.
    #[must_use]
    pub fn household(&self) -> &Household {
        &self.household
    }

    /// What shares folders with other computers.
    #[must_use]
    pub fn ways(&self) -> &Ways {
        &self.ways
    }

    /// Whether the person may connect to other computers.
    #[must_use]
    pub fn may_connect(&self) -> bool {
        !self.household.is_off(Off::Connecting)
    }

    /// The file that says what is shared.
    #[must_use]
    pub fn shared_file(&self) -> &Path {
        &self.household_files.shared
    }

    /// The drive that is chosen in `pane`, if that shows the drives.
    #[must_use]
    pub fn drive_chosen(&self, pane: &Pane) -> Option<&Drive> {
        let chosen = pane.chosen().first().filter(|_| *pane.place() == Where::Computer)?;
        self.drive(chosen)
    }

    /// What the drives are asked for.
    #[must_use]
    pub fn asking(&self) -> &Asking {
        &self.asking
    }

    /// What to know of `drive` while it is on its way out.
    #[must_use]
    pub fn on_its_way(&self, drive: &Drive) -> Option<Text> {
        self.asking.on_its_way(drive.said.name.as_deref()?)
    }

    /// The paths of the drives that are being ejected now.
    pub fn ejected(&self) -> impl Iterator<Item = &str> {
        let ejected = self.drives.all().iter().filter(|drive| {
            let asked = drive.said.name.as_deref().and_then(|name| self.asking.of(name));
            asked.is_some_and(|asked| {
                asked.at == At::UnderWay && matches!(asked.ask, Ask::Eject { .. })
            })
        });
        ejected.filter_map(Drive::path)
    }

    /// Who tells of the phones and cameras.
    #[must_use]
    pub fn phones(&self) -> &Phones {
        self.plugged.phones()
    }

    /// The phones and cameras that are there, once that is known.
    #[must_use]
    pub fn phones_there(&self) -> Option<&[Phone]> {
        self.plugged.there()
    }

    /// The phone whose folder is `path`, while it is there.
    #[must_use]
    pub fn phone(&self, path: &str) -> Option<&Phone> {
        self.plugged.get(path)
    }

    /// The phone or camera that is chosen in `pane`, or that its folder is
    /// on.
    #[must_use]
    pub fn phone_at(&self, pane: &Pane) -> Option<&Phone> {
        match pane.place() {
            Where::Computer => self.phone(pane.chosen().first()?),
            Where::Folder(path) | Where::Photos(path) => self.phone(phone_of(path)?),
            _ => None,
        }
    }

    /// The room on the phone or the place on another computer whose folder is
    /// `path`, if it said that.
    #[must_use]
    pub fn room_on(&self, path: &str) -> Option<Room> {
        self.plugged.room(path).or_else(|| self.others.room(path))
    }

    /// The place on another computer that is chosen in `pane`, if that shows
    /// Network.
    #[must_use]
    pub fn place_chosen(&self, pane: &Pane) -> Option<&Place> {
        let chosen = pane.chosen().first().filter(|_| *pane.place() == Where::Network)?;
        self.others.place(chosen)
    }

    /// The other computer that is chosen there.
    #[must_use]
    pub fn computer_chosen(&self, pane: &Pane) -> Option<&Computer> {
        let chosen = pane.chosen().first().filter(|_| *pane.place() == Where::Network)?;
        self.others.computer(chosen)
    }

    /// Whether files are being copied from the folder `path` or to it.
    #[must_use]
    pub fn is_worked_on(&self, path: &str) -> bool {
        plugged::is_worked_on(path, &self.jobs)
    }

    /// Whether the folder at `top` is that of a drive or a phone that is
    /// there.
    #[must_use]
    pub fn is_plugged_in(&self, top: &str) -> bool {
        self.top_of_drive(top).is_some() || self.phone(top).is_some()
    }

    /// The name of this computer.
    #[must_use]
    pub fn computer(&self) -> &str {
        &self.computer
    }

    /// The folders used last, the newest first.
    pub fn lately(&self) -> impl Iterator<Item = &str> {
        self.lately.folders()
    }

    /// What the person looked for last that goes on from `typed`, if they
    /// want that remembered.
    pub fn searches_like(&self, typed: &str) -> impl Iterator<Item = &str> {
        let is_like = move |search: &&str| search.starts_with(typed) && *search != typed;
        self.lately.searches().filter(|_| self.files().search.remember).filter(is_like)
    }

    /// Where a window opens that nobody gave a folder.
    #[must_use]
    pub fn first_place(&self) -> Where {
        self.lately.first_place(self.files(), &self.places)
    }

    /// The work under way.
    #[must_use]
    pub fn jobs(&self) -> &Jobs {
        &self.jobs
    }

    /// What Undo and Redo do.
    #[must_use]
    pub fn back(&self) -> &Back {
        &self.back
    }

    /// The templates of New, the system's first.
    #[must_use]
    pub fn templates(&self) -> &[Template] {
        &self.templates
    }

    /// `menu` without the lines that the person took out of it.
    #[must_use]
    pub fn edited(&self, menu: Menu) -> Menu {
        self.settings.edited(menu)
    }

    /// The view of the place `at`.
    #[must_use]
    pub fn view(&self, at: &Where) -> View {
        self.views.view(at, self.files(), &self.places)
    }

    /// Whether the file with this path was cut and is still on the clipboard
    /// to be pasted.
    #[must_use]
    pub fn is_cut(&self, path: &str) -> bool {
        self.cut.contains(path) && system::clipboard().has(DataKind::Cut)
    }

    /// Notes what was seen of the files that are taken up, by a cut or a
    /// drag, in place of what was noted before.
    pub(crate) fn take_up_files(&self, files: impl IntoIterator<Item = Planned>) {
        let seen = files.into_iter().filter_map(|file| Some((file.path, file.seen?)));
        *self.taken_up.borrow_mut() = seen.collect();
    }

    /// What was seen of the file at `path` when it was taken up, for docd to
    /// leave alone another file that is there by now.
    pub(crate) fn seen_of(&self, path: &str) -> Option<Seen> {
        self.taken_up.borrow().get(path).copied()
    }

    /// Notes what a drag that begins carries.
    pub fn drags(&self, dragged: Dragged) {
        self.dragged.replace(Some(dragged));
    }

    /// What is being dragged.
    #[must_use]
    pub fn dragged(&self) -> Option<Ref<'_, Dragged>> {
        Ref::filter_map(self.dragged.borrow(), Option::as_ref).ok()
    }

    /// Notes whether the person asked for the window with the work.
    pub fn note_work_asked_for(&self, asked_for: bool) {
        self.work_asked_for.set(asked_for);
    }

    /// Whether the person asked for the window with the work that is open.
    #[must_use]
    pub fn is_work_asked_for(&self) -> bool {
        self.work_asked_for.get()
    }

    /// Why a change of the person's was not written, until they read it.
    #[must_use]
    pub fn unwritten(&self) -> Option<&Text> {
        self.unwritten.as_ref()
    }

    /// How the rows of a folder shown as `view` are to be, at `now`.
    #[must_use]
    pub fn setup(&self, view: &View, hidden: bool, now: DateTime) -> Setup {
        Setup {
            order: view.order,
            hidden,
            only: Only::All,
            sizes: self.files().folder_sizes != When::Never,
            language: self.language.clone(),
            now,
        }
    }

    fn write(&mut self, write: Write, cx: &mut ModelCx<Common>) {
        self.writes.push_back(write);
        if self.writes.len() == 1 {
            self.write_next(cx);
        }
    }

    fn write_next(&mut self, cx: &mut ModelCx<Common>) {
        let Some(first) = self.writes.front_mut() else { return };
        let under_way = Write::UnderWay { of_settings: first.is_of_settings() };
        let write = std::mem::replace(first, under_way);
        // Atlas ends only once it is written.
        cx.spawn_blocking(move || write.write(), CommonCommand::Written).latest("files.json");
    }

    /// Something was written, or was not, and why. Says whether that is to be
    /// seen.
    fn written(&mut self, done: Result<(), String>, cx: &mut ModelCx<Common>) -> bool {
        let written = self.writes.pop_front();
        let failed = done.is_err();
        if let Err(why) = done {
            self.unwritten = Some(t!("atlas-not-written", why = why));
        }
        // What others changed meanwhile was passed over.
        let settings =
            written.is_some_and(|write| write.is_of_settings()) && !self.has_settings_to_write();
        if settings {
            self.settings.read_again();
        }
        self.write_next(cx);
        failed || settings
    }

    fn has_settings_to_write(&self) -> bool {
        self.writes.iter().any(Write::is_of_settings)
    }
}

impl Common {
    /// Asks a drive for something, or notes what comes before that.
    fn ask_drive(&mut self, asked: Asked, cx: &mut ModelCx<Common>) {
        let name = asking::name(&asked.ask).to_owned();
        match &asked.at {
            At::UnderWay => {
                let ask = asked.ask.clone();
                cx.spawn(drives::ask(ask), move |done| CommonCommand::DriveAnswered(name, done));
            }
            At::AfterEmptying => {
                // One that was taken out meanwhile has its Trash with it, and
                // without a drive docd would empty that of every one.
                let Some(place) = self.drives.get(&name).and_then(Drive::path) else { return };
                let told = self.docd.empty_trash(Some(place.to_owned()));
                cx.stream(told, move |step| CommonCommand::Emptied(name.clone(), step));
            }
            At::AfterWork(_) | At::Refused(_) => {}
        }
        self.asking.note(asked);
    }

    /// The drive `name` did not do what it was asked for, which the window
    /// says that asked.
    fn refused(&mut self, name: &str, why: Refused, cx: &mut ModelCx<Common>) {
        let Some(asked) = self.asking.of(name).cloned() else { return };
        if asked.by.is_there() {
            self.asking.note(Asked { at: At::Refused(why), ..asked });
            return;
        }
        self.asking.let_go(name);
        // The person is not to pull the drive out in good faith. Of anything
        // else, what they see in the next window says enough.
        if matches!(asked.ask, Ask::Eject { .. }) {
            let title = t!("atlas-not-ejected", drive = self.drive_words(name));
            let why = drives::refused(&why, self.drive_words(name));
            cx.notify(Notification::new(title).body(why).id(("eject", name)));
        }
    }

    /// What the drive that volumed calls `name` is called here.
    #[must_use]
    pub fn drive_words(&self, name: &str) -> Text {
        self.drives.get(name).map_or_else(|| Text::data(name), Drive::words)
    }

    /// Ejects the drive `name` once its Trash is empty. Whatever is left
    /// there takes room and does no other harm.
    fn emptied(&mut self, name: &str, step: &Step, cx: &mut ModelCx<Common>) {
        if let Some(asked) = self.asking.of(name).cloned()
            && matches!(step, Step::Ended(_) | Step::Refused(_) | Step::Lost)
        {
            self.ask_drive(Asked { at: At::UnderWay, ..asked }, cx);
        }
    }
}

/// Asks the phones and the places whose folders these are for their room.
fn ask_for_room(paths: Vec<String>, cx: &mut ModelCx<Common>) {
    for path in paths {
        let (of, key) = (path.clone(), ("atlas.room", path.clone()));
        let ask = move || Room::at(Path::new(&of));
        cx.spawn_blocking(ask, move |room| CommonCommand::Room(path, room)).replacing(key);
    }
}

impl Write {
    fn write(self) -> Result<(), String> {
        match self {
            Write::Settings(write) => write.write(),
            Write::Views(write) => write.write(),
            Write::Folder(write) => write.write(),
            Write::UnderWay { .. } => Ok(()),
        }
    }

    fn is_of_settings(&self) -> bool {
        matches!(self, Write::Settings(_) | Write::UnderWay { of_settings: true })
    }
}

/// Makes `known` what it is `now`, and tells whether it was something else.
fn becomes<T: PartialEq>(known: &mut T, now: T) -> bool {
    let is_new = *known != now;
    *known = now;
    is_new
}

impl Common {
    /// Does what `command` says, and tells whether a window may look another
    /// way for it. Much of what is heard is what was known: the room on a
    /// drive, or a file that this program wrote itself.
    fn obey(&mut self, command: CommonCommand, cx: &mut ModelCx<Common>) -> bool {
        match command {
            // What was changed here since counts more than the file, which
            // does not have it yet.
            CommonCommand::Settings(_) if self.has_settings_to_write() => return false,
            CommonCommand::Settings(news) => {
                let is_new = self.settings.hear(news);
                if !self.files().search.remember
                    && let Some(write) = self.lately.forget_searches()
                {
                    self.write(Write::Folder(write), cx);
                }
                return is_new;
            }
            CommonCommand::Change(change) => {
                if let Some(write) = self.settings.change(change) {
                    self.write(Write::Settings(write), cx);
                }
            }
            CommonCommand::Keep(at, view) => {
                let write = self.views.keep(&at, &view);
                self.write(Write::Views(write), cx);
            }
            CommonCommand::LookForAll(look) => {
                for change in [Change::DefaultLook(look), Change::SameView(true)] {
                    if let Some(write) = self.settings.change(change) {
                        self.write(Write::Settings(write), cx);
                    }
                }
            }
            CommonCommand::Views(news) => return self.views.hear(news),
            CommonCommand::Opened(at) => {
                if let Some(write) = self.lately.opened(&at) {
                    self.write(Write::Folder(write), cx);
                }
                self.drives.ask_room();
                if at == Where::Network {
                    ask_for_room(self.others.asked(), cx);
                }
                return false;
            }
            CommonCommand::LookedFor(typed) => {
                if self.files().search.remember
                    && let Some(write) = self.lately.looked_for(&typed)
                {
                    self.write(Write::Folder(write), cx);
                }
            }
            CommonCommand::Drives(news) => return self.drives.hear(news),
            // Another program may have filled a drive or emptied it.
            CommonCommand::System(SystemEvent::Returned | SystemEvent::Wake) => {
                self.drives.ask_room();
                // Settings or a terminal may have chosen another app.
                Common::read_openers(cx);
                return false;
            }
            CommonCommand::System(_) => return false,
            CommonCommand::Drive(asked) => self.ask_drive(asked, cx),
            CommonCommand::DriveAnswered(name, Ok(())) => self.asking.let_go(&name),
            CommonCommand::DriveAnswered(name, Err(why)) => self.refused(&name, why, cx),
            CommonCommand::DriveSaid(name) => self.asking.let_go(&name),
            CommonCommand::Emptied(name, step) => self.emptied(&name, &step, cx),
            CommonCommand::Phones(news) => {
                let is_new = *news.0 != *self.phones_there().unwrap_or_default();
                self.places.plugged_in(&news.0);
                let came = self.plugged.hear(news);
                ask_for_room(came, cx);
                return is_new;
            }
            CommonCommand::Room(path, room) if network_of(&path).is_some() => {
                self.others.told(path, room);
            }
            CommonCommand::Room(path, room) => self.plugged.told(path, room),
            CommonCommand::Kept(kept) => {
                let is_new = self.others.kept(&kept);
                self.places.connected(self.others.places());
                return is_new;
            }
            CommonCommand::Places(places) => {
                self.places.connected(&places);
                ask_for_room(self.others.stand(places), cx);
            }
            CommonCommand::Computers(found) => self.others.found(found),
            CommonCommand::Household(household) => return becomes(&mut self.household, household),
            CommonCommand::Jobs(news) => {
                let is_new = self.jobs.hear(news);
                self.drives.ask_room();
                ask_for_room(self.plugged.follow(&self.jobs), cx);
                let ended = self.asking.whose_work_ended(&self.jobs);
                let any_ended = !ended.is_empty();
                for asked in ended {
                    self.ask_drive(Asked { at: At::UnderWay, ..asked }, cx);
                }
                return is_new || any_ended;
            }
            CommonCommand::Back(back) => return becomes(&mut self.back, *back),
            CommonCommand::Templates(own) => {
                let all = Template::of_the_system().into_iter().chain(own).collect();
                return becomes(&mut self.templates, all);
            }
            CommonCommand::AppsChanged => {
                self.read_apps(cx);
                Common::read_openers(cx);
                return false;
            }
            CommonCommand::Openers(Some(openers)) => return becomes(&mut self.openers, openers),
            // When they cannot be read, those that were known open files as
            // well as before.
            CommonCommand::Openers(None) => return false,
            CommonCommand::Apps(news) => return self.apps.hear(news),
            CommonCommand::Cut(paths) => self.cut = paths.into_iter().collect(),
            CommonCommand::Written(done) => return self.written(done, cx),
            CommonCommand::Read => self.unwritten = None,
        }
        true
    }
}

impl Model for Common {
    type Command = CommonCommand;

    fn declare(d: &mut Declare<Common>) {
        d.reports_touched();
    }

    fn run(&mut self, command: CommonCommand, cx: &mut ModelCx<Common>) {
        if self.obey(command, cx) {
            cx.touched_all();
        }
    }

    fn subscriptions(&self) -> Subscriptions<CommonCommand> {
        let docd = self.docd.clone();
        let jobs = subscription::stream("atlas.jobs", move || docd.jobs());
        let phones = self.plugged.phones().clone();
        let phones = subscription::stream("atlas.phones", move || phones.follow());
        let docd = self.docd.clone();
        let back = subscription::stream("atlas.back", move || docd.back());
        let all = subscriptions![
            self.settings.news(CommonCommand::Settings),
            self.views.news(CommonCommand::Views),
            self.drives.news(CommonCommand::Drives),
            system::events(CommonCommand::System),
            phones.map(CommonCommand::Phones),
            jobs.map(CommonCommand::Jobs),
            back.map(|back| CommonCommand::Back(Box::new(back))),
            self.others.network().kept(CommonCommand::Kept),
            household::news(&self.household_files, CommonCommand::Household),
        ];
        let apps = self.apps.folders();
        let apps = apps.map(|folder| watch(folder, |_| CommonCommand::AppsChanged));
        apps.fold(all, Subscriptions::add)
    }

    fn start(&self, cx: &mut ModelCx<Common>) {
        self.read_templates(cx);
        self.read_apps(cx);
        Common::read_openers(cx);
    }
}

impl Common {
    /// Reads the person's own templates again.
    fn read_templates(&self, cx: &mut ModelCx<Common>) {
        let (places, language) = (self.places.clone(), self.language.clone());
        // Most have none, and no folder for them.
        let read = move || own_templates(&places, &language).unwrap_or_default();
        cx.spawn_blocking(read, CommonCommand::Templates);
    }

    /// Reads the installed apps again.
    fn read_apps(&self, cx: &mut ModelCx<Common>) {
        cx.spawn_blocking(self.apps.look(), CommonCommand::Apps).replacing("apps");
    }

    /// Reads again what opens files. A test says it itself, whatever the
    /// Dukovo that it may run on has (`with_openers`).
    fn read_openers(cx: &mut ModelCx<Common>) {
        let language = dukui::system::locale().to_string();
        let read = move || if cfg!(test) { None } else { Table::read(&language).ok() };
        cx.spawn_blocking(read, CommonCommand::Openers).replacing("openers");
    }
}
