// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One folder of the window, or one of two side by side: its name with
//! what is in it, and its files as the view shows them.

use dukui::menu;
use dukui::prelude::*;
use dukui::style::Token;
use file_kit::list::{Count, Folder};
use file_kit::menus::Part;
use file_kit::names;
use file_kit::places::{Places, Where, drive_of, network_of};
use file_kit::search::Search;
use file_work::places::EVERYONE;
use settings_file::files::Look;

use super::{address, drops, earlier, name_of, search, trouble};
use crate::bring_in;
use crate::commands::{AtlasCommand, MenuOf, Said};
use crate::look::{Face, Ground, Sign, ground, press, sign, turning};
use crate::menu::put;
use crate::network::page;
use crate::pane::Pane;
use crate::places as special;
use crate::recent_row::recent_row;
use crate::views;
use crate::window::Atlas;
use crate::words;

/// The folder of `pane`, which is one of `two`, or alone. Over the home
/// folder are the `recent` files, where they have room.
pub fn half(atlas: &Atlas, pane: &Pane, two: bool, recent: bool) -> Element<AtlasCommand> {
    // The address keeps its own height, with the room around it.
    let address = two
        .then(|| row![address::address(atlas, pane)].padding(Inset::vertical(4.0).horizontal(6.0)));
    let content = match (&pane.photos, pane.search()) {
        (Some(photos), _) => bring_in::page(atlas, pane, photos),
        (None, Some(search)) => found(atlas, pane, search),
        (None, None) => files(atlas, pane, recent),
    };
    let half = col![address, content.height(Length::Fill)].spacing(0.0);
    if two {
        let used = pane.id() == atlas.used().id();
        let turned = (!used).then(|| AtlasCommand::Pane(pane.id(), Said::Turned));
        turning(ground(Ground::Half { used }, half), turned)
    } else {
        half
    }
}

/// The files of `pane`, under their head and, with `recent`, the row of the
/// recent ones.
fn files(atlas: &Atlas, pane: &Pane, recent: bool) -> Element<AtlasCommand> {
    let head = match pane.was() {
        Some(was) => earlier::band(atlas, pane, was),
        None => head(atlas, pane),
    };
    let trash = (*pane.place() == Where::Trash).then(|| special::trash_line(atlas, pane));
    let recent = recent.then(|| recent_row(atlas, pane)).flatten();
    let files = col![head, trash, recent, folder(atlas, pane)].spacing(0.0);
    drops::onto(files.into_element(), pane.place())
}

/// What `pane` found for `search`, between the buttons that say more of the
/// search and what there is to say of it.
pub(crate) fn found(atlas: &Atlas, pane: &Pane, search: &Search) -> Element<AtlasCommand> {
    col![
        search::chips(atlas, pane, search),
        folder(atlas, pane),
        search::foot(atlas, pane, search),
    ]
    .spacing(0.0)
    .into_element()
}

/// What is in the folder of `pane`, without its name.
pub(crate) fn folder(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    col![waiting(pane), content(atlas, pane).height(Length::Fill)].spacing(0.0).height(Length::Fill)
}

fn content(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    match pane.place() {
        Where::Computer => return special::computer(atlas, pane),
        Where::Network => return page::page(atlas, pane),
        _ => {}
    }
    let Some(rows) = pane.rows() else { return Element::empty() };
    // In Columns only the folder's own column has what is the matter.
    let instead = trouble::instead(atlas, pane, rows).filter(|_| pane.view().look != Look::Columns);
    instead.unwrap_or_else(|| views::shown(atlas, pane))
}

/// The thin bar while the order waits for what is not known yet.
fn waiting(pane: &Pane) -> Option<Element<AtlasCommand>> {
    let far = pane.rows()?.waits_for_facts()?;
    Some(progress(f64::from(far)).height(Length::Fixed(3.0)))
}

/// The name of the folder, what is in it, and its order.
fn head(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    let (name, _) = name_of(pane, common.places(), atlas.now);
    let name = text(name).category().color(Token::Instruction);
    let line = text(line(atlas, pane)).caption().single_line().width(Length::Fill);
    let has_rows = pane.rows().is_some_and(Folder::has_rows);
    let sorts = has_rows.then(|| sorts(atlas, pane));
    let below = row![line, sorts].spacing(Space::Related).align(Align::End);
    let head = col![name.into_element().heading_level(1), below].spacing(Space::Tight);
    ground(Ground::Head, head.padding(Inset::vertical(8.0).horizontal(14.0).bottom(6.0)))
}

/// "Sort: Name", which opens the orders.
fn sorts(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    let around = atlas.around(&common, pane, &[], &[]);
    let orders = menu::Menu::untitled(|entries| {
        if let Part::More { parts, .. } = around.sorts() {
            put(&parts, &pane.about(), entries);
        }
    });
    let words = t!("atlas-sort", by = pane.view().order.by.words());
    let id = MenuOf::Sort(pane.id());
    press(Face::Step, words.clone(), AtlasCommand::Opens(id))
        .opens(false)
        .holds(
            row![text(words).caption().link(), sign(Sign::Below, 8.0, Token::Link)]
                .spacing(Space::Label)
                .align(Align::Center),
        )
        .id(id)
        .context_menu(orders)
}

/// "11 items · 2.1 GB · on Main disk", or what is chosen of them. The top of
/// a drive, of a phone and of a place on another computer says how much room
/// that has, as its name stands over it.
fn line(atlas: &Atlas, pane: &Pane) -> Text {
    let common = atlas.common.get();
    let Some(rows) = pane.rows() else {
        return special::line_of(pane.place(), &common);
    };
    if !rows.has_rows() {
        return words::none();
    }
    let count = rows.count();
    let units = common.units();
    let chosen = pane.chosen().len();
    if *pane.place() == Where::Recent && chosen == 0 {
        return t!("atlas-line-recent");
    }
    if pane.path() == Some(EVERYONE) && chosen == 0 {
        return t!("atlas-line-everyone", people = common.household().people.persons());
    }
    if chosen > 0 {
        let of = rows.count_of(pane.chosen().keys().iter());
        let size = of.whole.then(|| names::size(of.bytes, units));
        return match size {
            Some(size) => {
                t!("atlas-line-chosen-size", count = all(&count), chosen = chosen, size = size)
            }
            None => t!("atlas-line-chosen", count = all(&count), chosen = chosen),
        };
    }
    let room = pane.path().and_then(|path| match common.top_of_drive(path) {
        Some(drive) => Some(drive.line(units)),
        None => Some(common.room_on(path)?.words(units)),
    });
    if let Some(room) = room {
        return t!("atlas-line-room", count = all(&count), room = room);
    }
    let on = pane.path().and_then(|path| on(path, rows.is_far(), common.places()));
    match (count.whole, on) {
        (true, Some(on)) => {
            let size = names::size(count.bytes, units);
            t!("atlas-line-size-on", count = all(&count), size = size, on = on)
        }
        (false, Some(on)) => t!("atlas-line-on", count = all(&count), on = on),
        (true, None) => {
            t!("atlas-line-size", count = all(&count), size = names::size(count.bytes, units))
        }
        (false, None) => t!("atlas-line", count = all(&count)),
    }
}

/// Where the folder at `path` is: "on Main disk", or the name of the place on
/// another computer. Nothing for the top of such a place, whose name stands
/// over the line, nor for a folder that `is_far` and in no place of Atlas's:
/// on which computer it is only whoever attached it knows.
fn on(path: &str, is_far: bool, places: &Places) -> Option<Text> {
    match drive_of(path) {
        Some(top) if top == path => None,
        Some(top) if network_of(top).is_some() => Some(places.words(top)),
        None if is_far => None,
        _ => Some(t!("atlas-line-drive", drive = places.drive_words(path))),
    }
}

fn all(count: &Count) -> usize {
    count.folders + count.files
}

#[cfg(test)]
mod tests {
    use file_kit::places::Places;

    use super::on;
    use crate::scratch::said;

    #[test]
    fn the_line_says_where_a_folder_is_and_never_the_wrong_drive() {
        let places = Places::new("/users/dana");
        let on = |path: &str, is_far| on(path, is_far, &places).map(|words| said(&words));
        let on_main = Some("on Main disk".to_owned());
        assert_eq!(on("/users/dana/documents", false), on_main);
        assert_eq!(on("/volumes/STICK/photos", false).as_deref(), Some("on STICK"));
        assert_eq!(on("/phones/Pixel 9/DCIM", true).as_deref(), Some("on Pixel 9"));
        assert_eq!(on("/network/nas/media/Films", true).as_deref(), Some("media on nas"));
        for path in ["/network/nas", "/network/nas/media", "/network/nas:", "/users/dana/nas"] {
            assert_eq!(on(path, true), None, "{path}");
        }
    }
}
