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
use crate::look::sized;
use crate::pane::PaneId;
use crate::window::Atlas;

/// How many files a drag shows at the pointer.
const SHOWN: usize = 3;
/// How large, in points.
const ICON: f64 = 32.0;

/// `element`, which takes files for the place `to` and opens it when they
/// are held over it.
pub(super) fn onto(element: Element<AtlasCommand>, to: &Where) -> Element<AtlasCommand> {
    let (drop, takes, words) = (to.clone(), to.clone(), to.clone());
    element
        .drop(&[DataKind::Files], move |data| AtlasCommand::Dropped(drop.clone(), data))
        .accepts(move |atlas: &Atlas, offer: &DropOffer| atlas.takes(&takes, offer))
        .drop_words(move |atlas: &Atlas, offer: &DropOffer| {
            atlas.drop_words(&words, offer).unwrap_or_else(crate::words::none)
        })
}

/// What a drag of `keys` from the pane `id` carries. It notes them for the
/// places it comes over.
pub(crate) fn carried(atlas: &Atlas, id: PaneId, keys: &Keys<Name>) -> DragData {
    let common = atlas.common.get();
    let Some(pane) = atlas.pane(id) else { return DragData::files(Vec::<FileRef>::new()) };
    let folder = pane.path().unwrap_or("/");
    let paths = keys.iter().filter_map(|key| Some(pane.get(key)?.path(folder)));
    let paths: Vec<String> = paths.collect();
    let may_leave = pane.rows().is_none_or(|rows| rows.may().change);
    common.drags(Dragged::new(paths.clone(), may_leave, common.places()));
    DragData::files(paths.iter().map(FileRef::at)).and(DragData::own(paths))
}

/// The pictures at the pointer: the icons of the first of them, and how many
/// there are.
pub(crate) fn drag_preview(atlas: &Atlas, id: PaneId, keys: &Keys<Name>) -> Element<AtlasCommand> {
    let items = keys.iter().filter_map(|key| atlas.pane(id)?.get(key));
    let icons = items.map(|item| kinds::icon(item)).chain(std::iter::repeat("text-x-generic"));
    let icons = icons.take(keys.len().min(SHOWN));
    drag_stack(icons.map(|name| sized(icon::decorative(name), ICON)))
}
