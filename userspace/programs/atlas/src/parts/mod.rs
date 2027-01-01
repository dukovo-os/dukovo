// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a window shows, from the tabs in its title bar down to the details
//! at its bottom, each part in a file of its own.

mod address;
mod bar;
mod drops;
mod earlier;
mod foot;
mod half;
mod header;
mod notices;
mod search;
mod sidebar;
mod trouble;

pub(crate) use sidebar::goes_out;

use dukui::prelude::*;
use file_kit::in_front::in_front;
use file_kit::menus::Does;
use file_kit::places::{self, NETWORK, Places, Where};
use settings_file::files::Look;

use crate::commands::{AtlasCommand, MenuOf};
use crate::pane::Pane;
use crate::preview;
use crate::window::Atlas;

pub(crate) use address::address;
pub(crate) use bar::places;
pub(crate) use drops::{carried, drag_preview, files};
pub(crate) use half::{folder, found};
pub(crate) use header::ball;
pub(crate) use notices::troubles;
pub(crate) use search::field;
pub(crate) use sidebar::sidebar;
pub(crate) use trouble::{instead, nothing_here};

/// The least the folders are high over the details, in points.
const FOLDERS: f64 = 120.0;

/// How narrow a window is, in points, whose sidebar is a menu in the command bar.
const NARROW: f64 = 720.0;
/// How low one is that has all its room for the files, and none for the
/// details or the greeting.
const LOW: f64 = 480.0;
/// How high one is at the least that has room for the recent files over the
/// home folder.
const HIGH: f64 = 520.0;
/// How wide one is at the least that has room for the preview at its side.
const WIDE: f64 = 900.0;

/// How wide the preview is until somebody makes it wider, and the least it can
/// be, in points.
const PREVIEW: f64 = 200.0;
pub(crate) const PREVIEW_LEAST: f64 = 160.0;

/// The window `atlas`.
pub fn window(atlas: &Atlas) -> Element<AtlasCommand> {
    let window = responsive(within)
        .title_bar(header::tabs(atlas))
        .window_title(title(atlas))
        .full_screen(atlas.full_screen, |_| AtlasCommand::Key(Does::FullScreen))
        .dialog(atlas.dialog());
    AtlasCommand::keyed().fold(window, |window, command| window.offer(command))
}

/// Everything under the tabs.
fn within(atlas: &Atlas, room: dukui::Room) -> Element<AtlasCommand> {
    let kept = atlas.kept.get();
    let (is_wide, is_high) = (room.width() >= NARROW, room.height() >= LOW);
    let has_side = room.width() >= WIDE;
    // The last of the columns is the preview already.
    let shows_side = atlas.has_preview() && has_side && atlas.used().view().look != Look::Columns;
    let details = is_high.then_some(Does::Details);
    let button = if has_side { Some(Does::PreviewPane) } else { details };
    let sides = Sides {
        sidebar: kept.sidebar && is_wide,
        details: kept.details && is_high,
        preview: shows_side,
        recent: room.height() >= HIGH,
    };
    col![
        header::header(atlas),
        bar::bar(atlas, kept.sidebar && !is_wide, button),
        notices::notices(atlas, is_high),
        below(atlas, sides).height(Length::Fill),
        drop_menu(atlas),
        in_front(AtlasCommand::Covered(true), AtlasCommand::Covered(false)),
    ]
    .spacing(0.0)
}

/// The menu of what was dropped with the other button, on a part of the
/// window that shows nothing: the menu opens where the drop was.
fn drop_menu(atlas: &Atlas) -> Option<Element<AtlasCommand>> {
    atlas.asking.as_ref()?;
    let nothing = stack![].context_menu(Atlas::asking_menu);
    Some(nothing.id(MenuOf::Dropped))
}

/// What shows beside the folders.
#[derive(Clone, Copy)]
struct Sides {
    sidebar: bool,
    details: bool,
    preview: bool,
    /// The row of recent files over the home folder, if that shows.
    recent: bool,
}

/// The sidebar and the folders, with the details under them and the preview
/// at their side.
fn below(atlas: &Atlas, sides: Sides) -> Element<AtlasCommand> {
    let folders = pane(folders(atlas, sides)).min_width(260.0);
    // The two have keys, so that a sidebar that comes back is one.
    let sidebar = sides.sidebar.then(|| sidebar::sidebar(atlas).key("sidebar"));
    let preview = sides.preview.then(|| {
        let preview = preview::pane(atlas).width(Length::Fixed(PREVIEW));
        pane(preview).min_width(PREVIEW_LEAST).key("preview")
    });
    let panes = sidebar.into_iter().chain([folders.key("folders")]).chain(preview);
    split(panes).id("atlas.sides").into_element()
}

fn folders(atlas: &Atlas, sides: Sides) -> Element<AtlasCommand> {
    let halves = atlas.halves();
    let two = halves.are_two();
    let shown = halves.iter().map(|pane| half::half(atlas, pane, two, sides.recent).key(pane.id()));
    let folders = if two {
        split(shown).id("atlas.halves").into_element()
    } else {
        col(shown).into_element()
    };
    // What was done, with its Undo, is said over their foot, clear of the
    // details.
    let folders = pane(folders.height(Length::Fill).holds_notes()).min_height(FOLDERS);
    let details = sides.details.then(|| pane(foot::foot(atlas)).fits().key("details"));
    // The two have keys, so that details that come back leave the folders be.
    // What was found says the same whatever is chosen in it, so that no row
    // moves between the two presses that open one, and the page that brings
    // in photos says all there is to say itself.
    let used = atlas.used();
    let says_itself = used.search().is_some() || used.photos.is_some();
    let details = if says_itself { None } else { details };
    split([folders.key("folders")].into_iter().chain(details))
        .down()
        .id("atlas.foot")
        .into_element()
}

/// The name of what `pane` shows, and its icon, as of `now`.
pub(crate) fn name_of(pane: &Pane, names: &Places, now: DateTime) -> (Text, &'static str) {
    name_at(pane.place(), names, now)
}

/// The name of the place `at`, and its icon, as of `now`.
pub(crate) fn name_at(at: &Where, names: &Places, now: DateTime) -> (Text, &'static str) {
    match at {
        Where::Folder(path) | Where::Administrator(path) => (names.words(path), names.icon(path)),
        Where::Computer => (places::computer(), "computer"),
        Where::Trash => (places::trash(), "user-trash"),
        Where::Recent => (places::recent(), "text-x-generic"),
        Where::Shared => (places::shared(), "system-users"),
        Where::Network => (places::network(), names.icon(NETWORK)),
        Where::Search(search) => (search.title(names), "edit-find"),
        Where::Earlier(was) => {
            let path = was.now();
            (was.title(names.words(&path), now), names.icon(&path))
        }
        Where::Photos(path) => (places::photos(), names.icon(path)),
    }
}

/// The window's title: the name of its folder, or of both.
fn title(atlas: &Atlas) -> Text {
    let common = atlas.common.get();
    let names = atlas.halves().iter().map(|pane| {
        let (name, _) = name_of(pane, common.places(), atlas.now);
        match pane.place() {
            Where::Administrator(_) => t!("atlas-title-administrator", name = name),
            _ => name,
        }
    });
    let mut names = names.collect::<Vec<_>>().into_iter();
    match (names.next(), names.next()) {
        (Some(left), Some(right)) => t!("atlas-title-two", left = left, right = right),
        (one, _) => one.unwrap_or_else(crate::words::none),
    }
}
