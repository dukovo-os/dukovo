// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The details at the bottom: of what is chosen, or else of the folder.

use dukui::icon;
use dukui::prelude::*;
use dukui::{TextStyle, Weight};
use file_kit::list::Item;
use file_kit::names;
use file_kit::order::Column;
use file_kit::phones;
use file_kit::places::Where;

use super::name_of;
use crate::commands::AtlasCommand;
use crate::listed::ListId;
use crate::look::{Ground, Inset, ground, sized};
use crate::pane::Pane;
use crate::places;
use crate::views::cells;
use crate::window::Atlas;
use crate::words;

/// How high the pane is, in points, and its icon.
const HEIGHT: f64 = 64.0;
const ICON: f64 = 44.0;

/// The details of the pane in use.
pub fn foot(atlas: &Atlas) -> Element<AtlasCommand> {
    let pane = atlas.used();
    let chosen = pane.chosen_items();
    let content = match &chosen[..] {
        [] => of_folder(atlas, pane),
        [item] => of_item(atlas, pane.list(), item),
        several => of_several(atlas, pane, several.len()),
    };
    let inside = Inset::of(6.0, 14.0).around(content);
    ground(Ground::Foot, inside)
        .width(Length::Fill)
        .min_height(HEIGHT)
        .accessible_name(t!("atlas-details"))
}

/// The name of what the details are of.
fn strong() -> TextStyle {
    TextStyle::body().weight(Weight::Semibold)
}

/// An icon, a name with a line under it, and facts in pairs.
fn put(icon: &str, name: Text, below: Text, facts: &[(Text, Text)]) -> Element<AtlasCommand> {
    beside(sized(icon::decorative(icon), ICON), name, below, facts)
}

/// The same beside the picture `icon`.
fn beside(
    icon: Element<AtlasCommand>,
    name: Text,
    below: Text,
    facts: &[(Text, Text)],
) -> Element<AtlasCommand> {
    let title = col![text(name).style(strong()).single_line(), text(below).caption().single_line()];
    let pairs = facts.chunks(2).enumerate().map(|(at, pair)| {
        let labels = pair.iter().map(|(label, _)| t!("atlas-fact", fact = label.clone()));
        let labels = labels.map(|label| text(label).caption().single_line());
        let values = pair.iter().map(|(_, value)| text(value.clone()).style(TextStyle::caption()));
        row![keyed(labels), keyed(values)].spacing(Space::Related).key(at)
    });
    let title = title.spacing(Space::Tight).shrink_priority(1);
    row![icon, title, row(pairs).spacing(12.0)].spacing(12.0).align(Align::Center)
}

/// `lines` under each other.
fn keyed(lines: impl Iterator<Item = dukui::Words>) -> Element<AtlasCommand> {
    col(lines.enumerate().map(|(at, line)| line.key(at))).spacing(Space::Tight)
}

fn of_item(atlas: &Atlas, list: ListId, item: &Item) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    let of_file: &[_] = &[Column::Changed, Column::Made, Column::Size];
    let thrown: &[_] = &[Column::From, Column::Deleted, Column::Size, Column::Goes];
    let facts = if item.trashed.is_some() { thrown } else { of_file };
    let facts = facts.iter().filter_map(|&column| {
        let value = words::cell(item, column, &common, atlas.now)?;
        let label = match column {
            Column::From => t!("atlas-was-in"),
            _ => words::label(column),
        };
        Some((label, value))
    });
    let may = words::may(item).map(|may| (t!("atlas-you"), may));
    let picture = cells::icon_of(atlas, list, item, ICON);
    let kind = cells::kind_of(atlas, list, item);
    beside(
        picture,
        cells::spoken(atlas, list, &item.key),
        kind,
        &facts.chain(may).collect::<Vec<_>>(),
    )
}

fn of_several(atlas: &Atlas, pane: &Pane, count: usize) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    let of = pane.rows().map_or_default(|rows| rows.count_of(pane.chosen().keys().iter()));
    let size = if of.whole {
        t!("atlas-together", size = names::size(of.bytes, common.units()))
    } else {
        t!("atlas-at-least", size = names::size(of.bytes, common.units()))
    };
    put("edit-copy", t!("atlas-chosen", count = count), size, &[])
}

fn of_folder(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    let (name, icon) = name_of(pane, common.places());
    if let Some(drive) = common.drive_chosen(pane) {
        let below = drive.note().unwrap_or_else(|| drive.kind());
        return put(drive.icon(), drive.words(), below, &places::facts(drive, &common));
    }
    if let (Where::Computer, Some(phone)) = (pane.place(), common.phone_at(pane)) {
        let icon = common.places().icon(&phone.path);
        let free = common.room_on_phone(&phone.path).map(|room| places::free(room, &common));
        let (name, kind) = (common.places().words(&phone.path), phones::words::kind(phone));
        return put(icon, name, kind, free.as_slice());
    }
    let Some(rows) = pane.rows() else {
        return put(icon, name, places::computer_line(&common), &[]);
    };
    if !rows.phase().has_rows() {
        return put(icon, name, words::none(), &[]);
    }
    let count = rows.count();
    let below = t!("atlas-line", count = count.folders + count.files);
    let free = rows.room().map(|room| {
        let free = names::size(room.free, common.units());
        (
            t!("atlas-free-label"),
            t!("atlas-free", free = free, all = names::size(room.total, common.units())),
        )
    });
    let plain = pane
        .path()
        .and_then(|path| common.places().place(path))
        .and_then(file_kit::places::Place::line);
    put(icon, name, plain.unwrap_or(below), free.as_slice())
}
