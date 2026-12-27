// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a screen shows on its desktop: which icons, where each stands, its
//! picture and its name.
//!
//! The home, Computer, the Trash and the drives come first, then the apps of
//! desktop.json(5), then the files in the order the person chose. In that
//! order each takes the first free place unless it has one of its own.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use dukui::icon;
use dukui::layout::{Point, Rect, Size};
use dukui::prelude::*;
use file_kit::kinds;
use file_kit::list::{Folder, Item};
use file_kit::marks;
use file_kit::names::Name;
use file_kit::naming;
use file_kit::pictures;
use file_kit::places::{Place, computer, trash};
use file_work::names::{Names, stem_and_ending};
use settings_file::desktop::{At, ICON_NAME_MOST};

use super::cell::{Cell, cell};
use super::{Desktop, DesktopCommand, Part};
use crate::desk::Desk;
use crate::desktop_files::DesktopFiles;
use crate::desktop_icons::grid::{ABOVE, Grid, LINE, Placed, Rules};
use crate::desktop_icons::keys::by_order;
use crate::desktop_icons::{Icon, Id};
use crate::icons::Side;
use crate::look::{Ground, ground, words};
use crate::panels::views::parts::Lie;
use crate::panels::{app_icon, lay};

/// The room of the line that offers to undo a removal.
const UNDO: Size = Size::new(300.0, 40.0);

/// The room of a name that cannot be given, with why under it.
const WRONG: Size = Size::new(340.0, 72.0);

/// What is around that in its room.
const EDGE: f64 = 8.0;

/// An icon before it is known where it stands: what it is, the place of its
/// own if it has one, and its name.
type Stood = (Id, Option<At>, Text);

impl Desktop {
    /// How large the panel is: what the taskbar leaves of its screen.
    pub(super) fn area(&self, desk: &Desk) -> Size {
        let text = system::accessibility().text_size();
        let (width, height) = lay::work_area(desk, self.screen).size();
        Size::new(f64::from(width) / text, f64::from(height) / text)
    }

    pub(super) fn grid(&self, desk: &Desk) -> Grid {
        Grid::new(self.area(desk), desk.icon_settings().size)
    }

    pub(super) fn rules(desk: &Desk) -> Rules {
        let icons = desk.icon_settings();
        Rules { grid: icons.grid, arrange: icons.arrange }
    }

    /// The icons that are there whatever is in the Desktop folder.
    fn before_files(desk: &Desk, files: &DesktopFiles) -> Vec<Stood> {
        let icons = desk.icon_settings();
        let own = |id: Id, words: Text| (id.clone(), files.at(&id), words);
        let mut all = Vec::new();
        all.extend(icons.home.then(|| own(Id::Home, Place::Home.words())));
        all.extend(icons.computer.then(|| own(Id::Computer, computer())));
        all.extend(icons.trash.then(|| own(Id::Trash, trash())));
        if icons.drives {
            let drives = files.plugged_in();
            all.extend(drives.map(|its| own(Id::Drive(its.said.device.clone()), its.words())));
        }
        let apps = desk.desktop_items().into_iter();
        all.extend(apps.map(|app| (Id::App(app.item.launcher), app.item.at, app.name.into())));
        all
    }

    /// The names of the files that show, in their order, and how many there
    /// is no place for: `room` is how many places there are. The last one
    /// says how many more there are.
    fn files_in(&self, room: usize) -> (Vec<Name>, usize) {
        let folder = self.folder.as_ref().filter(|folder| folder.phase().has_rows());
        let Some(folder) = folder else { return (Vec::new(), 0) };
        let keys = folder.keys();
        // Under its new name a file shows once the old one is gone, in the
        // place of that: until then it would be there twice.
        let early = self.named_early();
        let names = || keys.iter().filter(|name| early != Some(name));
        let count = names().count();
        let shown = if count > room { room.saturating_sub(1) } else { count };
        (names().take(shown).cloned().collect(), count - shown)
    }

    /// The new name of the file that was given one here, while the folder
    /// still has it under the old one too.
    pub(super) fn named_early(&self) -> Option<&Name> {
        let (from, to) = self.named.as_ref()?;
        (self.item(from).is_some() && self.item(to).is_some()).then_some(to)
    }

    /// The icons as this screen shows them, in the grid's order.
    pub(super) fn icons(&self, desk: &Desk) -> Vec<Icon> {
        if !desk.icons_on(self.screen) {
            return Vec::new();
        }
        let files = self.files.get();
        let grid = self.grid(desk);
        let mut all = Desktop::before_files(desk, &files);
        let (names, more) = self.files_in(grid.cells().saturating_sub(all.len()));
        let items = names.iter().filter_map(|name| self.item(name));
        all.extend(items.map(|item| {
            let id = Id::File(Arc::clone(&item.key));
            let at = files.at(&id);
            (id, at, Text::data(&files.name_of(item)))
        }));
        if more > 0 {
            all.push((Id::More, None, t!("and-more", count = more)));
        }
        let own: Vec<_> = all.iter().map(|(_, at, _)| *at).collect();
        let places = grid.place(&own, Desktop::rules(desk));
        let mut icons: Vec<Icon> = all
            .into_iter()
            .zip(places)
            .map(|((id, own, name), at)| {
                let moved = self.moving.as_ref().and_then(|moving| moving.of(&id));
                let placed = Placed { id, at: moved.unwrap_or(at), drifts: own.is_none() };
                Icon { rect: grid.rect(placed.at), placed, name }
            })
            .collect();
        icons.sort_by(by_order);
        icons
    }

    pub(super) fn placed(&self, desk: &Desk) -> Vec<Placed> {
        self.icons(desk).into_iter().map(|icon| icon.placed).collect()
    }

    /// What is known of the file with this name on the desktop.
    pub(super) fn item(&self, name: &str) -> Option<&Arc<Item>> {
        self.folder.as_ref()?.get(name)
    }

    /// The picture of the icon of `id`.
    pub(super) fn picture(
        &self,
        desk: &Desk,
        files: &DesktopFiles,
        id: &Id,
    ) -> Element<DesktopCommand> {
        let size = desk.icon_settings().size;
        let side = f64::from(size);
        let square = Length::Fixed(side);
        let set = |name: &'static str| icon::decorative(name).width(square).height(square);
        match id {
            Id::App(launcher) => app_icon(desk, Some(launcher), Side::Desktop(size as u16), side),
            Id::Home => set(Place::Home.icon()),
            Id::Computer => set("computer"),
            Id::Trash if files.trash_is_full() => set("user-trash-full"),
            Id::Trash => set("user-trash"),
            Id::Drive(device) => {
                set(files.drive(device).map_or("drive-removable-media-usb", |drive| drive.icon()))
            }
            Id::More => set(Place::Desktop.icon()),
            Id::File(name) => {
                let Some(item) = self.item(name) else { return set("text-x-generic") };
                // As in Atlas: the mark that matters most at the start.
                let mark = Length::Fixed((side / 3.0).clamp(9.0, 32.0));
                let corners = [Anchor::BottomStart, Anchor::BottomEnd];
                let folder = self.folder.as_ref().and_then(Folder::path);
                let served =
                    folder.is_some_and(|folder| files.household().serves(|| item.path(folder)));
                let marks = marks::of(item, served).zip(corners);
                let own = files.picture(&item.path(&files.folder()));
                let own = pictures::icon_of(item, set(kinds::icon(item)), own, side);
                marks.fold(own, |picture, (its, at)| {
                    let its = icon::icon(its.icon(), its.words()).width(mark).height(mark);
                    picture.overlay(its, at)
                })
            }
        }
    }

    /// Whether the icon of `id` is drawn fainter: a hidden file, one that was
    /// cut, and one that is being deleted.
    fn is_faint(&self, files: &DesktopFiles, id: &Id) -> bool {
        let Id::File(name) = id else { return false };
        let is_deleting = self.folder.as_ref().is_some_and(|folder| folder.is_deleting(name));
        is_deleting
            || self.item(name).is_some_and(|item| item.hidden)
            || files.is_cut(&file_work::join(&files.folder(), name))
    }

    /// The icon number `n` of `icons`, with its menu.
    pub(super) fn icon(
        &self,
        desk: &Desk,
        files: &DesktopFiles,
        icons: &[Icon],
        n: usize,
    ) -> Element<DesktopCommand> {
        let icon = &icons[n];
        let id = icon.id();
        let side = f64::from(desk.icon_settings().size);
        let renaming = self.surface.renaming().is_some_and(|renaming| renaming.id == *id);
        let words = if renaming { Text::data("") } else { icon.name.clone() };
        let shown = Cell {
            id: id.clone(),
            name: icon.name.clone(),
            icon: side,
            chosen: self.surface.is_chosen(id),
            resting: self.in_window,
            shaded: desk.bright_under(self.screen, self.under_name(desk, icon.rect, side)),
            faint: self.is_faint(files, id),
            position: (n + 1, icons.len()),
        };
        let of = id.clone();
        let cell = cell(shown, self.picture(desk, files, id), name(words))
            .context_menu(move |desktop: &Desktop| desktop.icon_menu(&of));
        let is_goal = self.goal_of(files, id).is_some()
            || id.app().is_some_and(|launcher| files.app_takes_files(launcher));
        let cell = if is_goal { Desktop::onto(cell, id) } else { cell };
        cell.id(Part::Icon(n)).key(id.word())
    }

    /// Where the name of the icon in `cell` lies, in the points of the
    /// screen.
    fn under_name(&self, desk: &Desk, cell: Rect, icon: f64) -> Rect {
        let text = system::accessibility().text_size();
        let left = if self.mirrored.load(Ordering::Relaxed) {
            self.area(desk).width - cell.right()
        } else {
            cell.left()
        };
        let top = cell.top() + ABOVE + icon;
        let free = lay::work_area(desk, self.screen);
        Rect::new(
            Point::new(f64::from(free.left) + left * text, f64::from(free.top) + top * text),
            Size::new(cell.width() * text, 2.0 * LINE * text),
        )
    }

    /// What is wrong with the name that is being typed, for a file.
    pub(super) fn wrong_name(&self) -> Option<Text> {
        let renaming = self.surface.renaming()?;
        let own = renaming.id.file()?;
        let other = self.item(&renaming.text).filter(|other| other.key != *own);
        // The Desktop folder is on the main disk, which takes any name.
        naming::wrong(&renaming.text, Names::Any)
            .or_else(|| other.map(|other| naming::is_there(other.is_folder())))
    }

    /// The field that types a name, over the name of its icon.
    pub(super) fn field(
        &self,
        desk: &Desk,
        icons: &[Icon],
    ) -> Vec<(Rect, Lie, Element<DesktopCommand>)> {
        let Some(renaming) = self.surface.renaming() else { return Vec::new() };
        let Some(icon) = icons.iter().find(|icon| *icon.id() == renaming.id) else {
            return Vec::new();
        };
        let top = icon.rect.top() + ABOVE + f64::from(desk.icon_settings().size);
        let place = Rect::new(
            Point::new((icon.rect.left() - 12.0).max(0.0), top),
            Size::new(icon.rect.width() + 24.0, 28.0),
        );
        let field = text_field(&renaming.text, DesktopCommand::Name)
            .on_submit(DesktopCommand::KeepName)
            .on_cancel(DesktopCommand::LeaveName);
        let field = match renaming.id.file().and_then(|name| self.item(name)) {
            // A new name of a file rarely means another ending.
            Some(item) if !item.is_folder() => {
                field.selected_to(stem_and_ending(&item.name).0.len())
            }
            Some(_) => field.selected(),
            None => field.max_length(ICON_NAME_MOST).selected(),
        };
        let wrong = self.wrong_name();
        let is_wrong = wrong.is_some();
        let field = field
            .error(wrong)
            .width(Length::Fill)
            .into_element()
            .accessible_name(t!("name-of-icon"))
            .initial_focus()
            .id(Part::Name);
        let field = col![field].width(Length::Fill).key("name");
        if !is_wrong {
            return vec![(place, Lie::Fill, field)];
        }
        // What is wrong stands on a frame: nobody could read it on the
        // picture behind the icons.
        let area = self.area(desk);
        let within = |at: f64, most: f64| (at - EDGE).min(most).max(0.0);
        let left = within(place.left(), area.width - WRONG.width);
        let frame =
            Rect::new(Point::new(left, within(place.top(), area.height - WRONG.height)), WRONG);
        let under = ground(Ground::Frame, spacer().scheme(desk.on_frame())).key("wrong");
        let field = field.scheme(desk.on_frame());
        vec![(frame, Lie::Fill, under), (frame.inset(EDGE), Lie::Fill, field)]
    }

    /// The line that offers to undo, where the icon was.
    pub(super) fn undo(&self, desk: &Desk) -> Option<(Rect, Lie, Element<DesktopCommand>)> {
        let removed = self.surface.removed()?;
        let area = self.area(desk);
        let within = |at: f64, most: f64| at.min(most).max(0.0);
        let corner = Point::new(
            within(removed.at.left(), area.width - UNDO.width),
            within(removed.at.top(), area.height - UNDO.height),
        );
        let said = words(t!("removed-from-desktop")).halo().into_element();
        let line = row![said, spacer().width(Length::Fill), button(DesktopCommand::Undo)]
            .spacing(8.0)
            .padding(8.0)
            .align(Align::Center)
            .width(Length::Fill)
            .height(Length::Fill)
            .scheme(desk.on_frame());
        Some((Rect::new(corner, UNDO), Lie::Fill, ground(Ground::Frame, line).key("undo")))
    }
}

/// Whether the files of the Desktop folder show on `screen`.
pub(super) fn shows_files(desk: &Desk, screen: dukui::shell::ScreenId) -> bool {
    desk.icons_on(screen) && desk.icon_settings().files
}

/// The names of the files among `icons`.
pub(super) fn files_of(icons: &[Icon]) -> Vec<Name> {
    icons.iter().filter_map(|icon| icon.id().file().cloned()).collect()
}

/// Whether every one of `names` that `folder` has can be sorted by now.
pub(super) fn is_sorted(folder: &Folder, names: &[Name]) -> bool {
    let is_known = |name: &Name| folder.get(name).is_none_or(|item| item.facts.is_some());
    !folder.order().needs_facts() || names.iter().all(is_known)
}

/// The name under an icon.
pub(super) fn name(name: Text) -> Element<DesktopCommand> {
    let name = words(name).style(TextStyle::caption());
    name.two_lines(LINE).centered().halo().into_element()
}
