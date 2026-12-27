// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is written of a file in a column, beside its icon and in the
//! details at the bottom.

use dukui::format::{self, DateStyle};
use dukui::prelude::*;
use dukui::time::Date;
use file_kit::list::{Facts, Item, There, What};
use file_kit::names;
use file_kit::order::Column;
use file_kit::places::Where;
use file_types::marks::Origin;
use file_work::names::stem_and_ending;
use file_work::plan::Moment;
use file_work::split;

use crate::common::Common;

/// No words, where a file has nothing to say.
#[must_use]
pub fn none() -> Text {
    Text::verbatim("")
}

/// The header of `column`.
#[must_use]
pub fn label(column: Column) -> Text {
    column.words()
}

/// What `column` says of `item`: none while it is not known, and where there
/// is nothing to say.
#[must_use]
pub fn cell(item: &Item, column: Column, common: &Common, now: DateTime) -> Option<Text> {
    let facts = item.facts.as_ref();
    let day = |moment: Moment| names::when(names::instant(moment), now);
    let trashed = item.trashed.as_deref();
    match column {
        Column::Name => Some(Text::data(&names::shown(&item.name))),
        Column::Changed => facts.map(|facts| day(facts.modified)),
        Column::Made => facts?.made.map(day),
        Column::Kind => Some(kind(item, common)),
        Column::Size => size(item, common),
        Column::Owner => facts.map(|facts| Text::data(&facts.owner_name)),
        Column::Rights => facts.map(|facts| Text::data(&rights(facts))),
        Column::Ending => ending(item),
        Column::Deleted => trashed?.deleted.map(day),
        Column::Opened => item.opened.as_deref().copied().map(day),
        Column::From => trashed?.from.as_deref().map(|from| before(from, common)),
        Column::Goes => trashed?.goes.map(|goes| {
            let at = names::instant(goes);
            names::coming(at.date(), now.date())
        }),
        Column::Folder => item.is_gathered().then(|| before(&item.key, common)),
        // Nothing but the order says it.
        Column::Best => None,
    }
}

/// What the person may do with `item`, once that is known.
#[must_use]
pub fn may(item: &Item) -> Option<Text> {
    let may = item.access()?.may;
    Some(match (may.open, may.change) {
        (false, _) => t!("atlas-you-closed"),
        (true, false) => t!("atlas-you-read"),
        (true, true) => t!("atlas-you-change"),
    })
}

/// The kind of `item`, and of a link where it leads.
#[must_use]
pub fn kind(item: &Item, common: &Common) -> Text {
    let leads = item.facts.as_ref().and_then(|facts| facts.leads.as_ref());
    match leads {
        Some(leads) if leads.there == There::Nothing => {
            t!("atlas-kind-link-gone", to = names::shown(&leads.to).into_owned())
        }
        Some(leads) => {
            let to = if leads.to.starts_with('/') {
                common.places().words(&leads.to)
            } else {
                Text::data(&names::shown(&leads.to))
            };
            t!("atlas-kind-link", to = to)
        }
        None => item.kind.words(),
    }
}

/// A day by its date, also when it is today or yesterday: within a sentence
/// those words would not read right.
#[must_use]
pub fn plain_day(day: Date, today: Date) -> Text {
    if day.year() == today.year() {
        format::long_month_day(day)
    } else {
        format::date(day, DateStyle::Long)
    }
}

/// Where a file marked with `origin` came from and when, as the end of a
/// sentence or by itself: "example.org on December 12".
#[must_use]
pub fn came_from(origin: &Origin, since: DateTime, now: DateTime, common: &Common) -> Text {
    let day = plain_day(since.date(), now.date());
    match origin {
        Origin { host: Some(host), .. } => t!("atlas-came-host", host = &**host, day = day),
        Origin { app: Some(app), .. } => {
            let name = common.apps().by_id(app).map_or(&**app, |app| &app.name);
            t!("atlas-came-app", app = name, day = day)
        }
        _ => t!("atlas-came-network", day = day),
    }
}

/// The size of `item`; of a folder what was counted so far.
fn size(item: &Item, common: &Common) -> Option<Text> {
    let bytes = item.size()?;
    let said = names::size(bytes, common.units());
    let is_whole = item.inside.as_ref().is_none_or(|inside| inside.whole);
    Some(if is_whole { said } else { t!("atlas-size-so-far", size = said) })
}

fn ending(item: &Item) -> Option<Text> {
    let (_, ending) = stem_and_ending(&item.name);
    let ending = ending.trim_start_matches('.');
    (item.what == What::File && !ending.is_empty()).then(|| Text::data(&names::shown(ending)))
}

/// The folder that something in the Trash was in, with those it is in from
/// the home or the drive on: "Pictures › Walks".
fn before(from: &str, common: &Common) -> Text {
    let Some((above, _)) = split(from) else { return none() };
    let steps = common.places().steps(above);
    let words = steps.into_iter().filter_map(|step| match step.to {
        // The home goes without saying, but for what was right in it.
        Where::Folder(path) if path != common.places().home() || path == above => Some(step.words),
        _ => None,
    });
    words.reduce(|above, name| t!("atlas-within", above = above, name = name)).unwrap_or_else(none)
}

/// `rwxr-xr-x`, as `ls -l` writes the rights.
#[must_use]
pub fn rights(facts: &Facts) -> String {
    let mode = facts.mode;
    let bit = |at: u32, letter: char| if mode >> at & 1 == 1 { letter } else { '-' };
    // The third letter of each three also says set-user-ID, set-group-ID and
    // the sticky bit.
    let run = |at: u32, special: u32, letter: char| match (mode >> at & 1, mode >> special & 1) {
        (1, 1) => letter,
        (0, 1) => letter.to_ascii_uppercase(),
        (1, _) => 'x',
        _ => '-',
    };
    [
        bit(8, 'r'),
        bit(7, 'w'),
        run(6, 11, 's'),
        bit(5, 'r'),
        bit(4, 'w'),
        run(3, 10, 's'),
        bit(2, 'r'),
        bit(1, 'w'),
        run(0, 9, 't'),
    ]
    .into_iter()
    .collect()
}

#[cfg(test)]
mod tests {
    use super::before;
    use crate::scratch::{Scratch, said};

    #[test]
    fn the_trash_says_which_folders_a_thing_was_in() {
        let home = Scratch::new();
        let common = home.common();
        let was_in = |path: &str| said(&before(path, &common));
        assert_eq!(was_in(&home.path("pictures/Walks/duke.jpg")), "Pictures › Walks");
        assert_eq!(was_in("/volumes/SANDISK/Camera/lake.jpg"), "SANDISK › Camera");
        assert_eq!(was_in(&home.path("list.txt")), said(&common.places().words(&home.path(""))));
        assert_eq!(was_in("no path"), "");
    }
}
