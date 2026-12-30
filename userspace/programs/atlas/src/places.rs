// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The places that are no folders: This computer with a card for each
//! drive and each phone, and what the Trash says of itself over its rows.

use dukui::prelude::*;
use dukui::style::Token;
use dukui::{GridColumns, Keys, Selecting, TextStyle, Weight, icon};
use file_kit::drives::{Drive, Room};
use file_kit::menus::{Around, Does};
use file_kit::names::{self, Name, Units};
use file_kit::phones;
use file_kit::places::{self, Where};
use file_work::phones::{Kind, Phone};

use crate::commands::{About, AtlasCommand, OnList};
use crate::common::Common;
use crate::look::{Face, Ground, ground, press, room, sized, used};
use crate::network::page;
use crate::pane::{Pane, PaneId};
use crate::parts::goes_out;
use crate::views::cells::heading;
use crate::window::Atlas;
use crate::words;

/// How wide a card is at the least, in points, its icon, and the bar.
pub(crate) const CARD: f64 = 216.0;
pub(crate) const ICON: f64 = 44.0;
pub(crate) const BAR: f64 = 10.0;
/// The room between two cards.
pub(crate) const GAP: f64 = 8.0;

/// The groups of the cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Group {
    Drives,
    /// Shown while there is one.
    Phones,
}

/// The drives of this computer, and the phones that are plugged in.
pub fn computer(atlas: &Atlas, pane: &Pane) -> Element<AtlasCommand> {
    let (id, list) = (pane.id(), pane.list());
    let says = move |said| AtlasCommand::List(list, said);
    let one_press = atlas.common.get().one_press();
    let cards = grid_list(Atlas::cards, move |atlas: &Atlas, key: &Name| card(atlas, id, key))
        .columns(GridColumns::Fill(CARD))
        .gap(GAP)
        .single()
        .selection(pane.chosen(), move |change| says(OnList::Select(change)))
        // A press beside the cards chooses none, as in a folder.
        .selecting(Selecting::new().by_frame().one_press(one_press))
        .on_activate(move |key| says(OnList::Open(key)))
        .on_middle_press(move |key| Some(says(OnList::OpenBehind(key))))
        .row_name(|atlas: &Atlas, key: &Name| {
            let common = atlas.common.get();
            common.drive(key).map_or_else(|| common.places().words(key), Drive::words)
        })
        .inset(12.0)
        .sections(
            |atlas: &Atlas| atlas.card_groups(),
            |_: &Atlas, group| match group {
                Group::Drives => heading(t!("atlas-drives")),
                Group::Phones => heading(places::phones()),
            },
        )
        .collapsible();
    let cards = cards.empty_menu(move |atlas: &Atlas| atlas.folder_menu(list));
    let cards = cards.id(list).context_menu(Atlas::computer_menu);
    let cards = cards.accessible_name(places::computer());
    if id == atlas.used().id() && atlas.begins_in_files() { cards.initial_focus() } else { cards }
}

impl Atlas {
    /// The keys of the cards: the devices of the drives, and the folders of
    /// the phones.
    fn cards(&self) -> Keys<Name> {
        let common = self.common.get();
        let drives = common.drives().all().iter().map(|drive| Name::from(&*drive.said.device));
        let phones = common.phones_there().unwrap_or_default().iter();
        drives.chain(phones.map(|phone| Name::from(&*phone.path))).collect()
    }

    /// The groups of the cards, with how many each has.
    fn card_groups(&self) -> Vec<(Group, usize)> {
        let common = self.common.get();
        let phones = common.phones_there().map_or(0, <[_]>::len);
        let drives = (Group::Drives, common.drives().all().len());
        [drives].into_iter().chain((phones > 0).then_some((Group::Phones, phones))).collect()
    }

    /// The menu of the drive or the phone that is chosen, or that of the
    /// window.
    fn computer_menu(&self) -> ContextMenu<AtlasCommand> {
        let common = self.common.get();
        let around = self.around(&common, self.used(), &[], &[]);
        self.context(&common, around.menu(), &self.used().about())
    }
}

/// The card `key`: the name of the drive or the phone, its room, and what
/// can be done with it where it is.
fn card(atlas: &Atlas, id: PaneId, key: &Name) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    let chosen = atlas.pane(id).is_some_and(|pane| pane.chosen().contains(key));
    if let Some(phone) = common.phone(key) {
        return of_phone(atlas, phone, chosen);
    }
    let Some(drive) = common.drive(key) else { return Element::empty() };
    let around = Around { drive: Some(drive), ..atlas.around(&common, atlas.used(), &[], &[]) };
    let does = |does| AtlasCommand::line(&around.line(does), &About::Drive(key.to_string()));
    let leaves = common.on_its_way(drive);
    let eject = (drive.can_be_ejected() && leaves.is_none()).then(|| goes_out(does(Does::Eject)));
    let next = if leaves.is_some() {
        None
    } else if drive.is_locked() {
        Some(link(does(Does::Unlock)))
    } else {
        drive.is_nearly_full().then(|| link(does(Does::WhatUsesSpace)))
    };
    let line = leaves
        .map_or_else(|| line(drive, common.units()), |why| text(why).caption().into_element());
    let below = [room(drive).map(|bar| bar.height(Length::Fixed(BAR))), Some(line), next];
    drawn(chosen, pictured(drive.icon()), drive.words(), eject, below)
}

/// The card of `phone`. One that is locked says what to do on it.
fn of_phone(atlas: &Atlas, phone: &Phone, chosen: bool) -> Element<AtlasCommand> {
    let common = atlas.common.get();
    let around = atlas.around_phone(&common, &phone.path);
    let about = About::Place(Where::Folder(phone.path.clone()));
    let does = |does| AtlasCommand::line(&around.line(does), &about);
    let free = common.room_on(&phone.path);
    let says = match free {
        _ if around.phone_works => Some(t!("atlas-phone-works")),
        _ if !phone.is_open => phones::words::closed(phone).map(|(title, _)| title),
        free => free.map(|room| room.words(common.units())),
    };
    let below = [
        free.map(|room| used(room, room.is_nearly_full()).height(Length::Fixed(BAR))),
        says.map(|says| text(says).caption().into_element()),
        around.brings_photos().then(|| link(does(Does::BringIn))),
    ];
    let away = (!around.phone_works).then(|| goes_out(does(Does::Disconnect)));
    let places = common.places();
    let icon = pictured(places.icon(&phone.path));
    drawn(chosen, icon, places.words(&phone.path), away, below)
}

/// The icon `name` as large as it is on a card.
pub(crate) fn pictured(name: &'static str) -> Element<AtlasCommand> {
    sized(icon::decorative(name), ICON)
}

/// A card: an icon, the name with a sign behind it, and the lines `below`.
pub(crate) fn drawn(
    chosen: bool,
    icon: Element<AtlasCommand>,
    name: Text,
    behind: Option<Element<AtlasCommand>>,
    below: [Option<Element<AtlasCommand>>; 3],
) -> Element<AtlasCommand> {
    let name = text(name).style(TextStyle::body().weight(Weight::Semibold));
    let name = name.single_line().width(Length::Fill);
    let head = row![name, behind].spacing(Space::Tight).align(Align::Center);
    let [first, second, third] = below;
    let lines = col![head, first, second, third].spacing(Space::Tight).width(Length::Fill);
    let card = row![icon, lines];
    let card = card.spacing(11.0).align(Align::Center);
    // As high as the highest beside it.
    ground(Ground::Card { chosen }, card.padding(Inset::vertical(9.0).horizontal(11.0)))
        .height(Length::Fill)
}

/// `command` as a link, by its words.
pub(crate) fn link(command: AtlasCommand) -> Element<AtlasCommand> {
    let words = command.message().unwrap_or_else(words::none);
    row![pressed(Face::Step, command).holds(text(words).link())].into_element()
}

/// What is pressed to send `command`, named by its words.
fn pressed(face: Face, command: AtlasCommand) -> crate::look::Press<AtlasCommand> {
    press(face, command.message().unwrap_or_else(words::none), command)
}

/// The room on `drive` in words, or why there is none to say.
fn line(drive: &Drive, units: Units) -> Element<AtlasCommand> {
    let words = drive.line(units);
    if drive.is_nearly_full() {
        text(words).caption().color(Token::Warn).into_element()
    } else {
        text(words).caption().into_element()
    }
}

/// How many things there are at `place`, which has no files.
#[must_use]
pub fn line_of(place: &Where, common: &Common) -> Text {
    if *place == Where::Network { page::line(common) } else { computer_line(common) }
}

/// How many drives there are, and phones and cameras: "3 drives, 1 phone".
fn computer_line(common: &Common) -> Text {
    let phones = common.phones_there().unwrap_or_default();
    let count = |is_it: fn(Kind) -> bool| phones.iter().filter(|one| is_it(one.kind)).count();
    let all = [
        (count(|kind| matches!(kind, Kind::Phone | Kind::Iphone)), "phone"),
        (count(|kind| kind == Kind::Camera), "camera"),
        (count(|kind| kind == Kind::Player), "player"),
    ];
    let drives = t!("atlas-drives-line", count = common.drives().all().len());
    let there = all.into_iter().filter(|(count, _)| *count > 0);
    there.fold(drives, |line, (count, kind)| {
        let more = t!("atlas-phones-line", kind = kind, count = count);
        t!("atlas-computer-line", line = line, more = more)
    })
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

/// How much of `room` is free, as the details say it.
#[must_use]
pub fn free(room: Room, common: &Common) -> (Text, Text) {
    (t!("atlas-free-label"), names::size(room.free, common.units()))
}

/// What the details say of `drive` beside its name and its room.
#[must_use]
pub fn facts(drive: &Drive, common: &Common) -> Vec<(Text, Text)> {
    let mut facts = Vec::new();
    if let Some(room) = drive.room {
        facts.push(free(room, common));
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
    let settings = AtlasCommand::line(&settings, &pane.about());
    let change = t!("atlas-trash-change");
    let change = press(Face::Step, change.clone(), settings).holds(text(change).link());
    let line = row![
        sized(icon::decorative("dialog-information"), 15.0),
        wrap![text(stays), change].spacing(Space::Related).width(Length::Fill),
    ];
    ground(
        Ground::Head,
        line.spacing(9.0).align(Align::Center).padding(Inset::vertical(7.0).horizontal(14.0)),
    )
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
