// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sidebar: the favorites, the home with its folders, the drives, the
//! phones and the Trash.

use dukui::drag::DropOffer;
use dukui::prelude::*;
use dukui::style::Token;
use dukui::{RowState, TextStyle, Weight};
use dukui::{icon, menu};
use file_kit::drives::Drive;
use file_kit::in_front::with_keyboard;
use file_kit::menus::{Around, Does, Menu};
use file_kit::places::{self, Where};
use file_kit::sidebar::of_home;
use file_work::places::EVERYONE;

use super::{drops, name_at};
use crate::commands::{About, AtlasCommand};
use crate::common::Common;
use crate::look::{Face, Sign, Tone, press, room, sign, sized, tag, used};
use crate::sidebar::{OnSidebar, Row, favorite_words, group, is_new, place_of, row_of};
use crate::window::Atlas;
use crate::words;

/// How wide it is at first, in points, and at the least.
const WIDTH: f64 = 176.0;
const LEAST: f64 = 120.0;
const ICON: f64 = 16.0;
/// The bar with the room on a drive.
const BAR: f64 = 4.0;

/// The sidebar of `atlas`.
pub fn sidebar(atlas: &Atlas) -> Pane<AtlasCommand> {
    let common = atlas.common.get();
    let mut selection = Selection::default();
    if let Some(row) = row_of(atlas.used().place(), &common) {
        selection.select(row);
    }
    let press = |change: SelectionChange<Row>| match change.keys().first() {
        Some(row) => AtlasCommand::Sidebar(OnSidebar::Press(row.clone())),
        None => AtlasCommand::Nothing,
    };
    let said = AtlasCommand::Sidebar;
    let tree = tree(side_rows, Atlas::side_beneath, Atlas::side_row)
        .selection(&selection, press)
        .single()
        .on_walk(move |row| said(OnSidebar::Walk(row)))
        .on_activate(move |row| said(OnSidebar::Press(row)))
        .expanded(&unfolded(atlas), move |rows| said(OnSidebar::Unfold(rows)))
        .on_middle_press(move |row| Some(said(OnSidebar::Middle(row))))
        .row_name(|atlas: &Atlas, row| atlas.side_name(row).0)
        .row_state(|atlas: &Atlas, row| match row {
            Row::Favorite(path) if atlas.sidebar.gone.iter().any(|gone| **gone == **path) => {
                RowState::faint()
            }
            _ => RowState::plain(),
        })
        .reorder(move |moved| said(OnSidebar::Moved(moved)))
        .drop(&drops::files(), move |data| said(OnSidebar::Dropped(data)))
        .accepts(|atlas: &Atlas, offer: &DropOffer| atlas.sidebar_takes(offer))
        .drop_words(|atlas: &Atlas, offer: &DropOffer| atlas.sidebar_drop_words(offer))
        .spring_loaded(|atlas: &Atlas, row: &Row| {
            place_of(row, &atlas.common.get())
                .map(|_| AtlasCommand::Sidebar(OnSidebar::Press(row.clone())))
        });
    let tree = tree.into_element().accessible_name(t!("atlas-sidebar"));
    let tree =
        with_keyboard(tree, said(OnSidebar::Keyboard(true)), said(OnSidebar::Keyboard(false)));
    pane(tree.padding(Inset::vertical(8.0).horizontal(4.0)).width(Length::Fixed(WIDTH)))
        .min_width(LEAST)
        .title(t!("atlas-sidebar"))
}

/// The rows whose rows show.
fn unfolded(atlas: &Atlas) -> Keys<Row> {
    let kept = atlas.kept.get();
    let groups = [Row::Favorites, Row::Home, Row::Computer, Row::Network].into_iter();
    let groups = groups.filter(|row| {
        group(row).is_some_and(|name| !kept.folded.iter().any(|folded| folded == name))
    });
    let branches = atlas.sidebar.open_branches().map(|path| Row::Folder(path.into()));
    groups.chain(branches).collect()
}

/// The groups and the Trash, in which nothing is chosen for a program.
fn side_rows(atlas: &Atlas) -> Keys<Row> {
    let network = atlas.common.get().may_connect().then_some(Row::Network);
    let trash = atlas.chooser.is_none().then_some(Row::Trash);
    let groups = [Row::Favorites, Row::Home, Row::Computer];
    groups.into_iter().chain(network).chain(trash).collect()
}

impl Atlas {
    fn side_beneath(&self, row: &Row) -> TreeChildren<Row> {
        let common = self.common.get();
        let folders = |paths: Vec<String>| {
            TreeChildren::Keys(paths.into_iter().map(|path| Row::Folder(path.into())).collect())
        };
        match row {
            Row::Favorites => {
                let favorites = common.files().sidebar.favorites.iter();
                let rows = favorites.map(|one| Row::Favorite(one.path.as_str().into()));
                let searches = common.files().search.kept.iter();
                let rows = rows.chain(searches.map(|one| Row::Search(one.name.as_str().into())));
                TreeChildren::Keys([Row::Recent].into_iter().chain(rows).collect())
            }
            Row::Home => match self.sidebar.folders(common.places().home()) {
                Some(found) => {
                    let all = of_home(found, &common.files().sidebar, common.places());
                    folders(all.into_iter().filter(|its| its.shows).map(|its| its.path).collect())
                }
                None => TreeChildren::Keys(Keys::default()),
            },
            Row::Computer => {
                let drives = common.drives().all().iter();
                let drives = drives.map(|drive| Row::Drive(drive.said.device.as_str().into()));
                let phones = common.phones_there().unwrap_or_default().iter();
                let phones = phones.map(|phone| Row::Phone(phone.path.as_str().into()));
                let household = common.household();
                let everyone = household.is_shared().then_some(Row::Everyone);
                let is_there = *self.used().place() == Where::Shared;
                let shared = !household.shares.with_me.is_empty() || is_there;
                let shared = shared.then_some(Row::Shared);
                TreeChildren::Keys(drives.chain(phones).chain(everyone).chain(shared).collect())
            }
            // "Empty" under it would be said of the network, which has more
            // on its page than the places that are kept.
            Row::Network if common.others().places().is_empty() => TreeChildren::None,
            Row::Network => {
                let places = common.others().places().iter();
                TreeChildren::Keys(places.map(|its| Row::Place(its.path.as_str().into())).collect())
            }
            Row::Folder(path) if self.sidebar.is_open(path) => {
                self.sidebar.folders(path).map_or(TreeChildren::Loading, folders)
            }
            Row::Folder(_) => TreeChildren::Loading,
            Row::Trash
            | Row::Recent
            | Row::Favorite(_)
            | Row::Search(_)
            | Row::Drive(_)
            | Row::Phone(_)
            | Row::Everyone
            | Row::Shared
            | Row::Place(_) => TreeChildren::None,
        }
    }

    /// The words of `row`, and its icon.
    fn side_name(&self, row: &Row) -> (Text, &'static str) {
        let common = self.common.get();
        match row {
            Row::Favorites => (t!("atlas-favorites"), "starred"),
            Row::Home => {
                let home = Where::Folder(common.places().home().to_owned());
                name_at(&home, common.places(), self.now)
            }
            Row::Computer => (t!("atlas-this-computer"), "computer"),
            Row::Trash => {
                let is_full = self.sidebar.in_trash() > 0;
                (places::trash(), if is_full { "user-trash-full" } else { "user-trash" })
            }
            Row::Recent => name_at(&Where::Recent, common.places(), self.now),
            Row::Favorite(path) => (favorite_words(path, &common), common.places().icon(path)),
            Row::Search(name) => (Text::data(name), "edit-find"),
            Row::Shared => name_at(&Where::Shared, common.places(), self.now),
            Row::Network => name_at(&Where::Network, common.places(), self.now),
            Row::Everyone => (common.places().words(EVERYONE), common.places().icon(EVERYONE)),
            Row::Folder(path) | Row::Phone(path) | Row::Place(path) => {
                (common.places().words(path), common.places().icon(path))
            }
            Row::Drive(device) => match common.drive(device) {
                Some(drive) => (drive.words(), drive.icon()),
                None => (Text::data(device), "drive-harddisk"),
            },
        }
    }

    fn side_row(&self, row: &Row) -> Element<AtlasCommand> {
        let (name, icon) = self.side_name(row);
        let is_heading = group(row).is_some() || *row == Row::Trash;
        let words = text(name).single_line();
        let words = if is_heading {
            words.style(TextStyle::body().weight(Weight::Semibold))
        } else {
            words
        };
        let common = self.common.get();
        let words = match row {
            // The mark stands right behind the name, and never makes way for it.
            Row::Folder(path) if is_new(path, &common, &self.kept.get()) => {
                let mark = tag(Tone::New, t!("atlas-new"));
                row![words.shrink_priority(1), mark, spacer()].spacing(12.0).align(Align::Center)
            }
            _ => words.into_element(),
        };
        let words = words.width(Length::Fill).shrink_priority(1);
        let line = row![sized(icon::decorative(icon), ICON), words, self.side_end(row)]
            .spacing(6.0)
            .align(Align::Center);
        let room = match row {
            Row::Drive(device) => common.drive(device).and_then(|drive| below(drive, &common)),
            Row::Phone(path) | Row::Place(path) => common
                .room_on(path)
                .map(|room| used(room, room.is_nearly_full()).height(Length::Fixed(BAR))),
            _ => None,
        };
        let whole = match room {
            Some(bar) => {
                let around = Inset::default().end(4.0).bottom(3.0).start(22.0);
                col![line, row![bar].padding(around)].spacing(1.0)
            }
            None => line,
        };
        // A group stands a little apart from the one above it.
        let above = if is_heading && *row != Row::Favorites { 6.0 } else { 2.0 };
        whole.padding(Inset::vertical(above).bottom(2.0)).context_menu(self.side_menu(row))
    }

    /// What stands at the end of `row`.
    fn side_end(&self, row: &Row) -> Option<Element<AtlasCommand>> {
        let common = self.common.get();
        match row {
            Row::Favorites => {
                let add = AtlasCommand::choice(
                    t!("atlas-add-favorite"),
                    "list-add",
                    AtlasCommand::Sidebar(OnSidebar::Add),
                );
                let words = add.message().unwrap_or_else(words::none);
                let plus = row![sign(Sign::Plus, 9.0, Token::Muted)].padding(3.5);
                Some(press(Face::Framed, words.clone(), add).holds(plus).tooltip(words))
            }
            Row::Drive(device) => {
                let drive = common
                    .drive(device)
                    .filter(|drive| drive.can_be_ejected() && common.on_its_way(drive).is_none())?;
                let about = About::Drive(device.to_string());
                let around =
                    Around { drive: Some(drive), ..self.around(&common, self.used(), &[], &[]) };
                Some(goes_out(AtlasCommand::line(&around.line(Does::Eject), &about)))
            }
            Row::Phone(path) if !common.is_worked_on(path) => {
                let about = About::Place(Where::Folder(path.to_string()));
                let around = self.around_phone(&common, path);
                Some(goes_out(AtlasCommand::line(&around.line(Does::Disconnect), &about)))
            }
            Row::Trash => {
                let count = self.sidebar.in_trash();
                (count > 0).then(|| {
                    let count = text(dukui::format::number(count)).caption();
                    count.padding(Inset::default().end(4.0))
                })
            }
            _ => None,
        }
    }

    fn side_menu(&self, row: &Row) -> ContextMenu<AtlasCommand> {
        let common = self.common.get();
        let Some(place) = place_of(row, &common) else {
            return match row {
                Row::Drive(device) => self.drive_menu(device),
                _ => menu::Menu::untitled(|_| {}),
            };
        };
        let around = Around { at: &place, ..self.around(&common, self.used(), &[], &[]) };
        let menu: Menu = match row {
            Row::Drive(device) => return self.drive_menu(device),
            Row::Trash => Around { rows: self.sidebar.in_trash(), ..around }.sidebar_trash(),
            Row::Recent => around.sidebar_recent(),
            Row::Favorite(_) => around.favorite(),
            Row::Search(_) => around.kept_search(),
            Row::Phone(path) => self.around_phone(&common, path).phone(),
            Row::Network => around.sidebar_network(),
            Row::Place(path) => Around { place: common.others().place(path), ..around }.place(),
            _ => around.sidebar_folder(),
        };
        self.context(&common, menu, &About::Place(place))
    }

    /// What is around the phone whose folder is `path`.
    pub(crate) fn around_phone<'a>(&'a self, common: &'a Common, path: &str) -> Around<'a> {
        let phone_works = common.is_worked_on(path);
        let around = self.around(common, self.used(), &[], &[]);
        Around { phone: common.phone(path), phone_works, ..around }
    }

    fn drive_menu(&self, device: &str) -> ContextMenu<AtlasCommand> {
        let common = self.common.get();
        let around = self.around(&common, self.used(), &[], &[]);
        let around = Around { drive: common.drive(device), ..around };
        self.context(&common, around.drive(), &About::Drive(device.to_owned()))
    }
}

/// The sign that sends `command`, which has a drive or a phone let go of.
pub(crate) fn goes_out(command: AtlasCommand) -> Element<AtlasCommand> {
    let words = command.message().unwrap_or_else(words::none);
    let picture = row![sign(Sign::Eject, 11.0, Token::Muted)].padding(2.0);
    press(Face::Sign, words.clone(), command).holds(picture).tooltip(words)
}

/// What stands under the name of `drive`: how full it is, or that it is on
/// its way out.
fn below(drive: &Drive, common: &Common) -> Option<Element<AtlasCommand>> {
    if let Some(leaves) = common.on_its_way(drive) {
        return Some(text(leaves).caption().into_element());
    }
    room(drive).map(|bar| bar.height(Length::Fixed(BAR)))
}
