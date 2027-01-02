// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The details at the bottom: of what is chosen, or else of the folder.
//! They are two lines high, and the person can pull them up, which shows
//! more facts.

use dukui::format;
use dukui::icon;
use dukui::prelude::*;
use dukui::{TextStyle, Weight};
use file_kit::branch::Branch;
use file_kit::list::{Count, Item};
use file_kit::network::words as network;
use file_kit::order::Column;
use file_kit::phones;
use file_kit::places::Where;

use super::name_of;
use crate::commands::AtlasCommand;
use crate::listed::ListId;
use crate::look::{Ground, ground, pairs, sized};
use crate::pane::Pane;
use crate::places;
use crate::views::cells;
use crate::window::Atlas;
use crate::words;

/// How high what is in the pane is at the least, in points, and its icon.
const LOW: f64 = 52.0;
const ICON: f64 = 44.0;

/// The details of the pane in use.
pub fn foot(atlas: &Atlas) -> Element<AtlasCommand> {
    let pane = atlas.used();
    let chosen = pane.chosen_items();
    let content = match &chosen[..] {
        [] => of_folder(atlas, pane),
        [item] => of_item(atlas, pane.list(), item),
        several => of_several(pane, several.len()),
    };
    let inside = content.padding(Inset::vertical(6.0).horizontal(14.0));
    ground(Ground::Foot, inside).width(Length::Fill).accessible_name(t!("atlas-details"))
}

/// Facts, each a label and what it says: the `first` always show, and the
/// rest once the pane is higher.
#[derive(Default)]
struct Facts {
    first: Vec<(Text, Text)>,
    more: Vec<(Text, Text)>,
}

/// The name of what the details are of.
fn strong() -> TextStyle {
    TextStyle::body().weight(Weight::Semibold)
}

/// An icon, a name with a line under it, and facts in pairs.
fn put(icon: &str, name: Text, below: Text, facts: Facts) -> Element<AtlasCommand> {
    beside(sized(icon::decorative(icon), ICON), name, below, facts)
}

/// The same beside the picture `icon`.
fn beside(
    icon: Element<AtlasCommand>,
    name: Text,
    below: Text,
    facts: Facts,
) -> Element<AtlasCommand> {
    let title = col![text(name).style(strong()).single_line(), text(below).caption().single_line()];
    let title = title.spacing(Space::Tight).shrink_priority(1);
    let title = row![icon, title].spacing(12.0).align(Align::Center).min_height(LOW);
    let first = facts.first.len();
    let facts = facts.first.into_iter().chain(facts.more).map(|(label, value)| {
        let label = text(t!("atlas-fact", fact = label)).caption().single_line();
        (label.into_element(), text(value).style(TextStyle::caption()).single_line().into_element())
    });
    // Nothing moves as the pane is pulled up: more comes in below.
    row![title.shrink_priority(1), pairs(facts, first, LOW)].spacing(12.0).align(Align::Start)
}

fn of_item(atlas: &Atlas, list: ListId, item: &Item) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    let of_file: &[_] = &[Column::Changed, Column::Made, Column::Size];
    let thrown: &[_] = &[Column::From, Column::Deleted, Column::Size, Column::Goes];
    let (first, more): (_, &[_]) = if item.trashed.is_some() {
        (thrown, &[Column::Changed, Column::Made, Column::Owner])
    } else {
        (of_file, &[Column::Owner, Column::Rights])
    };
    let fact = |&column: &Column| {
        let value = words::cell(item, column, &common, atlas.now)?;
        let label = match column {
            Column::From => t!("atlas-was-in"),
            _ => words::label(column),
        };
        Some((label, value))
    };
    // Of what is as it was, nothing is said that may be meant for now.
    let is_past = atlas
        .listed(list)
        .is_some_and(|list| matches!(list.place(), file_kit::places::Where::Earlier(_)));
    let may = words::may(item).filter(|_| !is_past).map(|may| (t!("atlas-you"), may));
    let on_drive = item.facts.as_ref().filter(|_| item.trashed.is_none()).and_then(|facts| {
        let size = format::file_size(facts.on_drive);
        (facts.on_drive > 0).then(|| (t!("atlas-properties-on-drive"), size))
    });
    let branch = atlas.branch_of(list, item).as_ref().map(branch_fact);
    let facts = Facts {
        first: first.iter().filter_map(fact).chain(may).chain(branch).collect(),
        more: more.iter().filter_map(fact).chain(on_drive).collect(),
    };
    let picture = cells::icon_of(atlas, list, item, ICON);
    let kind = cells::kind_of(atlas, list, item);
    beside(picture, cells::spoken(atlas, list, &item.key), kind, facts)
}

/// The branch that a folder is at, as a fact.
fn branch_fact(branch: &Branch) -> (Text, Text) {
    (t!("atlas-branch"), branch.words())
}

/// How many folders and files `count` has, as facts.
fn counted(count: Count) -> Vec<(Text, Text)> {
    vec![
        (t!("atlas-folders"), t!("atlas-number", count = count.folders)),
        (t!("atlas-files"), t!("atlas-number", count = count.files)),
    ]
}

fn of_several(pane: &Pane, count: usize) -> Element<AtlasCommand> {
    let of = pane.rows().map_or_default(|rows| rows.count_of(pane.chosen().keys().iter()));
    let size = if of.whole {
        t!("atlas-together", size = format::file_size(of.bytes))
    } else {
        t!("atlas-at-least", size = format::file_size(of.bytes))
    };
    let facts = Facts { more: counted(of), ..Facts::default() };
    put("edit-copy", t!("atlas-chosen", count = count), size, facts)
}

fn of_folder(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    let (name, icon) = name_of(pane, common.places(), atlas.now);
    if let Some(drive) = common.drive_chosen(pane) {
        let below = drive.note().unwrap_or_else(|| drive.kind());
        let facts = Facts { first: places::facts(drive), ..Facts::default() };
        return put(drive.icon(), drive.words(), below, facts);
    }
    if let (Where::Computer, Some(phone)) = (pane.place(), common.phone_at(pane)) {
        let icon = common.places().icon(&phone.path);
        let free = common.room_on(&phone.path).map(places::free);
        let (name, kind) = (common.places().words(&phone.path), phones::words::kind(phone));
        let facts = Facts { first: free.into_iter().collect(), ..Facts::default() };
        return put(icon, name, kind, facts);
    }
    if let Some(place) = common.place_chosen(pane) {
        let free = common.room_on(&place.path).map(places::free);
        let address = (t!("atlas-network-address"), Text::data(&place.address.to_string()));
        let facts =
            Facts { first: free.into_iter().chain([address]).collect(), ..Facts::default() };
        let stands = network::stands(place).unwrap_or_else(words::none);
        let (name, icon) = (common.places().words(&place.path), common.places().icon(&place.path));
        return put(icon, name, stands, facts);
    }
    if let Some(computer) = common.computer_chosen(pane) {
        let name = Text::data(&format::file_name(&computer.name));
        return put(network::icon(computer), name, network::offers(computer), Facts::default());
    }
    let Some(rows) = pane.rows() else {
        return put(icon, name, places::line_of(pane.place(), &common), Facts::default());
    };
    if !rows.has_rows() {
        return put(icon, name, words::none(), Facts::default());
    }
    let count = rows.count();
    let below = t!("atlas-line", count = count.folders + count.files);
    let free = rows.room().map(|room| {
        let free = format::file_size(room.free);
        (t!("atlas-free-label"), t!("atlas-free", free = free, all = format::file_size(room.total)))
    });
    let plain = pane
        .path()
        .and_then(|path| common.places().place(path))
        .and_then(file_kit::places::Place::line);
    let branch = match pane.place() {
        Where::Folder(path) => atlas.branch_at(path).as_ref().map(branch_fact),
        _ => None,
    };
    let first = free.into_iter().chain(branch).collect();
    let mut facts = Facts { first, more: counted(count) };
    if rows.hidden_count() > 0 {
        facts.more.push((t!("atlas-hidden"), t!("atlas-number", count = rows.hidden_count())));
    }
    put(icon, name, plain.unwrap_or(below), facts)
}
