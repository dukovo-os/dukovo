// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The place Network: a card for each place on another computer, and under
//! them an icon for each computer that says that it shares files.
//!
//! The key of a place is its path, and that of a computer the name by which
//! it is reached, which has no slash.

use dukui::format;
use dukui::prelude::*;
use dukui::{GridColumns, Keys, Selecting, TextAlign, status_page};
use file_kit::menus::{Does, Line};
use file_kit::names::Name;
use file_kit::network::words::{self, stands};
use file_kit::places::{self, NETWORK};
use file_work::network::{Computer, Place, State};

use crate::commands::{AtlasCommand, OnList, Said};
use crate::common::Common;
use crate::connecting::OnConnecting;
use crate::look::used;
use crate::pane::{Pane, PaneId};
use crate::places::{BAR, CARD, GAP, drawn, link, pictured};
use crate::views::cells::heading;
use crate::window::Atlas;

/// How wide the icon of a computer with its name is, in points.
const COMPUTER: f64 = 108.0;

/// How much of its strength the icon of a place has that is not reached. The
/// words keep theirs, since they say what can be done.
const AWAY: f64 = 0.6;

/// The groups of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Group {
    /// Shown while there is one.
    Places,
    /// The same.
    Computers,
}

/// The places on other computers, and the computers that share files.
pub fn page(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    if let Some(instead) = instead(atlas, pane) {
        return instead;
    }
    let (id, list) = (pane.id(), pane.list());
    let says = move |said| AtlasCommand::List(list, said);
    let one_press = atlas.common.get().one_press();
    let cards = grid_list(
        move |atlas: &Atlas| atlas.network_keys(id),
        move |atlas: &Atlas, key: &Name| {
            let common = atlas.common.get();
            let chosen = atlas.pane(id).is_some_and(|pane| pane.chosen().contains(key));
            match (common.others().place(key), common.others().computer(key)) {
                (Some(place), _) => of_place(atlas, &common, place, chosen),
                (None, Some(computer)) => of_computer(computer),
                (None, None) => Element::empty(),
            }
        },
    );
    let cards = cards
        .columns(GridColumns::Fill(CARD))
        .gap(GAP)
        .single()
        .selection(pane.chosen(), move |change| says(OnList::Select(change)))
        .selecting(Selecting::new().by_frame().one_press(one_press))
        .on_activate(move |key| says(OnList::Open(key)))
        .on_middle_press(move |key| Some(says(OnList::OpenBehind(key))))
        .row_name(|atlas: &Atlas, key: &Name| {
            let common = atlas.common.get();
            if let Some(computer) = common.others().computer(key) {
                return name(computer);
            }
            let place = common.places().words(key);
            let away = |place: &&Place| place.state != State::Connected;
            match common.others().place(key).filter(away).and_then(stands) {
                Some(stands) => t!("atlas-network-stands", place = place, stands = stands),
                None => place,
            }
        })
        .inset(12.0)
        .sections(
            move |atlas: &Atlas| atlas.network_groups(id),
            |_: &Atlas, group| match group {
                Group::Places => heading(t!("atlas-network-places")),
                Group::Computers => heading(t!("atlas-network-computers")),
            },
        )
        .section_columns(|group| match group {
            Group::Places => GridColumns::Fill(CARD),
            Group::Computers => GridColumns::Spread(COMPUTER),
        })
        .collapsible();
    let cards = cards.empty_menu(move |atlas: &Atlas| atlas.folder_menu(list));
    let cards = cards.id(list).context_menu(Atlas::network_menu);
    let cards = cards.accessible_name(t!("atlas-network-cards"));
    if id == atlas.used().id() && atlas.begins_in_files() { cards.initial_focus() } else { cards }
}

/// What shows in place of the cards where there is none.
fn instead(atlas: &Atlas, pane: &Pane) -> Option<Element<AtlasCommand>> {
    let common = atlas.common.get();
    let (icon, others) = ("network-workgroup", common.others());
    let page = if !common.may_connect() {
        status_page(icon, t!("atlas-network-off")).description(t!("atlas-network-off-how"))
    } else if !pane.sifted().is_empty() {
        let nothing = atlas.network_shown(pane.id()).iter().all(Vec::is_empty);
        nothing.then(|| status_page("edit-find", t!("atlas-search-nothing")))?
    } else if !others.places().is_empty() {
        return None;
    } else if !dukui::system::network().online() {
        status_page(icon, t!("atlas-network-offline")).description(t!("atlas-network-offline-how"))
    } else {
        // While they are looked for a word would only flash by.
        let found = others.computers().is_none_or(|found| !found.is_empty());
        let nothing = (!found).then(|| {
            let connect = atlas.around(&common, pane, &[], &[]).line(Does::Connect);
            let connect = Line { words: t!("atlas-network-connect"), ..connect };
            status_page(icon, t!("atlas-network-nothing"))
                .description(t!("atlas-network-nothing-how"))
                .command(AtlasCommand::line(&connect, &pane.about()))
        });
        nothing?
    };
    Some(page.into_element())
}

impl Atlas {
    /// The keys of the places and of the computers whose names hold what is
    /// typed in the field for a search of the pane `id`.
    fn network_shown(&self, id: PaneId) -> [Vec<Name>; 2] {
        let common = self.common.get();
        let language = common.language();
        let typed = self.pane(id).map_or_default(|pane| language.fold(pane.sifted().trim()));
        let fits = |name: &str| language.fold(name).contains(&typed);
        let others = common.others();
        let places = others.places().iter().filter(|place| {
            place.name.as_deref().is_some_and(fits) || fits(&place.path[NETWORK.len()..])
        });
        let computers = others.computers().unwrap_or_default().iter();
        let computers = computers.filter(|its| fits(&its.name) || fits(&its.host));
        [
            places.map(|place| Name::from(&*place.path)).collect(),
            computers.map(|computer| Name::from(&*computer.host)).collect(),
        ]
    }

    fn network_keys(&self, id: PaneId) -> Keys<Name> {
        self.network_shown(id).into_iter().flatten().collect()
    }

    /// The groups, with how many each has.
    fn network_groups(&self, id: PaneId) -> Vec<(Group, usize)> {
        let groups = [Group::Places, Group::Computers].into_iter().zip(self.network_shown(id));
        let groups = groups.map(|(group, keys)| (group, keys.len()));
        groups.filter(|(_, count)| *count > 0).collect()
    }

    /// The menu of the place or the computer that is chosen, or that of the
    /// window.
    fn network_menu(&self) -> ContextMenu<AtlasCommand> {
        let common = self.common.get();
        let around = self.around(&common, self.used(), &[], &[]);
        self.context(&common, around.menu(), &self.used().about())
    }
}

/// The card of `place`: its name, the room there, and how it stands.
fn of_place(atlas: &Atlas, common: &Common, place: &Place, chosen: bool) -> Element<AtlasCommand> {
    let room = common.others().room(&place.path);
    let line = match (stands(place), room) {
        (Some(protocol), Some(room)) => {
            let room = room.words();
            Some(t!("atlas-network-room", room = room, protocol = protocol))
        }
        (says, room) => says.or_else(|| Some(room?.words())),
    };
    let next = match place.state {
        State::Unreachable => Some(OnConnecting::TryAgain),
        State::AsksWho => Some(OnConnecting::SignIn),
        State::Waiting | State::Connected => None,
    };
    let next = next.and_then(|said| said.words()).map(|words| {
        let to = file_kit::places::Where::Folder(place.path.clone());
        let go = AtlasCommand::Pane(atlas.used().id(), Said::Go(to));
        link(AtlasCommand::choice(words, None, go))
    });
    let below = [
        room.map(|room| used(room, room.is_nearly_full()).height(Length::Fixed(BAR))),
        line.map(|line| text(line).caption().into_element()),
        next,
    ];
    let icon = pictured(places::SERVER);
    let icon = if place.state == State::Unreachable { icon.opacity(AWAY) } else { icon };
    drawn(chosen, icon, common.places().words(&place.path), None, below)
}

/// A computer, as an icon over its name and what it offers. It has no card,
/// since nothing of it is here until it is opened.
fn of_computer(computer: &Computer) -> Element<AtlasCommand> {
    let name = text(name(computer)).max_lines(2).text_align(TextAlign::Center);
    let offers = text(words::offers(computer)).caption().max_lines(2);
    let lines = col![name, offers.text_align(TextAlign::Center)].align(Align::Center);
    let cell = col![pictured(words::icon(computer)), lines.spacing(Space::Tight)];
    cell.spacing(Space::Tight).align(Align::Center).padding(Inset::vertical(9.0).horizontal(4.0))
}

fn name(computer: &Computer) -> Text {
    Text::data(&format::file_name(&computer.name))
}

/// "4 computers found, 2 places kept".
#[must_use]
pub fn line(common: &Common) -> Text {
    let places = common.others().places().iter().filter(|place| place.is_kept).count();
    match common.others().computers() {
        Some(found) => t!("atlas-network-line", computers = found.len(), places = places),
        None => t!("atlas-network-looks", places = places),
    }
}
