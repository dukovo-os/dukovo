// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The field for what to look for, the buttons that say more of it, and
//! what there is to say of what was found.

use dukui::menu;
use dukui::prelude::*;
use dukui::style::Token;
use file_kit::order::Group;
use file_kit::places::Where;
use file_kit::search::{KINDS, SIZES, Search, Within, class_words, kind_words, size_words};
use file_kit::search::{changes, when_words};

use super::name_of;
use crate::commands::{AtlasCommand, MenuOf};
use crate::look::{Face, Ground, Sign, ground, press, sign};
use crate::pane::Pane;
use crate::searching::{LeftOut, OnSearch, SearchField, says};
use crate::window::Atlas;

/// How wide the field is, in points.
const WIDTH: f64 = 189.0;
/// The signs on a button.
const SIGN: f64 = 8.0;

/// The field for what `pane` looks for.
pub fn field(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    let id = pane.id();
    let common = atlas.common.get();
    let hint = match pane.place() {
        Where::Trash => t!("atlas-search-hint-trash"),
        Where::Computer => t!("atlas-search-hint-everywhere"),
        Where::Earlier(_) => t!("atlas-search-hint-earlier"),
        Where::Photos(phone) => t!("atlas-search-hint", place = common.places().words(phone)),
        _ => t!("atlas-search-hint", place = name_of(pane, common.places(), atlas.now).0),
    };
    let typed = pane.search().map_or(pane.sifted(), |search| &search.typed);
    search_field(typed, move |text| says(id, OnSearch::Typed(text)))
        .placeholder(hint)
        .caret_at_end()
        .suggestions(|atlas: &Atlas, typed: &str| {
            let common = atlas.common.get();
            let found = common.searches_like(typed);
            found.map(|search| dukui::Suggestion::new(search).icon("edit-find")).collect()
        })
        .on_submit(says(id, OnSearch::Enter))
        .on_cancel(says(id, OnSearch::Leave))
        .own_focus_ring()
        .id(SearchField)
        .accessible_name(t!("atlas-search-field"))
        .width(Length::Fixed(WIDTH))
}

/// The buttons that say where `pane` looks for `search`, and for what.
pub fn chips(atlas: &Atlas, pane: &Pane, search: &Search) -> Element<AtlasCommand> {
    let id = pane.id();
    let today = atlas.now.date();
    let units = atlas.common.get().units();
    let within = [Within::Folder, Within::Home, Within::Everywhere].map(|within| {
        let on = search.within == within;
        chip(on, within.words(), says(id, OnSearch::Within(within)))
    });
    let question = search.question();
    let kinds = KINDS.map(|kind| (class_words(kind), OnSearch::Kind(Some(kind))));
    let kind = Choices {
        words: t!("atlas-search-kind"),
        chosen: kind_words(&question),
        takes_off: OnSearch::Kind(None),
        menu: MenuOf::Kinds(id),
        offers: kinds.into(),
    };
    let days = changes(today).map(|when| (when_words(when, today), OnSearch::Changed(Some(when))));
    let changed = Choices {
        words: t!("atlas-search-changed"),
        chosen: question.changed.map(|when| when_words(when, today)),
        takes_off: OnSearch::Changed(None),
        menu: MenuOf::Days(id),
        offers: days.into(),
    };
    let sizes = SIZES.map(|size| (Group::Size(size).words(), OnSearch::Size(Some(size))));
    let size = Choices {
        words: t!("atlas-search-size"),
        chosen: question.size.map(|sizes| size_words(sizes, units)),
        takes_off: OnSearch::Size(None),
        menu: MenuOf::Sizes(id),
        offers: sizes.into(),
    };
    let inside =
        chip(search.inside, t!("atlas-search-inside"), says(id, OnSearch::Inside(!search.inside)));
    // Each group goes on in a new line of its own in a large text.
    let group = |chips: Element<AtlasCommand>| chips.spacing(6.0).line_spacing(6.0);
    let within = group(dukui::layout::wrap(within));
    let of_files =
        group(wrap![choices(pane, kind), choices(pane, changed), choices(pane, size), inside]);
    let all = wrap![within, of_files].spacing(18.0).line_spacing(6.0);
    let is_kept = atlas.common.get().kept_search(search).is_some();
    let keep = (!is_kept && !question.is_empty() && atlas.chooser.is_none())
        .then(|| link(t!("atlas-search-keep"), says(id, OnSearch::Keep)));
    let line = row![all.width(Length::Fill).shrink_priority(1), keep];
    let line = line.spacing(Space::Related).align(Align::Center);
    ground(Ground::Head, line.padding(Inset::vertical(7.0).horizontal(14.0)))
}

/// A button that is `on` or not.
fn chip(on: bool, words: Text, command: AtlasCommand) -> Element<AtlasCommand> {
    press(Face::Chip { on }, words.clone(), command)
        .holds(text(words).single_line().padding(Inset::vertical(2.0).horizontal(9.0)))
}

/// A button that offers one of several, and has the one that is chosen on
/// it, which a press takes off again.
struct Choices {
    words: Text,
    chosen: Option<Text>,
    takes_off: OnSearch,
    menu: MenuOf,
    offers: Vec<(Text, OnSearch)>,
}

fn choices(pane: &Pane, choices: Choices) -> Element<AtlasCommand> {
    let id = pane.id();
    let Choices { words, chosen, takes_off, menu, offers } = choices;
    let laid = |words: Text, sign| {
        let line = row![text(words).single_line(), sign].spacing(5.0).align(Align::Center);
        line.padding(Inset::vertical(2.0).horizontal(9.0))
    };
    if let Some(chosen) = chosen {
        return press(Face::Chip { on: true }, chosen.clone(), says(id, takes_off))
            .holds(laid(chosen, sign(Sign::Cross, SIGN, Token::Text)));
    }
    let lines = menu::Menu::untitled(|entries| {
        for (words, said) in offers {
            entries.push(item(AtlasCommand::choice(words, "edit-find", says(id, said))));
        }
    });
    press(Face::Chip { on: false }, words.clone(), AtlasCommand::Opens(menu))
        .opens(false)
        .holds(laid(words, sign(Sign::Below, SIGN, Token::Text)))
        .id(menu)
        .context_menu(lines)
}

/// Words that do `command` when they are pressed.
fn link(words: Text, command: AtlasCommand) -> Element<AtlasCommand> {
    press(Face::Step, words.clone(), command)
        .holds(text(words).link().single_line().padding(Inset::vertical(1.0).horizontal(3.0)))
}

/// How far the search of `pane` is, what it could not know, and what it
/// leaves out.
pub fn foot(atlas: &Atlas, pane: &Pane, search: &Search) -> Element<AtlasCommand> {
    let id = pane.id();
    let common = atlas.common.get();
    let Some(rows) = pane.rows().filter(|_| !search.is_empty()) else { return Element::empty() };
    let progress = rows.progress();
    let far = progress.words(rows.keys().len(), |path| common.places().words(path));
    let muted = |words: Text| text(words).caption();
    let more = if progress.is_done {
        let left_out = LeftOut::of(search, &common);
        let there = (!left_out.is_nothing())
            .then(|| link(t!("atlas-search-there-too"), says(id, OnSearch::ThereToo)));
        let read = progress
            .may_read(search)
            .then(|| link(t!("atlas-search-read"), says(id, OnSearch::Read)));
        row![
            progress.note(search).map(muted),
            left_out_words(atlas, &left_out).map(muted),
            there,
            read
        ]
    } else {
        row![link(t!("atlas-search-stop"), says(id, OnSearch::Stop))]
    };
    let line = wrap![text(far), more.spacing(Space::Related)].spacing(12.0);
    ground(Ground::Foot, line.padding(Inset::vertical(7.0).horizontal(14.0))).width(Length::Fill)
}

/// "Left out: hidden files, SANDISK."
fn left_out_words(atlas: &Atlas, left_out: &LeftOut) -> Option<Text> {
    let common = atlas.common.get();
    let drives = left_out.drives.iter().filter_map(|device| Some(common.drive(device)?.words()));
    let hidden = left_out.hidden.then(|| t!("atlas-search-hidden"));
    let these = hidden.into_iter().chain(drives);
    let these = these.reduce(|these, next| t!("atlas-search-left-and", these = these, next = next));
    these.map(|these| t!("atlas-search-left-out", these = these))
}
