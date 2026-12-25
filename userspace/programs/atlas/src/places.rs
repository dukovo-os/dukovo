// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The places that are no folders: This computer with a card for each
//! drive, and what the Trash says of itself over its rows.

use dukui::prelude::*;
use dukui::style::Token;
use dukui::{GridColumns, Keys, Selecting, TextStyle, Weight, icon};
use file_kit::drives::Drive;
use file_kit::menus::{Around, Does};
use file_kit::names::{self, Name, Units};
use file_kit::places;

use crate::commands::{About, AtlasCommand, OnList};
use crate::common::Common;
use crate::look::{Face, Ground, Inset, Sign, ground, press, room, sign, sized, toned};
use crate::menu::context;
use crate::pane::{Pane, PaneId};
use crate::views::cells::heading;
use crate::window::Atlas;
use crate::words;

/// How wide a card is at the least, in points, its icon, and the bar.
const CARD: f64 = 216.0;
const ICON: f64 = 44.0;
const BAR: f64 = 10.0;
/// The room between two cards.
const GAP: f64 = 8.0;

/// The drives of this computer.
pub fn computer(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    let (id, list) = (pane.id(), pane.list());
    let says = move |said| AtlasCommand::List(list, said);
    let one_press = atlas.common.get().files().one_press;
    let cards = grid_list(Atlas::drives, move |atlas: &Atlas, key: &Name| card(atlas, id, key))
        .columns(GridColumns::Fill(CARD))
        .gap(GAP)
        .single()
        .selection(pane.chosen(), move |change| says(OnList::Select(change)))
        // A press beside the cards chooses none, as in a folder.
        .selecting(Selecting::new().by_frame().one_press(one_press))
        .on_activate(move |key| says(OnList::Open(key)))
        .on_middle_press(move |key| Some(says(OnList::OpenBehind(key))))
        .row_name(|atlas: &Atlas, key: &Name| {
            atlas.common.get().drive(key).map_or_else(words::none, Drive::words)
        })
        .inset(12.0)
        .sections(
            |atlas: &Atlas| vec![((), atlas.drives().len())],
            |_: &Atlas, ()| heading(t!("atlas-drives")),
        )
        .collapsible();
    let cards = cards.id(list).context_menu(Atlas::computer_menu);
    let cards = cards.accessible_name(places::computer());
    if id == atlas.used().id() { cards.initial_focus() } else { cards }
}

impl Atlas {
    /// The devices of the drives, which are the keys of their cards.
    fn drives(&self) -> Keys<Name> {
        let common = self.common.get();
        common.drives().all().iter().map(|drive| Name::from(&*drive.said.device)).collect()
    }

    /// The menu of the drive that is chosen, or that of the window.
    fn computer_menu(&self) -> ContextMenu<AtlasCommand> {
        let common = self.common.get();
        let around = self.around(&common, self.used(), &[], &[]);
        let menu = if around.drive.is_some() { around.drive() } else { around.empty_part() };
        context(&common, menu, &About::Chosen)
    }
}

/// The card of the drive `key`: its name, its room, and what can be done
/// with it where it is.
fn card(atlas: &Atlas, id: PaneId, key: &Name) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    let Some(drive) = common.drive(key) else { return Element::empty() };
    let chosen = atlas.pane(id).is_some_and(|pane| pane.chosen().contains(key));
    let around = Around { drive: Some(drive), ..atlas.around(&common, atlas.used(), &[], &[]) };
    let does = |does| AtlasCommand::line(&around.line(does), &About::Drive(key.to_string()));
    let leaves = common.on_its_way(drive);
    let eject = (drive.can_be_ejected() && leaves.is_none()).then(|| {
        let picture = Inset::of(2.0, 2.0).around(sign(Sign::Eject, 11.0, Token::Muted));
        pressed(Face::Sign, does(Does::Eject)).holds(picture)
    });
    let name = text(drive.words()).style(TextStyle::body().weight(Weight::Semibold));
    let name = name.single_line().width(Length::Fill);
    let link = |command: AtlasCommand| {
        let words = command.message().unwrap_or_else(words::none);
        row![pressed(Face::Step, command).holds(text(words).link())]
    };
    let next = if leaves.is_some() {
        None
    } else if drive.is_locked() {
        Some(link(does(Does::Unlock)))
    } else {
        drive.is_nearly_full().then(|| link(does(Does::WhatUsesSpace)))
    };
    let below = col![
        row![name, eject].spacing(Space::Tight).align(Align::Center),
        room(drive).map(|bar| bar.height(Length::Fixed(BAR))),
        leaves
            .map_or_else(|| line(drive, common.units()), |why| text(why).caption().into_element()),
        next,
    ];
    let below = below.spacing(Space::Tight).width(Length::Fill);
    let card =
        row![sized(icon::decorative(drive.icon()), ICON), below].spacing(11.0).align(Align::Center);
    // As high as the highest beside it.
    ground(Ground::Card { chosen }, Inset::of(9.0, 11.0).around(card)).height(Length::Fill)
}

/// What is pressed to send `command`, named by its words.
fn pressed(face: Face, command: AtlasCommand) -> crate::look::Press<AtlasCommand> {
    press(face, command.message().unwrap_or_else(words::none), command)
}

/// The room on `drive` in words, or why there is none to say.
fn line(drive: &Drive, units: Units) -> Element<AtlasCommand> {
    let words = drive.line(units);
    if drive.is_nearly_full() {
        toned(words, TextStyle::caption(), Token::Warn)
    } else {
        text(words).caption().into_element()
    }
}

/// How large a file the format of `drive` takes, if that is little enough to
/// matter: "up to 4 GB each".
#[must_use]
pub fn largest_file(drive: &Drive) -> Option<Text> {
    // A FAT of another size is on a drive no larger than such a file.
    const LARGEST: u64 = 1 << 32;
    let matters = drive.said.format.as_deref() == Some("FAT32") && drive.said.size > LARGEST;
    // The format counts in 1,024s, whatever the person has chosen.
    matters.then(|| t!("atlas-up-to-each", size = names::size(LARGEST, Units::Binary)))
}

/// What the details say of `drive` beside its name and its room.
#[must_use]
pub fn facts(drive: &Drive, common: &Common) -> Vec<(Text, Text)> {
    let units = common.units();
    let mut facts = Vec::new();
    if let Some(room) = drive.room {
        facts.push((t!("atlas-free-label"), names::size(room.free, units)));
    }
    if drive.path().is_some() {
        let may = if drive.is_read_only() {
            t!("atlas-drive-only-read")
        } else {
            t!("atlas-drive-change")
        };
        facts.push((t!("atlas-drive-yours"), may));
    }
    if let Some(largest) = largest_file(drive) {
        facts.push((t!("atlas-drive-files"), largest));
    }
    facts
}

/// The line over the rows of the Trash: how long things stay there.
pub fn trash_line(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    let stays = match common.files().trash.days {
        Some(days) => t!("atlas-trash-goes", days = days),
        None => t!("atlas-trash-stays"),
    };
    let settings = atlas.around(&common, pane, &[], &[]).line(Does::Settings);
    let settings = AtlasCommand::line(&settings, &About::Chosen);
    let change = t!("atlas-trash-change");
    let change = press(Face::Step, change.clone(), settings).holds(text(change).link());
    let line = row![
        sized(icon::decorative("dialog-information"), 15.0),
        wrap![text(stays), change].spacing(Space::Related).width(Length::Fill),
    ];
    ground(Ground::Head, Inset::of(7.0, 14.0).around(line.spacing(9.0).align(Align::Center)))
}

#[cfg(test)]
mod tests {
    use file_kit::drives::Drive;
    use file_work::drives::{Drive as Said, Kind, State, Whose};

    use super::largest_file;

    #[test]
    fn a_format_that_takes_small_files_alone_is_worth_a_word() {
        let drive = |format: &str, gigabytes: u64| Drive {
            said: Said {
                name: Some("SANDISK".into()),
                device: "sdb1".into(),
                place: Some("/volumes/SANDISK".into()),
                kind: Kind::Usb,
                state: State::Open,
                format: Some(format.into()),
                size: gigabytes << 30,
                maker: None,
                number: None,
                whose: Whose::Files,
            },
            room: None,
            other: None,
        };
        let marks = ['\u{2068}', '\u{2069}'];
        let says = |format: &str, gigabytes: u64| {
            let said = largest_file(&drive(format, gigabytes))?;
            Some(said.in_english().replace(marks, ""))
        };
        assert_eq!(says("FAT32", 32).as_deref(), Some("up to 4 GiB each"));
        assert_eq!(says("FAT32", 1), None, "no such file has room on it");
        assert_eq!(says("exFAT", 32), None);
    }
}
