// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Dragging the icons of the desktop: what they carry, the pale copies that
//! move with the pointer until they are dropped, and what takes them here,
//! files of other windows among it.

use std::sync::atomic::Ordering;

use dukui::drag::{DataKind, DragData, DropData, DropOffer, DropOperation};
use dukui::layout::{Point, Rect};
use dukui::prelude::*;
use file_kit::asking::Asking;
use file_kit::drag::{self, Does, Held, Target};
use file_kit::drives::Drive;
use file_kit::menus as files;
use file_kit::names::Name;
use file_kit::paste::{Paste, paths_of};
use file_kit::places::Where;
use file_work::plan::{Act, Item as Planned};
use file_work::{join, split};

use super::cell::{Cell, cell};
use super::files::Landing;
use super::shown::name;
use super::{Desktop, DesktopCommand, Part};
use crate::desk::DeskCommand;
use crate::desktop_files::DesktopFiles;
use crate::desktop_icons::{Id, grid};
use crate::menus::{self, desktop::of_chosen};
use crate::panels::views::parts::{Lie, at};
use crate::panels::{Dragged, dropped_on_app, lines};

/// Icons of the desktop on their way to another place of it.
#[derive(Clone, Debug, PartialEq, CommandArg)]
pub(super) struct Moved {
    /// The chosen icons, by [`Id::word`].
    icons: Vec<String>,
    /// The one the pointer holds.
    pressed: String,
    /// Where it went down.
    from: (i32, i32),
}

/// What was dropped with the other button: the person is asked what becomes
/// of it.
#[derive(Clone, Debug)]
pub(super) struct Asked {
    files: Asking,
    /// The point of the ground, for files that come into the Desktop folder.
    at: Option<Point>,
    /// The icons they are on this desktop, which stand there when they are
    /// moved.
    moved: Option<Moved>,
}

/// Whether the desktops drag what `offer` offers.
fn is_own(offer: &DropOffer) -> bool {
    offer.kinds().contains(&DataKind::own::<Moved>())
}

impl Desktop {
    /// What a drag of the desktop takes along: the chosen icons, and the one
    /// the pointer holds as an app, for the taskbar to pin. The files among
    /// them go to other windows too. A press on the ground takes nothing and
    /// draws a frame.
    pub(super) fn carry(&self) -> DragData {
        let files = self.files.get();
        files.drags(None);
        let Some(pressed) = self.surface.pressed() else { return DragData::nothing() };
        let chosen = self.surface.chosen(&self.icons(&self.desk.get()));
        if !chosen.contains(pressed) {
            return DragData::nothing();
        }
        // A point of a screen is far within an `i32`.
        #[expect(clippy::cast_possible_truncation)]
        let from = (self.from.x.round() as i32, self.from.y.round() as i32);
        let icons = chosen.iter().map(Id::word).collect();
        let mut carried = DragData::own(Moved { icons, pressed: pressed.word(), from });
        if let Some(launcher) = pressed.app() {
            let app = Dragged { launcher: launcher.to_owned(), elevated: false, from_bar: false };
            carried = carried.and(DragData::own(app));
        }
        let folder = files.folder();
        let paths: Vec<String> =
            chosen.iter().filter_map(Id::file).map(|name| join(&folder, name)).collect();
        if !paths.is_empty() {
            let own = DragData::files(paths.iter().map(FileRef::at));
            let own = own.and(DragData::text(paths.join("\n")));
            let may_leave = self.folder.as_ref().is_none_or(|folder| folder.may().change);
            let dragged = drag::Dragged::new(paths, may_leave, files.places());
            let is_near = dragged.is_on_main_disk(files.places());
            carried = carried.and(if is_near { own.on_main_disk() } else { own });
            files.drags(Some(dragged));
        }
        carried
    }

    /// The chosen icons as they were, in a picture as large as the desktop,
    /// which the pointer holds where it went down.
    pub(super) fn copies(&self) -> Element<DesktopCommand> {
        let (desk, files) = (self.desk.get(), self.files.get());
        let icons = self.icons(&desk).into_iter();
        let chosen = icons.filter(|icon| self.surface.is_chosen(icon.id()));
        let copies = chosen.map(|icon| {
            let copy = Cell {
                id: icon.id().clone(),
                name: icon.name.clone(),
                icon: f64::from(desk.icon_settings().size),
                chosen: false,
                resting: false,
                shaded: false,
                faint: false,
                position: (1, 1),
            };
            let copy = cell(copy, self.picture(&desk, &files, icon.id()), name(icon.name.clone()));
            (icon.rect, Lie::Fill, copy.key(icon.id().word()))
        });
        at(self.area(&desk), true, copies.collect())
    }

    /// Where files go that are dropped on the icon of `id`, if it takes any.
    pub(super) fn goal_of(&self, files: &DesktopFiles, id: &Id) -> Option<Where> {
        let folder = |path: &str| Some(Where::Folder(path.to_owned()));
        match id {
            Id::Home => folder(files.places().home()),
            Id::Trash => Some(Where::Trash),
            Id::More => folder(&files.folder()),
            Id::Drive(device) => files.drive(device).and_then(Drive::path).and_then(folder),
            Id::File(name) => {
                let item = self.item(name).filter(|item| item.is_folder())?;
                folder(&item.path(&files.folder()))
            }
            Id::App(_) | Id::Computer => None,
        }
    }

    /// `cell`, the icon of `id`, which takes files.
    pub(super) fn onto(cell: Element<DesktopCommand>, id: &Id) -> Element<DesktopCommand> {
        let (drop, takes, words) = (id.clone(), id.clone(), id.clone());
        cell.drop(&[DataKind::Files, DataKind::own::<Moved>()], move |data| {
            DesktopCommand::DropOn(drop.clone(), data)
        })
        .accepts(move |desktop: &Desktop, offer: &DropOffer| desktop.takes(&takes, offer))
        .drop_words(move |desktop: &Desktop, offer: &DropOffer| {
            desktop.words_on(&words, offer).unwrap_or_else(|| Text::data(""))
        })
    }

    /// The drives among the icons that are dragged from here, for the Trash
    /// at `id`, which ejects them.
    fn ejects(&self, id: &Id, is_own: bool) -> Vec<String> {
        if *id != Id::Trash || !is_own {
            return Vec::new();
        }
        let files = self.files.get();
        let chosen = self.surface.chosen(&self.icons(&self.desk.get())).into_iter();
        let names = chosen.map(|id| match id {
            Id::Drive(device) => files.drive(&device).and_then(|drive| drive.said.name.clone()),
            _ => None,
        });
        names.collect::<Option<_>>().unwrap_or_default()
    }

    /// What a drop on the icon of `id` does with files, or why it does
    /// nothing. None where it is no matter of files.
    fn does_on(&self, id: &Id, offer: &DropOffer) -> Option<Result<Does, Option<Text>>> {
        let files = self.files.get();
        let own = is_own(offer);
        if own && self.surface.is_chosen(id) {
            // It is dragged itself.
            return None;
        }
        let dragged = files.dragged().filter(|_| own);
        if dragged.is_none() && (own || !offer.kinds().contains(&DataKind::Files)) {
            return None;
        }
        let goal = self.goal_of(&files, id)?;
        Some(drag::offered(offer, dragged.as_deref(), Target::of(&goal)?, files.places()))
    }

    /// What a drop of files on the app `id` does with them, in words. None
    /// where it is dragged itself, opens no files, or none are dragged.
    fn opens_with(&self, id: &Id, offer: &DropOffer) -> Option<Text> {
        let launcher = id.app()?;
        let is_itself = is_own(offer) && self.surface.is_chosen(id);
        if is_itself || !offer.kinds().contains(&DataKind::Files) {
            return None;
        }
        let desk = self.desk.get();
        let name = desk.apps().get(launcher)?.launcher.name.clone();
        self.files.get().drop_on_app(launcher, name.into())
    }

    fn takes(&self, id: &Id, offer: &DropOffer) -> Option<DropOperation> {
        if self.opens_with(id, offer).is_some() {
            return Some(DropOperation::Copy);
        }
        if !self.ejects(id, is_own(offer)).is_empty() {
            return Some(DropOperation::Move);
        }
        self.does_on(id, offer)?.ok().map(Does::operation)
    }

    /// What is said at the pointer over the icon of `id`: "Move to Projects",
    /// or why that cannot be.
    fn words_on(&self, id: &Id, offer: &DropOffer) -> Option<Text> {
        if !self.ejects(id, is_own(offer)).is_empty() {
            return Some(t!("eject"));
        }
        if let Some(opens) = self.opens_with(id, offer) {
            return Some(opens);
        }
        match self.does_on(id, offer)? {
            Ok(does) => {
                let files = self.files.get();
                Some(drag::words(does, Target::of(&self.goal_of(&files, id)?)?, files.places()))
            }
            Err(why) => why,
        }
    }

    /// Something was dropped on the icon of `id`.
    pub(super) fn dropped_on(&mut self, id: &Id, data: &DropData, cx: &mut Cx<Desktop>) {
        let drives = self.ejects(id, data.own::<Moved>().is_some());
        self.surface.canceled();
        if !drives.is_empty() {
            for drive in drives {
                cx.send(&self.desk, DeskCommand::Eject(drive));
            }
            return;
        }
        if let Some(launcher) = id.app() {
            dropped_on_app(launcher, paths_of(data), cx);
            return;
        }
        let goal = self.goal_of(&self.files.get(), id);
        match goal {
            Some(Where::Trash) => {
                let paths = paths_of(data);
                if self.files.get().settings().get().ask_trash {
                    self.have_atlas(&files::Does::Trash, &paths, cx);
                } else {
                    let items = paths.into_iter().map(Planned::new).collect();
                    self.ask(&Act::Trash, items, file_kit::work::Then::Rest, cx);
                }
            }
            Some(Where::Folder(into)) if data.asks() => {
                let paste = Paste::dropped(into, data);
                let last = self.files.get().dragged().as_deref().cloned();
                let files = Asking::of(paste, last.as_ref());
                self.asking = Some(Asked { files, at: None, moved: None });
                cx.show_drop_menu(Part::Dropped, data);
            }
            Some(Where::Folder(into)) => {
                self.bring(&Paste::dropped(into, data), cx);
            }
            _ => {}
        }
    }

    /// What a drop on the ground does: icons of the desktop stand elsewhere,
    /// unless Ctrl makes copies of the files among them, and the files of
    /// other windows come into the Desktop folder.
    pub(super) fn ground_takes(&self, offer: &DropOffer) -> Option<DropOperation> {
        if !self.desk.get().icons_on(self.screen) {
            return None;
        }
        if is_own(offer) {
            let copies = self.copies_on_ground(offer);
            return Some(copies.map_or(DropOperation::Move, Does::operation));
        }
        if offer.kinds().contains(&DataKind::own::<Dragged>()) {
            return Some(offer.proposed());
        }
        self.brings(offer)?.ok().map(Does::operation)
    }

    /// Whether a drag of the desktop's own copies the files in it, makes
    /// links to them or asks which.
    fn copies_on_ground(&self, offer: &DropOffer) -> Option<Does> {
        self.files.get().dragged()?;
        match Held::of(offer) {
            Held { other_button: true, .. } => Some(Does::Ask),
            Held { ctrl: true, shift: true, .. } => Some(Does::Link),
            Held { ctrl: true, .. } => Some(Does::Copy),
            _ => None,
        }
    }

    /// What a drop of another window's files does on the ground.
    fn brings(&self, offer: &DropOffer) -> Option<Result<Does, Option<Text>>> {
        if self.folder.is_none() || !offer.kinds().contains(&DataKind::Files) {
            return None;
        }
        let files = self.files.get();
        Some(drag::offered(offer, None, Target::Folder(&files.folder()), files.places()))
    }

    /// What is said at the pointer over the ground, if files come into the
    /// Desktop folder.
    pub(super) fn ground_words(&self, offer: &DropOffer) -> Text {
        let files = self.files.get();
        let does = if is_own(offer) {
            self.copies_on_ground(offer)
        } else {
            match self.brings(offer) {
                Some(Ok(does)) => Some(does),
                Some(Err(Some(why))) => return why,
                _ => None,
            }
        };
        let folder = files.folder();
        does.map_or_else(
            || Text::data(""),
            |does| drag::words(does, Target::Folder(&folder), files.places()),
        )
    }

    /// Something was dropped on the ground: icons of the desktop, an app from
    /// elsewhere, or files.
    pub(super) fn dropped(&mut self, data: &DropData, cx: &mut Cx<Desktop>) {
        let mut point = data.point();
        if self.mirrored.load(Ordering::Relaxed) {
            point.x = self.area(&self.desk.get()).width - point.x;
        }
        self.surface.canceled();
        let moved = data.own::<Moved>();
        let app = data.own::<Dragged>();
        let paste = Paste::dropped(self.files.get().folder(), data);
        if data.asks() && !paste.paths.is_empty() {
            // Files that are on the desktop can stand elsewhere on it.
            self.asking = Some(Asked { files: Asking::of(paste, None), at: Some(point), moved });
            cx.show_drop_menu(Part::Dropped, data);
        } else if let Some(moved) = &moved
            && data.operation() == DropOperation::Move
        {
            self.moved(moved, point, cx);
        } else if let Some(app) = app.filter(|_| moved.is_none()) {
            self.app_dropped(&app.launcher, point, cx);
        } else {
            self.files_dropped(&paste, point, cx);
        }
    }

    /// What holds the menu of [`Desktop::asking`], and shows nothing: the
    /// menu opens where the drop was.
    pub(super) fn drop_menu(&self) -> Option<(Rect, Lie, Element<DesktopCommand>)> {
        self.asking.as_ref()?;
        let nothing = stack![].context_menu(Desktop::asking_menu).id(Part::Dropped);
        Some((Rect::default(), Lie::Fill, nothing))
    }

    fn asking_menu(&self) -> Menu<DesktopCommand> {
        let (desk, files) = (self.desk.get(), self.files.get());
        let Some(asked) = &self.asking else { return Menu::untitled(|_| {}) };
        let menu = self.around(&desk, &files, &[], |around| asked.files.menu(around));
        let (_, below) = menus::desktop::of_files(&files.settings().edited(menu), &of_chosen);
        Menu::untitled(|menu| lines::fill(menu, &desk, below, DesktopCommand::Act))
    }

    /// The person chose `does` for what was dropped with the other button.
    pub(super) fn answered(&mut self, does: &files::Does, cx: &mut Cx<Desktop>) {
        let Some(Asked { files, at, moved }) = self.asking.take() else { return };
        match (files.chosen(does), at, moved) {
            (Some(Paste { act: Act::Move, .. }), Some(at), Some(moved)) => {
                self.moved(&moved, at, cx);
            }
            (Some(paste), Some(at), _) => self.files_dropped(&paste, at, cx),
            (Some(paste), None, _) => {
                self.bring(&paste, cx);
            }
            (None, ..) => {}
        }
    }

    /// The icons `moved` were dropped at `point`.
    fn moved(&self, moved: &Moved, point: Point, cx: &mut Cx<Desktop>) {
        let desk = self.desk.get();
        let (grid, placed) = (self.grid(&desk), self.placed(&desk));
        let icons: Vec<Id> = moved.icons.iter().filter_map(|word| Id::of_word(word)).collect();
        let Some(pressed) = Id::of_word(&moved.pressed) else { return };
        let from = Point::new(f64::from(moved.from.0), f64::from(moved.from.1));
        let held = (&pressed, point - from);
        let change = grid::dropped(&grid, Desktop::rules(&desk), &placed, &icons, held);
        drop(desk);
        if let Some(change) = change {
            self.change(change, cx);
        }
    }

    /// The app `launcher` of a menu or the taskbar was dropped at `point`.
    fn app_dropped(&self, launcher: &str, point: Point, cx: &mut Cx<Desktop>) {
        let desk = self.desk.get();
        let (grid, placed) = (self.grid(&desk), self.placed(&desk));
        let rules = Desktop::rules(&desk);
        let there = placed.iter().find(|icon| icon.id.app() == Some(launcher));
        let change = if let Some(there) = there {
            let id = there.id.clone();
            let by = point - grid.rect(there.at).center();
            grid::dropped(&grid, rules, &placed, std::slice::from_ref(&id), (&id, by))
        } else {
            Some(grid::added(&grid, rules, &placed, launcher, point))
        };
        drop(desk);
        if let Some(change) = change {
            self.change(change, cx);
        }
    }

    /// The files of `paste` were dropped at `point`, to come into the
    /// Desktop folder. Each stands there from the start, also one that gets
    /// another name since its own is taken.
    fn files_dropped(&mut self, paste: &Paste, point: Point, cx: &mut Cx<Desktop>) {
        if self.folder.is_none() {
            return;
        }
        let names = paste.paths.iter().filter_map(|path| split(path));
        let new = names.filter(|(_, name)| self.item(name).is_none());
        let new: Vec<Name> = new.map(|(_, name)| Name::from(name)).collect();
        self.land(&new, point, cx);
        let work = self.bring(paste, cx);
        self.landing = work.map(|work| Landing { work, at: point, placed: new });
    }
}
