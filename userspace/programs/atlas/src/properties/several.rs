// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The General page of several files and folders: how many of which sorts,
//! their sums, what they share, and "Mixed" where they differ.

use dukui::icon;
use dukui::prelude::*;
use file_kit::kinds::Class;
use file_kit::list::Inside;
use file_kit::names;
use file_work::plan::May;

use super::facts::Thing;
use super::parts::{Row, fact, facts};
use super::{Properties, PropertiesCommand, general::ICON};
use crate::look::sized;
use crate::words::plain_day;

impl Properties {
    /// The General page of several files and folders.
    pub(super) fn several_page(&self) -> Element<PropertiesCommand> {
        let Some(read) = &self.read else { return Element::empty() };
        let things = &read.things;
        let icon = sized(icon::decorative("edit-copy"), ICON);
        let sorts = text(sorts(things)).width(Length::Fill);
        let head = row![icon, sorts].spacing(13.0).align(Align::Center);
        let mut rows = vec![Row::Line];
        rows.extend(self.places_and_sizes(things));
        rows.push(Row::Line);
        rows.push(fact(t!("atlas-properties-changed"), self.changed_between(things)));
        rows.push(Row::Line);
        rows.extend(self.who_may(things));
        let note = text(t!("atlas-properties-goes-to-all", count = things.len())).caption();
        rows.push(Row::Across(note.into_element()));
        col![head, facts(rows)].spacing(7.0)
    }

    /// The folder they are in, and how large they are together.
    fn places_and_sizes(&self, things: &[Thing]) -> Vec<Row> {
        let mut rows = Vec::new();
        if let Some(folder) = things.first().and_then(Thing::folder) {
            rows.push(Row::Fact(t!("atlas-properties-in"), self.steps(folder, None)));
        }
        let units = self.common.get().units();
        if things.iter().any(|thing| thing.seen.folder) {
            let size = self.inside.map_or_else(|| t!("atlas-dash"), |inside| self.sizes_in(inside));
            rows.push(fact(t!("atlas-properties-size"), size));
        } else {
            let bytes = things.iter().map(Thing::size).sum();
            rows.push(fact(t!("atlas-properties-size"), names::size(bytes, units)));
            let on_drive = things.iter().map(|thing| thing.on_drive).sum();
            rows.push(fact(t!("atlas-properties-on-drive"), names::size(on_drive, units)));
        }
        rows
    }

    /// "48 MB in 214 files", with dots while the count goes on.
    pub(super) fn sizes_in(&self, inside: Inside) -> Text {
        let size = names::size(inside.bytes, self.common.get().units());
        let files = inside.files;
        match (inside.whole, inside.closed) {
            (false, _) => t!("atlas-properties-counting-in", size = size, count = files),
            (true, 0) => t!("atlas-properties-in-files", size = size, count = files),
            (true, _) => t!("atlas-properties-at-least-in", size = size, count = files),
        }
    }

    /// "May 2 to May 9, 2026".
    fn changed_between(&self, things: &[Thing]) -> Text {
        let days = || things.iter().map(|thing| thing.changed.date());
        let today = self.now.date();
        match (days().min(), days().max()) {
            (Some(first), Some(last)) if first != last => {
                let (first, last) = (plain_day(first, today), plain_day(last, today));
                t!("atlas-properties-between", first = first, last = last)
            }
            (Some(day), _) => names::day(day, today),
            _ => t!("atlas-dash"),
        }
    }

    /// What the person and everyone else may do with all of them.
    fn who_may(&self, things: &[Thing]) -> [Row; 2] {
        let groups = self.my_groups();
        let same = |may: &dyn Fn(&Thing) -> May| {
            let mut all = things.iter().map(may);
            let first = all.next()?;
            all.all(|other| other == first).then_some(first)
        };
        let words = |may: Option<May>| match may {
            Some(May::Change) => t!("atlas-properties-may-all", may = "change"),
            Some(May::Read) => t!("atlas-properties-may-all", may = "look"),
            Some(May::Pass) => t!("atlas-properties-may-all", may = "pass"),
            Some(May::Nothing) => t!("atlas-properties-may-all", may = "nothing"),
            None => t!("atlas-properties-mixed"),
        };
        let you = same(&|thing| thing.rights.may(self.me, &groups));
        // Somebody who has no account and is in no group.
        let others = same(&|thing| thing.rights.may(u32::MAX, &[]));
        [
            fact(t!("atlas-properties-you"), words(you)),
            fact(t!("atlas-properties-others"), words(others)),
        ]
    }
}

/// "8 pictures, 3 documents, 1 folder".
fn sorts(things: &[Thing]) -> Text {
    /// Which classes a sort takes, and its words for so many.
    type Sort = (fn(Class) -> bool, fn(usize) -> Text);
    let sorts: [Sort; 5] = [
        (|class| class == Class::Picture, |count| t!("atlas-properties-pictures", count = count)),
        (
            |class| matches!(class, Class::Text | Class::Document),
            |count| t!("atlas-properties-documents", count = count),
        ),
        (|class| class == Class::Song, |count| t!("atlas-properties-songs", count = count)),
        (|class| class == Class::Video, |count| t!("atlas-properties-videos", count = count)),
        (|class| class == Class::Folder, |count| t!("atlas-properties-folders", count = count)),
    ];
    let mut told = 0;
    let mut said = Vec::new();
    for (is, words) in sorts {
        let count = things.iter().filter(|thing| is(thing.kind.class())).count();
        told += count;
        said.extend((count > 0).then(|| words(count)));
    }
    let other = things.len() - told;
    said.extend((other > 0).then(|| t!("atlas-properties-other-files", count = other)));
    let mut said = said.into_iter();
    let first = said.next().unwrap_or_else(|| t!("atlas-dash"));
    said.fold(first, |all, next| t!("atlas-properties-list", all = all, next = next))
}
