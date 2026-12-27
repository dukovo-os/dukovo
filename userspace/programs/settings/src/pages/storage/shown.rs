// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The cards of the drives, the rows of what Atlas keeps and the questions,
//! as they show for what is known.

use dukui::Weight;
use dukui::icon::decorative;
use dukui::prelude::*;
use file_kit::drives::Drive;
use file_kit::list::Phase;
use file_kit::names::{self, Units};
use file_kit::places;
use file_kit::work::{jobs, words};

use super::{Question, Storage, StorageCommand, works_on};
use crate::look::{Face, Ground, press, title, warning};

/// The least room of a drive's card: under it, the cards stand one under the
/// other.
const CARD: f64 = 290.0;

/// The icon of a drive, across.
const DRIVE: f64 = 40.0;

/// The icon of what Atlas keeps, across, and the least room for the button of
/// its row.
const SMALL: f64 = 20.0;
const ACT: f64 = 90.0;

/// How high the bar of a drive's room is.
const BAR: f64 = 11.0;

/// The room between two cards, between an icon and what is beside it, and
/// around both in a card.
const BETWEEN: f64 = 12.0;

/// All that the page draws itself.
pub(super) fn page(storage: &Storage) -> Element<StorageCommand> {
    let trouble = storage.trouble.clone().map(|why| {
        info_bar(InfoKind::Error, why)
            .command(StorageCommand::Dismiss)
            .into_element()
            .key("trouble")
    });
    let cards = storage
        .drives
        .all()
        .iter()
        .map(|drive| drive_card(storage, drive).key(drive.said.device.clone()));
    let keeps = title(t!("storage-keeps"), TextStyle::body().weight(Weight::Semibold), 2);
    let line = |row| Ground::Line.under(row);
    let kept = col![line(trash(storage)), line(pictures(storage)), index(storage)];
    let kept = Ground::Card.under(kept.spacing(0.0));
    col![trouble, grid_auto(CARD, cards).spacing(BETWEEN), keeps, kept]
        .spacing(Space::Unrelated)
        .dialog(storage.question.as_ref().and_then(|question| dialog(storage, question)))
}

/// `name`, an icon of the system's, as large as `points`.
fn picture(name: &str, points: f64) -> Element<StorageCommand> {
    decorative(name).width(Length::Fixed(points)).height(Length::Fixed(points))
}

/// `its` parts beside each other, with room around them.
fn flat(its: Element<StorageCommand>) -> Element<StorageCommand> {
    its.spacing(BETWEEN).align(Align::Center).padding(BETWEEN)
}

fn units(storage: &Storage) -> Units {
    if storage.store.get().files().in_1024s { Units::Binary } else { Units::Thousand }
}

/// `drive` with its room, the way to what uses it, and its eject.
fn drive_card(storage: &Storage, drive: &Drive) -> Element<StorageCommand> {
    let leaves = drive.said.name.as_ref().is_some_and(|name| storage.leaving.contains(name));
    let name = text(drive.words()).style(TextStyle::body().weight(Weight::Semibold));
    let head = row![name.single_line().width(Length::Fill), eject(storage, drive, leaves)];
    let line = drive.line(units(storage));
    // Why a drive cannot be used is a sentence of its own.
    let (line, note) = match drive.note() {
        _ if leaves => (text(t!("drive-leaves")).caption().into_element(), None),
        Some(full) if drive.is_nearly_full() => {
            (warning(t!("drive-line", line = line, note = full)).into_element(), None)
        }
        note => (text(line).caption().into_element(), note),
    };
    let note = note.map(|note| text(note).caption());
    let uses = drive.path().map(|path| {
        press(Face::Link, t!("uses-space"), StorageCommand::UsesSpace(path.to_owned()))
            .into_element()
            .description(drive.words())
    });
    let below = col![
        head.spacing(Space::Tight).align(Align::Center).min_height(20.0),
        bar(drive),
        line,
        note,
        uses,
    ];
    let below = below.spacing(Space::Tight).width(Length::Fill);
    Ground::Card.under(flat(row![picture(drive.icon(), DRIVE), below]))
}

/// How full `drive` is, amber when it is nearly full; nothing while its room
/// is not known.
fn bar(drive: &Drive) -> Option<Element<StorageCommand>> {
    let used = f64::from(drive.room?.used());
    let bar = meter(used, 0.0..=1.0);
    let bar = if drive.is_nearly_full() {
        // Past what is good, and one step from the best.
        bar.low(0.0).high(used * 0.99).optimum(used * 0.5)
    } else {
        bar
    };
    let name = t!("drive-full", drive = drive.words());
    let bar = bar.into_element().accessible_name(name);
    Some(bar.width(Length::Fill).height(Length::Fixed(BAR)))
}

/// The sign to take `drive` out, for one that can be. It does nothing while
/// the drive `leaves`, or while something is copied to it or from it.
fn eject(storage: &Storage, drive: &Drive, leaves: bool) -> Option<Element<StorageCommand>> {
    let name = drive.said.name.clone().filter(|_| drive.can_be_ejected())?;
    let work = storage.jobs.under_way().find(|job| works_on(job, drive));
    let why = match work {
        _ if leaves => Some(t!("drive-leaves")),
        Some(job) => Some(words::doing(job, &storage.places())),
        None => None,
    };
    let words = t!("eject-drive", drive = drive.words());
    Some(press(Face::Eject, words, StorageCommand::Eject(name)).dimmed(why).into_element())
}

/// What the Trash holds and its button.
fn trash(storage: &Storage) -> Element<StorageCommand> {
    let kept = &storage.kept;
    let units = units(storage);
    let job = storage.empties();
    let empties = job.is_some() || storage.emptying > 0;
    let line = match (job, storage.trash.phase()) {
        (Some(job), _) => t!("trash-emptying-how", how = words::state(job, &storage.places())),
        (None, _) if empties => t!("trash-emptying"),
        (None, Phase::Refused(why)) => words::refused(why, &storage.places()),
        (None, Phase::Reading | Phase::Waiting) if kept.count == 0 => t!("trash-reading"),
        _ => kept.line(&storage.drives, units),
    };
    let bar = job.map(|job| progress(f64::from(jobs::progress(job).unwrap_or(0.0))));
    let bar = bar.map(|bar| bar.into_element().width(Length::Fill));
    let below = col![text(places::trash()), text(line).caption(), bar].spacing(Space::Tight);
    let below = below.read_as_one().id("storage.trash").width(Length::Fill);
    let icon = if kept.count == 0 { "user-trash" } else { "user-trash-full" };
    let size = kept.size(units).map(|size| text(size).single_line());
    let act = match (job, storage.trash.phase()) {
        (Some(job), _) => button(StorageCommand::Stop(job.doing.id)),
        (None, Phase::Refused(_)) => button(StorageCommand::Again),
        _ => button(StorageCommand::Empty),
    };
    flat(row![picture(icon, SMALL), below, size, act.min_width(ACT)])
}

/// The row of something that is made again after it was cleared, which takes
/// so many `bytes`, if that is known.
fn made_again(
    icon: &str,
    (name, line): (Text, Text),
    bytes: Option<u64>,
    (command, called): (StorageCommand, Text),
    units: Units,
) -> Element<StorageCommand> {
    let below = col![text(name), text(line).caption()].spacing(Space::Tight);
    let size = bytes.map(|bytes| text(names::size(bytes, units)).single_line());
    let act = button(command).accessible_name(called).min_width(ACT);
    flat(row![picture(icon, SMALL), below.width(Length::Fill), size, act])
}

/// The small pictures that docd keeps.
fn pictures(storage: &Storage) -> Element<StorageCommand> {
    let act = (StorageCommand::ClearPictures, t!("keeps-clear-pictures"));
    let words = (t!("keeps-pictures"), t!("keeps-pictures-line"));
    made_again("image-x-generic", words, storage.pictures, act, units(storage))
}

/// The index of the files.
fn index(storage: &Storage) -> Element<StorageCommand> {
    let act = (StorageCommand::ClearIndex, t!("keeps-clear-index"));
    let words = (t!("keeps-index"), t!("keeps-index-line"));
    let bytes = storage.index.as_ref().map(|index| index.bytes);
    made_again("edit-find", words, bytes, act, units(storage))
}

/// What is asked; nothing about a drive that is gone by now.
fn dialog(storage: &Storage, question: &Question) -> Option<Dialog<StorageCommand>> {
    let dialog = match question {
        Question::Empty => {
            let count = storage.kept.count;
            task_dialog(t!("trash-ask"))
                .icon("user-trash")
                .content(t!("trash-ask-count", count = count))
                .button(StorageCommand::EmptySo)
        }
        Question::TrashOn(name) => {
            let (drive, bytes) = storage.trash_on(name)?;
            let size = names::size(bytes, units(storage));
            task_dialog(t!("trash-on-drive", drive = drive.words(), size = size))
                .icon("user-trash")
                .content(t!("trash-on-drive-ask"))
                .button(StorageCommand::EjectSo(name.clone()))
                .button(StorageCommand::EmptyAndEject(name.clone()))
        }
    };
    let leave = match question {
        Question::Empty => t!("trash-keep", count = storage.kept.count),
        Question::TrashOn(_) => t!("eject-not"),
    };
    Some(dialog.on_cancel(StorageCommand::Leave).cancel_words(leave))
}
