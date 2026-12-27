// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktops of all screens share about the person's files, beside
//! the Desktop folder itself, which each of them reads: the settings of
//! files, the drives, what Undo undoes, what opens files, what was cut or is
//! dragged, and where each icon stands ([`Kept`]).
//!
//! The work itself is docd's (docd(8)), which makes the small pictures too:
//! desktopd reads names and numbers of files and nothing that is in them.

use std::cell::{Ref, RefCell};
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use dukui::image::Image;
use dukui::prelude::*;
use dukui::shell::ScreenId;
use file_kit::Language;
use file_kit::drag::Dragged;
use file_kit::drives::{self, Drive, Drives, Source};
use file_kit::household::{self, Household};
use file_kit::list::{Item, Only, Setup};
use file_kit::menus::{Goal, Template, own_templates};
use file_kit::names::{self, Name, Units};
use file_kit::opening::Table;
use file_kit::order::{Column, Order};
use file_kit::pictures::{self, Pictures, Wanted};
use file_kit::places::Places;
use file_kit::search::Finder;
use file_kit::settings::{self, Settings};
use file_kit::trash::Trashes;
use file_kit::work::Docd;
use file_work::ask::Back;
use file_work::join;
use file_work::places::SHARED;
use settings_file::desktop::{At, Sort};
use settings_file::files::{Files, When};

use crate::desk::{Desk, Follows};
use crate::desktop_icons::Id;
use crate::desktop_icons::edit::Change;
use crate::desktop_icons::kept::{self, Kept, Seen};
use crate::files::ATLAS;
use crate::log;
use crate::store::Save;

/// The name of the Desktop folder in the home folder.
const DESKTOP: &str = "desktop";

/// Who shows small pictures of files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shower {
    /// The desktop of this screen, on its icons.
    Desktop(ScreenId),
    /// The Super menu, of the file that shows large.
    SuperMenu,
}

/// What the desktops share about the person's files.
#[derive(Debug)]
pub struct DesktopFiles {
    places: Places,
    docd: Docd,
    /// Where files are looked for, if somebody is there to ask.
    finder: Option<Finder>,
    /// Whether it follows the system, which a test does not have.
    follows: bool,
    language: Language,
    settings: Settings,
    drives: Drives,
    uid: u32,
    household: Arc<Household>,
    trash_is_full: bool,
    back: Back,
    templates: Vec<Template>,
    openers: Table,
    pictures: Pictures<Shower>,
    kept: Kept,
    /// The paths that were cut here and wait to be pasted.
    cut: HashSet<String>,
    /// What is being dragged from here, or was last. A desktop notes it as
    /// the drag begins, since whoever is asked for the place under the
    /// pointer is only told the kinds of things that come.
    dragged: RefCell<Option<Dragged>>,
}

/// What reaches them.
#[derive(Commands)]
#[commands(prefix = "desktop-files", model = DesktopFiles)]
pub enum DesktopFilesCommand {
    /// The settings of files were read.
    #[command(internal)]
    Settings(settings::News),
    /// The drives changed.
    #[command(internal)]
    Drives(drives::News),
    /// Who is here, or what is shared, changed.
    #[command(internal)]
    Household(Arc<Household>),
    /// What Undo and Redo do changed.
    #[command(internal)]
    Back(Box<Back>),
    /// The person's own templates were read.
    #[command(internal)]
    Templates(Vec<Template>),
    /// The desktop has a list of the apps, its first or a new one: what
    /// opens files is to be read.
    #[command(internal)]
    AppsChanged,
    /// It was read, or could not be.
    #[command(internal)]
    Openers(Option<Table>),
    /// These paths were cut, or, for none, are no longer.
    #[command(internal)]
    Cut(Vec<String>),
    /// The icons changed so.
    #[command(internal)]
    Changed(Change),
    /// This file is called that now.
    #[command(internal)]
    Renamed(Name, Name),
    /// A screen shows these icons. The names are those of all files that have
    /// a place and are there.
    #[command(internal)]
    Seen(Vec<Seen>, HashSet<Name>),
    /// Something is in the Trash, or nothing is.
    #[command(internal)]
    Trash(bool),
    /// The person pins those of these that are folders, for Atlas's list on
    /// the taskbar.
    #[command(internal)]
    Pin(Vec<String>),
    /// These are folders.
    #[command(internal)]
    Pins(Vec<String>),
    /// This one shows these files now, and no others any more.
    #[command(internal)]
    Shows(Shower, Vec<Wanted>),
    /// docd said something of the picture of a file.
    #[command(internal)]
    Pictured(Carried<pictures::News>),
    /// The settings were written, or were not, and why.
    #[command(internal)]
    Pinned(Result<(), String>),
    /// The places were written, or were not.
    #[command(internal)]
    Written(Result<(), String>),
}

impl DesktopFiles {
    /// What the desktops of `desk` share.
    #[must_use]
    pub fn of_desk(desk: &Desk) -> DesktopFiles {
        let from = desk.places();
        // docd works with no path that is not text, and nothing is at this
        // one then.
        let places = Places::new(from.home.to_string_lossy());
        let (kept, wrong) = Kept::load(from.home.join(kept::PERSONAL));
        if let Some(wrong) = wrong {
            log::say(&wrong);
        }
        let uid = desk.person().uid;
        let drives = Source { list: from.drives.clone(), ..Source::of_the_system(uid) };
        let follows = *desk.follows() == Follows::TheSystem;
        let finder = match &from.findd {
            Some(socket) => Some(Finder::at(socket, places.home())),
            None => follows.then(|| Finder::of(uid, places.home())),
        };
        DesktopFiles {
            docd: desk.docd().clone(),
            finder,
            follows,
            language: Language::of_person(),
            settings: Settings::read(&places),
            drives: Drives::from_source(drives),
            uid,
            household: Arc::default(),
            trash_is_full: false,
            back: Back::default(),
            templates: Template::of_the_system().into(),
            openers: Table::default(),
            pictures: Pictures::new(desk.docd()),
            cut: HashSet::new(),
            dragged: RefCell::new(None),
            kept,
            places,
        }
    }

    /// The path of the Desktop folder.
    #[must_use]
    pub fn folder(&self) -> String {
        join(self.places.home(), DESKTOP)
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

    /// Where files are looked for, if somebody is there to ask. With no index
    /// wanted there is none: each letter would have the home looked through.
    #[must_use]
    pub fn finder(&self) -> Option<Finder> {
        self.finder.clone().filter(|_| self.files().search.files)
    }

    /// How sizes are counted.
    #[must_use]
    pub fn units(&self) -> Units {
        if self.files().in_1024s { Units::Binary } else { Units::Thousand }
    }

    /// The person's settings of files.
    #[must_use]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    fn files(&self) -> &Files {
        self.settings.get()
    }

    /// Who is here, and what is shared.
    pub fn household(&self) -> &Household {
        &self.household
    }

    /// The drives that a person plugs in, which are open.
    pub fn plugged_in(&self) -> impl Iterator<Item = &Drive> {
        let all = self.drives.all().iter();
        all.filter(|drive| drive.can_be_ejected() && drive.path().is_some())
    }

    /// The drive with the device `device`.
    #[must_use]
    pub fn drive(&self, device: &str) -> Option<&Drive> {
        self.drives.all().iter().find(|drive| drive.said.device == device)
    }

    /// Where Copy to and Move to offer to go.
    #[must_use]
    pub fn goals(&self) -> Vec<Goal> {
        self.drives.goals()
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

    /// The apps that open files of each kind.
    #[must_use]
    pub fn openers(&self) -> &Table {
        &self.openers
    }

    /// The small picture of the file at `path`, if there is one by now.
    #[must_use]
    pub fn picture(&self, path: &str) -> Option<&Image> {
        self.pictures.get(path)
    }

    /// Where the icon of `id` stands, if it has a place.
    #[must_use]
    pub fn at(&self, id: &Id) -> Option<At> {
        self.kept.at(id)
    }

    /// Whether the file with this path was cut and is still on the clipboard
    /// to be pasted.
    #[must_use]
    pub fn is_cut(&self, path: &str) -> bool {
        self.cut.contains(path) && system::clipboard().has(DataKind::Cut)
    }

    /// Notes what a drag that begins carries.
    pub fn drags(&self, dragged: Option<Dragged>) {
        self.dragged.replace(dragged);
    }

    /// What is being dragged from here.
    #[must_use]
    pub fn dragged(&self) -> Option<Ref<'_, Dragged>> {
        Ref::filter_map(self.dragged.borrow(), Option::as_ref).ok()
    }

    /// The name of `item` as the settings show it.
    #[must_use]
    pub fn name_of(&self, item: &Item) -> String {
        names::in_row(item, self.files().endings).into_owned()
    }

    /// The order that the settings of the icons call `sort`.
    #[must_use]
    pub fn order(&self, sort: Sort) -> Order {
        let (by, down) = match sort {
            Sort::None | Sort::Name => (Column::Name, false),
            Sort::Kind => (Column::Kind, false),
            // The newest and the largest are what is looked for.
            Sort::Changed => (Column::Changed, true),
            Sort::Size => (Column::Size, true),
        };
        Order { by, down, folders_first: self.files().folders_first, ..Order::default() }
    }

    /// How the Desktop folder is read, for icons in the order `sort`.
    #[must_use]
    pub fn setup(&self, sort: Sort, now: DateTime) -> Setup {
        Setup {
            order: self.order(sort),
            hidden: self.shows_hidden(),
            only: Only::All,
            sizes: self.counts_folders(sort),
            language: self.language.clone(),
            now,
        }
    }

    /// Whether hidden files show.
    #[must_use]
    pub fn shows_hidden(&self) -> bool {
        self.files().hidden
    }

    /// Whether what folders hold is counted, which only an order by size
    /// needs here.
    #[must_use]
    pub fn counts_folders(&self, sort: Sort) -> bool {
        sort == Sort::Size && self.files().folder_sizes != When::Never
    }

    /// Whether it is new that the icon `seen` stands as it does.
    #[must_use]
    pub fn is_news(&self, seen: &Seen) -> bool {
        self.kept.is_news(seen)
    }

    /// Whether something is in the Trash.
    #[must_use]
    pub fn trash_is_full(&self) -> bool {
        self.trash_is_full
    }

    /// Whether files can be dropped on the button of the app `launcher`.
    #[must_use]
    pub fn app_takes_files(&self, launcher: &str) -> bool {
        launcher == ATLAS || self.openers.opens_files(launcher)
    }

    /// What a drop of files on the button or the icon of the app `launcher`
    /// does, which is called `name`: Atlas pins folders, and another app
    /// opens the files. None for one that opens no files.
    #[must_use]
    pub fn drop_on_app(&self, launcher: &str, name: Text) -> Option<Text> {
        let does = || match launcher {
            ATLAS => t!("pin-to-atlas"),
            _ => t!("open-with-app", app = name),
        };
        self.app_takes_files(launcher).then(does)
    }

    /// The names of the files that have a place of their own.
    pub fn placed_files(&self) -> impl Iterator<Item = &Name> {
        self.kept.files()
    }

    /// Writes the places if they are not as they were.
    fn save_if(&mut self, changed: bool, cx: &mut ModelCx<DesktopFiles>) {
        if !changed {
            return;
        }
        match self.kept.save() {
            Ok(save) => {
                let write = move || Save::write(save).map_err(|why| why.to_string());
                cx.spawn_blocking(write, DesktopFilesCommand::Written);
            }
            Err(why) => cx.run_next(DesktopFilesCommand::Written(Err(why.to_string()))),
        }
    }

    /// Reads the person's own templates again.
    fn read_templates(&self, cx: &mut ModelCx<DesktopFiles>) {
        let (places, language) = (self.places.clone(), self.language.clone());
        // Most have none, and no folder for them.
        let read = move || own_templates(&places, &language).unwrap_or_default();
        cx.spawn_blocking(read, DesktopFilesCommand::Templates);
    }
}

impl DesktopFiles {
    /// Does what `command` says, and tells whether a desktop may look
    /// another way for it.
    fn obey(&mut self, command: DesktopFilesCommand, cx: &mut ModelCx<DesktopFiles>) -> bool {
        match command {
            DesktopFilesCommand::Settings(news) => {
                let shown = self.files().pictures;
                let is_new = self.settings.hear(news);
                if self.files().pictures != shown {
                    self.pictures.forget();
                }
                return is_new;
            }
            DesktopFilesCommand::Household(household) => {
                let is_new = household != self.household;
                self.household = household;
                return is_new;
            }
            DesktopFilesCommand::Drives(news) => return self.drives.hear(news),
            DesktopFilesCommand::Back(back) => self.back = *back,
            DesktopFilesCommand::Templates(own) => {
                self.templates = Template::of_the_system().into_iter().chain(own).collect();
            }
            DesktopFilesCommand::AppsChanged if self.follows => {
                let read = || Table::read().ok();
                cx.spawn_blocking(read, DesktopFilesCommand::Openers).replacing("openers");
                return false;
            }
            DesktopFilesCommand::AppsChanged => return false,
            DesktopFilesCommand::Openers(Some(openers)) if openers != self.openers => {
                self.openers = openers;
            }
            // When they cannot be read, those that were known open files as
            // well as before.
            DesktopFilesCommand::Openers(_) => return false,
            DesktopFilesCommand::Cut(paths) => self.cut = paths.into_iter().collect(),
            DesktopFilesCommand::Changed(change) => {
                let changed = match change {
                    Change::Order(_) => self.kept.forget(),
                    change => self.kept.stand(change.places()),
                };
                self.save_if(changed, cx);
            }
            DesktopFilesCommand::Renamed(from, to) => {
                let changed = self.kept.rename(&from, &to);
                self.save_if(changed, cx);
            }
            DesktopFilesCommand::Seen(icons, there) => {
                let changed = self.kept.follow(&icons, |name| there.contains(name));
                self.save_if(changed, cx);
                return changed;
            }
            DesktopFilesCommand::Trash(full) => self.trash_is_full = full,
            DesktopFilesCommand::Pin(paths) => {
                let folders = move || {
                    let is_folder = |path: &String| Path::new(path).is_dir();
                    paths.into_iter().filter(is_folder).collect::<Vec<_>>()
                };
                cx.spawn_blocking(folders, DesktopFilesCommand::Pins);
            }
            DesktopFilesCommand::Pins(folders) => {
                for path in folders {
                    let change = settings::Change::Favorite { path, before: None };
                    if let Some(write) = self.settings.change(change) {
                        cx.spawn_blocking(move || write.write(), DesktopFilesCommand::Pinned);
                    }
                }
            }
            DesktopFilesCommand::Shows(shower, files) => {
                self.pictures.want(shower, files);
                return false;
            }
            DesktopFilesCommand::Pictured(news) => return self.pictures.hear(news.into_inner()),
            DesktopFilesCommand::Pinned(Ok(())) | DesktopFilesCommand::Written(Ok(())) => {
                return false;
            }
            DesktopFilesCommand::Pinned(Err(why)) => {
                log::say(&format!("a folder was not pinned: {why}"));
                self.settings.read_again();
            }
            DesktopFilesCommand::Written(Err(why)) => {
                log::say(&format!("the places of the icons were not written: {why}"));
                return false;
            }
        }
        true
    }
}

impl Model for DesktopFiles {
    type Command = DesktopFilesCommand;

    fn declare(d: &mut Declare<DesktopFiles>) {
        d.reports_touched();
    }

    fn start(&self, cx: &mut ModelCx<DesktopFiles>) {
        if self.follows {
            self.read_templates(cx);
        }
    }

    fn run(&mut self, command: DesktopFilesCommand, cx: &mut ModelCx<DesktopFiles>) {
        if self.obey(command, cx) {
            cx.touched_all();
        }
    }

    fn subscriptions(&self) -> Subscriptions<DesktopFilesCommand> {
        let docd = self.docd.clone();
        let back = self.follows.then(|| {
            let back = dukui::subscription::stream("desktop.back", move || docd.back());
            back.map(|back| DesktopFilesCommand::Back(Box::new(back)))
        });
        let trash = self.follows.then(|| {
            let drives = self.plugged_in().filter_map(Drive::path).chain([SHARED]);
            Trashes::of(&self.places, self.uid, drives).news(DesktopFilesCommand::Trash)
        });
        subscriptions![
            self.settings.news(DesktopFilesCommand::Settings),
            self.follows.then(|| self.drives.news(DesktopFilesCommand::Drives)),
            self.follows.then(|| {
                household::news(&household::Files::of(self.uid), DesktopFilesCommand::Household)
            }),
            self.pictures.news(|news| DesktopFilesCommand::Pictured(Carried::new(news))),
            back,
            trash,
        ]
    }
}
