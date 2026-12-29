// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is dragged from the lists, and the places that take it.

use dukui::drag::drag_stack;
use dukui::icon;
use dukui::prelude::*;
use file_kit::drag::Dragged;
use file_kit::kinds;
use file_kit::names::Name;
use file_kit::places::Where;

use crate::commands::AtlasCommand;
use crate::listed::ListId;
use crate::look::sized;
use crate::window::Atlas;

/// How many files a drag shows at the pointer.
const SHOWN: usize = 3;
/// How large, in points.
const ICON: f64 = 32.0;

/// What is taken wherever files can be dropped: files, and the paths that a
/// drag of this program has beside them, which tell it from the others.
pub(crate) fn files() -> [DataKind; 2] {
    [DataKind::Files, DataKind::own::<Vec<String>>()]
}

/// `element`, which takes files for the place `to` and opens it when they
/// are held over it.
pub(super) fn onto(element: Element<AtlasCommand>, to: &Where) -> Element<AtlasCommand> {
    let (drop, takes, words) = (to.clone(), to.clone(), to.clone());
    element
        .drop(&files(), move |data| AtlasCommand::Dropped(drop.clone(), data))
        .accepts(move |atlas: &Atlas, offer: &DropOffer| atlas.takes(&takes, offer))
        .drop_words(move |atlas: &Atlas, offer: &DropOffer| {
            atlas.drop_words(&words, offer).unwrap_or_else(crate::words::none)
        })
}

/// What a drag of `keys` from the list `list` carries. It notes them for the
/// places it comes over.
pub(crate) fn carried(atlas: &Atlas, list: ListId, keys: &Keys<Name>) -> DragData {
    let common = atlas.common.get();
    let Some(listed) = atlas.listed(list) else { return DragData::files(Vec::<FileRef>::new()) };
    let folder = listed.path().unwrap_or("/");
    let paths = keys.iter().filter_map(|key| Some(listed.get(key)?.path(folder)));
    let paths: Vec<String> = paths.collect();
    let may_leave = listed.rows().is_none_or(|rows| rows.may().change);
    let dragged = Dragged::new(paths.clone(), may_leave, common.places());
    let files = DragData::files(paths.iter().map(FileRef::at));
    // What takes no files, as a terminal, takes their paths.
    let files = files.and(DragData::text(paths.join("\n")));
    let files = if dragged.is_on_main_disk(common.places()) { files.on_main_disk() } else { files };
    common.drags(dragged);
    let rows = keys.iter().filter_map(|key| Some(listed.get(key)?.planned(folder, None)));
    common.take_up_files(rows);
    files.and(DragData::own(paths))
}

/// The pictures at the pointer: the icons of the first of them, and how many
/// there are.
pub(crate) fn drag_preview(
    atlas: &Atlas,
    list: ListId,
    keys: &Keys<Name>,
) -> Element<AtlasCommand> {
    let items = keys.iter().filter_map(|key| atlas.listed(list)?.get(key));
    let icons = items.map(|item| kinds::icon(item)).chain(std::iter::repeat("text-x-generic"));
    let icons = icons.take(keys.len().min(SHOWN));
    drag_stack(icons.map(|name| sized(icon::decorative(name), ICON)))
}
