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
use file_work::{join, places, trash};

use super::front::Front;
use super::general::ICON;
use super::parts::{Row, fact, facts, link};
use super::{Properties, PropertiesCommand, Subject};
use crate::acts::TrashOn;
use crate::asking::{self, Asked, At, work_on_drive};
use crate::common::CommonCommand;
use crate::look::sized;
use crate::questions::{Question, Reply};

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
        let mut rows = vec![Row::Line];
        rows.extend(crate::look::room(drive).map(Row::Across));
        rows.extend([
            fact(t!("atlas-properties-used"), size(room.total.saturating_sub(room.free))),
            fact(t!("atlas-properties-free"), size(room.free)),
        ]);
        let trash = self.trash();
        if trash != Some(0) {
            let large = trash.map(|bytes| text(size(bytes)));
            let empty = link(t!("atlas-properties-empty"), PropertiesCommand::AskEmpty);
            let value = row![large, empty].spacing(Space::Related).align(Align::Center);
            rows.push(Row::Fact(t!("atlas-properties-its-trash"), value.into_element()));
        }
        rows
    }

    /// What the Trash takes, in bytes: nothing until something is read, and
    /// unknown where it holds more than can soon be counted.
    fn trash(&self) -> Option<u64> {
        self.read.as_ref().map_or(Some(0), |read| read.trash)
    }

    /// The folders with what the person threw away on the drive `device`.
    pub(super) fn trash_folders(&self, device: &str) -> Vec<String> {
        let common = self.common.get();
        let Some(path) = common.drive(device).and_then(|drive| drive.path()) else {
            return Vec::new();
        };
        let own = |top: &str| join(top, &trash::on_drive(self.me));
        // The system's drive is attached in parts, of which the one with the
        // homes and the one with the shared files have a Trash each.
        let trashes = if path == "/" {
            vec![join(common.places().home(), trash::IN_HOME), own(places::SHARED)]
        } else {
            vec![own(path)]
        };
        trashes.iter().map(|folder| join(folder, trash::FILES)).collect()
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
        let asked = Asked { ask, by: self.asker.by(), at };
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
        let (Subject::Drive(device), Some((name, _))) = (&self.subject, self.known()) else {
            return;
        };
        let common = self.common.get();
        let Some(drive) = common.drive(device) else { return };
        let work = work_on_drive(drive, common.jobs()).next().cloned();
        drop(common);
        let bytes = self.trash();
        if let Some(row) = work {
            self.front =
                Some(Front::Asks(Question::DriveWorks { drive: name, row: Box::new(row) }));
        } else if bytes != Some(0) {
            self.front = Some(Front::Asks(Question::DriveTrash(TrashOn { drive: name, bytes })));
        } else {
            self.eject_at(At::UnderWay, cx);
        }
    }

    /// Asks whether the Trash of the drive is to be emptied.
    pub(super) fn ask_empty(&mut self) {
        if let Some((_, path)) = self.known() {
            self.front = Some(Front::Asks(Question::Empty { drive: Some(path), there: None }));
        }
    }

    /// The question about the drive, or about the name of a folder, was
    /// answered.
    pub(super) fn replied(&mut self, reply: &Reply, cx: &mut Cx<Properties>) {
        let question = match self.front.take() {
            Some(Front::Asks(question)) => Some(question),
            _ => None,
        };
        match (reply, question) {
            (Reply::Rename, Some(Question::RenamePlace { items, .. })) => {
                items.into_iter().for_each(|item| self.ask_to_give_name(item, cx));
                return;
            }
            (Reply::Continue, Some(Question::SharesEnd { items, .. })) => {
                items.into_iter().for_each(|item| self.give_name(item, cx));
                return;
            }
            (_, Some(Question::RenamePlace { .. } | Question::SharesEnd { .. })) => {
                self.typed = None;
                return;
            }
            _ => {}
        }
        match reply {
            Reply::Eject => self.eject_at(At::UnderWay, cx),
            Reply::EjectWhenDone => self.eject_after_work(cx),
            Reply::StopAndEject => {
                self.stop_its_work(cx);
                self.eject_after_work(cx);
            }
            Reply::EmptyAndEject => self.eject_at(At::AfterEmptying, cx),
            Reply::Empty => self.empty_now(cx),
            Reply::ShowProgram(process, _) => cx.show_window_of(u64::from(*process)),
            _ => {}
        }
    }

    /// Has the drive ejected, when it is as `at` says.
    fn eject_at(&mut self, at: At, cx: &mut Cx<Properties>) {
        if let Some((name, _)) = self.known() {
            self.ejecting = true;
            self.ask_drive(Ask::Eject { name }, at, cx);
        }
    }

    /// Ejects the drive once the work on it is done.
    fn eject_after_work(&mut self, cx: &mut Cx<Properties>) {
        if let Some((_, path)) = self.known() {
            self.eject_at(At::AfterWork(path), cx);
        }
    }

    /// Stops all work on the drive.
    fn stop_its_work(&mut self, cx: &mut Cx<Properties>) {
        let Subject::Drive(device) = &self.subject else { return };
        let common = self.common.get();
        let jobs: Vec<u64> = common.drive(device).map_or_else(Vec::new, |drive| {
            work_on_drive(drive, common.jobs()).map(|row| row.doing.id).collect()
        });
        drop(common);
        jobs.into_iter().for_each(|job| self.stop_job(job, cx));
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
        let Some((ask, why)) = common.asking().refused(&self.asker) else { return };
        let name = asking::name(ask).to_owned();
        let words = common.drive_words(&name);
        match why {
            // The person has just closed the prompt.
            Refused::Canceled => {}
            Refused::InUse(users) if matches!(ask, Ask::Eject { .. }) => {
                let users = users.clone();
                for process in users.iter().map(|user| user.process) {
                    let found = move |has| PropertiesCommand::HasWindow(process, has);
                    cx.find_window_of(u64::from(process), found);
                }
                let drive = name.clone();
                self.front = Some(Front::Asks(Question::DriveInUse { drive, users, seen: None }));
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
    crate::places::largest_file(drive)
        .map_or_else(Vec::new, |size| vec![Row::Line, fact(t!("atlas-properties-files"), size)])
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
