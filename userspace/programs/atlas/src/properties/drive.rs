// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The General page of a drive: its name, what it is, its room, its Trash,
//! who may use it and Eject. What is done there is asked of authd through
//! what all windows share, as a window of Atlas asks it; only emptying the
//! Trash is docd's.

use dukui::icon;
use dukui::prelude::*;
use file_kit::drives::{Drive, refused};
use file_kit::names;
use file_work::drives::{Ask, NAME_MAX, Refused};
use file_work::{join, trash};

use super::front::Front;
use super::general::ICON;
use super::parts::{Row, fact, facts, link};
use super::{Properties, PropertiesCommand, Subject};
use crate::asking::{self, Asked, At, work_on_drive};
use crate::common::CommonCommand;
use crate::look::sized;

impl Properties {
    /// The General page of the drive `device`.
    pub(super) fn drive_page(&self, device: &str) -> Element<PropertiesCommand> {
        let common = self.common.get();
        let Some(drive) = common.drive(device) else {
            return status_page("dialog-warning", t!("atlas-properties-taken-out")).into_element();
        };
        let head = row![sized(icon::decorative(drive.icon()), ICON), self.drive_name(drive)]
            .spacing(13.0)
            .align(Align::Center);
        let mut rows = vec![Row::Line];
        rows.extend(what_it_is(drive));
        rows.extend(self.room(drive));
        rows.extend(limits(drive));
        rows.extend(whose(drive));
        let eject = drive.can_be_ejected().then(|| button(PropertiesCommand::Eject));
        col![head, facts(rows), row![eject]].spacing(7.0)
    }

    /// The name, in a field where the drive can be called something else.
    fn drive_name(&self, drive: &Drive) -> Element<PropertiesCommand> {
        if !can_rename(drive) {
            return text(drive.words()).heading().into_element().width(Length::Fill);
        }
        let name = drive.said.name.clone().unwrap_or_default();
        let shown = self.typed.clone().unwrap_or(name);
        let long = self.typed.as_deref().is_some_and(|typed| typed.trim().len() > NAME_MAX);
        let wrong = long.then(|| t!("atlas-properties-name-long", most = NAME_MAX));
        text_field(&shown, PropertiesCommand::Typed)
            .on_submit(PropertiesCommand::Named)
            .on_cancel(PropertiesCommand::Revert)
            .on_focus_change(PropertiesCommand::Focused)
            .error(wrong)
            .into_element()
            .accessible_name(t!("atlas-name-drive"))
            .width(Length::Fill)
    }

    /// The bar, what is used and free, and the Trash.
    fn room(&self, drive: &Drive) -> Vec<Row> {
        let units = self.common.get().units();
        let size = |bytes| names::size(bytes, units);
        let Some(room) = drive.room else {
            let mut rows = vec![Row::Line];
            rows.extend(
                (drive.said.size > 0)
                    .then(|| fact(t!("atlas-properties-size"), size(drive.said.size))),
            );
            rows.extend(drive.note().map(|note| Row::Across(text(note).into_element())));
            return rows;
        };
        let used = f64::from(room.used());
        let mut bar = meter(used, 0.0..=1.0);
        if drive.is_nearly_full() {
            // Amber: past the last good value, and one step from the best.
            bar = bar.low(0.0).high(used * 0.99).optimum(used * 0.5);
        }
        let bar = bar.into_element().accessible_name(t!("atlas-properties-used"));
        let bar = bar.width(Length::Fill);
        let mut rows = vec![
            Row::Line,
            Row::Across(bar),
            fact(t!("atlas-properties-used"), size(room.total.saturating_sub(room.free))),
            fact(t!("atlas-properties-free"), size(room.free)),
        ];
        let trash = self.read.as_ref().map_or(0, |read| read.trash);
        if trash > 0 {
            let empty = link(t!("atlas-properties-empty"), PropertiesCommand::AskEmpty);
            let value = row![text(size(trash)), empty].spacing(Space::Related).align(Align::Center);
            rows.push(Row::Fact(t!("atlas-properties-its-trash"), value.into_element()));
        }
        rows
    }

    /// The folder of the person's Trash on the drive `device`.
    pub(super) fn trash_folder(&self, device: &str) -> Option<String> {
        let common = self.common.get();
        let path = common.drive(device)?.path()?;
        // The disk the home is on has its Trash there.
        let folder = if path == "/" {
            join(common.places().home(), trash::IN_HOME)
        } else {
            join(path, &trash::on_drive(self.me))
        };
        Some(join(&folder, trash::FILES))
    }

    /// The name by which authd knows the drive, and its folder.
    fn known(&self) -> Option<(String, String)> {
        let Subject::Drive(device) = &self.subject else { return None };
        let common = self.common.get();
        let drive = common.drive(device)?;
        Some((drive.said.name.clone()?, drive.path().unwrap_or_default().to_owned()))
    }

    /// Has the drive service do `ask`, and hear its answer here.
    fn ask_drive(&mut self, ask: Ask, at: At, cx: &mut Cx<Properties>) {
        self.trouble = None;
        let asked = Asked { ask, by: self.by, at };
        cx.send(&self.common, CommonCommand::Drive(asked));
    }

    /// Gives the drive the name that was typed.
    pub(super) fn rename_drive(&mut self, cx: &mut Cx<Properties>) {
        let Some((name, _)) = self.known() else { return };
        let Some(typed) = self.typed.as_deref() else { return };
        let to = typed.trim().to_owned();
        if to.is_empty() || to.len() > NAME_MAX {
            return;
        }
        self.typed = None;
        if to != name {
            self.ask_drive(Ask::Rename { name, to }, At::UnderWay, cx);
        }
    }

    /// Lets everyone here use the drive, or only the person.
    pub(super) fn set_everyone(&mut self, everyone: bool, cx: &mut Cx<Properties>) {
        if let Some((name, _)) = self.known() {
            self.ask_drive(Ask::Everyone { name, everyone }, At::UnderWay, cx);
        }
    }

    /// Ejects the drive, after the questions there may be.
    pub(super) fn eject(&mut self, cx: &mut Cx<Properties>) {
        let Subject::Drive(device) = &self.subject else { return };
        let common = self.common.get();
        let Some(drive) = common.drive(device) else { return };
        let work = work_on_drive(drive, common.jobs()).next().cloned();
        drop(common);
        let trash = self.read.as_ref().map_or(0, |read| read.trash);
        if let Some(row) = work {
            self.front = Some(Front::Works(Box::new(row)));
        } else if trash > 0 {
            self.front = Some(Front::Trash);
        } else {
            self.eject_now(cx);
        }
    }

    /// Ejects the drive, whatever is in its Trash.
    pub(super) fn eject_now(&mut self, cx: &mut Cx<Properties>) {
        self.front = None;
        if let Some((name, _)) = self.known() {
            self.ejecting = true;
            self.ask_drive(Ask::Eject { name }, At::UnderWay, cx);
        }
    }

    /// Ejects the drive once the work on it is done; with `stop` that work is
    /// stopped for it.
    pub(super) fn eject_after_work(&mut self, stop: bool, cx: &mut Cx<Properties>) {
        self.front = None;
        let (Some((name, place)), Subject::Drive(device)) = (self.known(), &self.subject) else {
            return;
        };
        if stop {
            let common = self.common.get();
            let jobs: Vec<u64> = common.drive(device).map_or_else(Vec::new, |drive| {
                work_on_drive(drive, common.jobs()).map(|row| row.doing.id).collect()
            });
            drop(common);
            for job in jobs {
                self.stop_job(job, cx);
            }
        }
        self.ejecting = true;
        self.ask_drive(Ask::Eject { name }, At::AfterWork(place), cx);
    }

    /// Empties the Trash of the drive, which is ejected once that is done.
    pub(super) fn empty_and_eject(&mut self, cx: &mut Cx<Properties>) {
        self.front = None;
        if let Some((name, _)) = self.known() {
            self.ejecting = true;
            self.ask_drive(Ask::Eject { name }, At::AfterEmptying, cx);
        }
    }

    /// Brings the program `process`, which uses the drive, to the front.
    pub(super) fn show_program(&mut self, process: u64, cx: &mut Cx<Properties>) {
        self.front = None;
        let (Some((name, _)), Ok(process)) = (self.known(), u32::try_from(process)) else {
            return;
        };
        self.ask_drive(Ask::Show { name, process }, At::UnderWay, cx);
    }

    /// The drives, the work or the settings changed: says what a drive
    /// refused that was asked from here, and closes the window of one that
    /// was ejected.
    pub(super) fn shared(&mut self, cx: &mut Cx<Properties>) {
        self.drive_refused(cx);
        let gone = match &self.subject {
            Subject::Drive(device) => self.common.get().drive(device).is_none(),
            Subject::Files(_) => false,
        };
        if gone && self.ejecting {
            cx.close_window();
            return;
        }
        self.follow();
        self.read_again(cx);
    }

    /// Says why the drive service would not do what was asked.
    fn drive_refused(&mut self, cx: &mut Cx<Properties>) {
        let common = self.common.get();
        let Some((ask, why)) = common.asking().refused(|id| id == self.by) else { return };
        let name = asking::name(ask).to_owned();
        let words = common.drives().get(&name).map(Drive::words);
        let words = words.unwrap_or_else(|| Text::data(&name));
        match why {
            // The person has just closed the prompt.
            Refused::Canceled => {}
            Refused::InUse(users) if matches!(ask, Ask::Eject { .. }) => {
                self.front = Some(Front::InUse(users.clone()));
            }
            why => self.trouble = Some(refused(why, words)),
        }
        if matches!(ask, Ask::Eject { .. }) {
            self.ejecting = false;
        }
        drop(common);
        cx.send(&self.common, CommonCommand::DriveSaid(name));
    }
}

/// Whether the drive can be called something else from here.
pub(super) fn can_rename(drive: &Drive) -> bool {
    drive.can_be_renamed() && !drive.is_read_only()
}

/// What kind of drive it is, and who made it.
fn what_it_is(drive: &Drive) -> Vec<Row> {
    let kind = match &drive.said.format {
        Some(format) => {
            t!("atlas-properties-kind-format", kind = drive.kind(), format = format.clone())
        }
        None => drive.kind(),
    };
    let mut rows = vec![fact(t!("atlas-properties-kind"), kind)];
    if let Some(maker) = &drive.said.maker {
        rows.push(fact(t!("atlas-properties-made-by"), Text::data(&names::shown(maker))));
    }
    rows
}

/// The largest file that the format of the drive takes.
fn limits(drive: &Drive) -> Vec<Row> {
    let largest = match drive.said.format.as_deref() {
        Some("FAT32") => Some(1 << 32),
        Some("FAT16") => Some(1 << 31),
        Some("FAT12") => Some(32 << 20),
        _ => None,
    };
    // As FAT counts: in 1,024s, and 4 GB is said.
    let largest = largest.map(|bytes: u64| names::size(bytes, names::Units::Binary));
    let row = largest
        .map(|size| fact(t!("atlas-properties-files"), t!("atlas-properties-up-to", size = size)));
    row.map_or_else(Vec::new, |row| vec![Row::Line, row])
}

/// Only me, or everyone here.
fn whose(drive: &Drive) -> Vec<Row> {
    let Some(everyone) = drive.is_everyones() else { return Vec::new() };
    let choice = choice(everyone, PropertiesCommand::Everyone)
        .of([false, true])
        .label(|&everyone| {
            if everyone { t!("atlas-properties-everyone-here") } else { t!("atlas-properties-me") }
        })
        .radio()
        .into_element()
        .accessible_name(t!("atlas-properties-for"));
    vec![Row::Line, Row::Fact(t!("atlas-properties-for"), choice)]
}
