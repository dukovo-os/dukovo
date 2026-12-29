// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Ejecting, opening and naming a drive, with the questions before an eject:
//! that work on the drive goes on, and that its Trash still takes room there.

use dukui::prelude::*;
use file_kit::places::Where;
use file_work::drives::{Ask, Refused};
use file_work::is_in;

use crate::asking::{self, At, work_on_drive};
use crate::commands::{About, AtlasCommand};
use crate::common::CommonCommand;
use crate::halves::Halves;
use crate::name_sheet::{NameSheet, Names};
use crate::pane::{Left, Pane};
use crate::paths;
use crate::questions::Question;
use crate::window::{Atlas, Sheet};

/// The Trash of a drive that is to be ejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashOn {
    /// The drive's name.
    pub drive: String,
    /// What its files take there, in bytes, if that was soon known.
    pub bytes: Option<u64>,
}

impl Atlas {
    /// The drive that `about` is about, by the name volumed has for it.
    fn drive_name(&self, about: &About) -> Option<String> {
        self.common.get().drive(&self.drive_of(about)?)?.said.name.clone()
    }

    /// The device of the drive that `about` is about.
    pub(super) fn drive_of(&self, about: &About) -> Option<String> {
        let common = self.common.get();
        match about {
            About::Drive(device) => Some(device.clone()),
            About::Chosen => {
                common.drive_chosen(self.used()).map(|drive| drive.said.device.clone())
            }
            About::Place(Where::Folder(path)) => {
                common.drives().of(path).map(|drive| drive.said.device.clone())
            }
            About::Place(_)
            | About::Tab(_)
            | About::Lately(_)
            | About::These(_)
            | About::Folder(_) => None,
        }
    }

    /// Opens the drive `device`, after the question for its password if it
    /// is locked.
    pub(super) fn open_drive(&mut self, device: &str, cx: &mut Cx<Atlas>) {
        let common = self.common.get();
        let Some(drive) = common.drive(device) else { return };
        if let Some(path) = drive.path() {
            let place = Where::Folder(path.to_owned());
            drop(common);
            self.use_goes(place, Left::default(), cx);
        } else if drive.is_locked() {
            drop(common);
            self.unlock(&About::Drive(device.to_owned()), cx);
        } else {
            let note = drive.note();
            drop(common);
            self.trouble = note;
        }
    }

    /// Ejects a drive, after the questions there may be.
    pub(super) fn eject(&mut self, about: &About, cx: &mut Cx<Atlas>) {
        let common = self.common.get();
        let Some(drive) = self.drive_of(about).and_then(|device| common.drive(&device)) else {
            return;
        };
        let Some(name) = drive.said.name.clone() else { return };
        let work = work_on_drive(drive, common.jobs()).next().cloned();
        let trash = self.sidebar.trash_on(drive);
        drop(common);
        if let Some(row) = work {
            self.asks(Question::DriveWorks { drive: name, row: Box::new(row) });
        } else if trash.is_empty() {
            self.eject_now(name, cx);
        } else {
            let ask = move || {
                let bytes = paths::taken(trash, paths::SOON);
                Question::DriveTrash(TrashOn { drive: name, bytes })
            };
            cx.spawn_blocking(ask, AtlasCommand::Ask);
        }
    }

    /// Ejects the drive `name` with nothing more asked.
    pub(crate) fn eject_now(&mut self, name: String, cx: &mut Cx<Atlas>) {
        self.ask_drive(Ask::Eject { name }, cx);
    }

    /// Ejects the drive `name` once the work on it is done; with `stop` that
    /// work is stopped for it.
    pub(crate) fn eject_after_work(&mut self, name: String, stop: bool, cx: &mut Cx<Atlas>) {
        let common = self.common.get();
        let Some(drive) = common.drives().get(&name) else { return };
        if stop {
            for row in work_on_drive(drive, common.jobs()) {
                self.stop_work(row.doing.id, cx);
            }
        }
        let place = drive.path().unwrap_or_default().to_owned();
        let asked = asking::Asked {
            ask: Ask::Eject { name },
            by: self.asker.by(),
            at: At::AfterWork(place),
        };
        cx.send(&self.common, CommonCommand::Drive(asked));
    }

    /// Empties the Trash of the drive `name` and ejects it then.
    pub(crate) fn empty_and_eject(&mut self, name: String, cx: &mut Cx<Atlas>) {
        let ask = Ask::Eject { name };
        let asked = asking::Asked { ask, by: self.asker.by(), at: At::AfterEmptying };
        cx.send(&self.common, CommonCommand::Drive(asked));
    }

    pub(super) fn unlock(&mut self, about: &About, cx: &mut Cx<Atlas>) {
        if let Some(name) = self.drive_name(about) {
            self.ask_drive(Ask::Unlock { name }, cx);
        }
    }

    pub(super) fn rename_drive(&mut self, about: &About, cx: &mut Cx<Atlas>) {
        if let Some(name) = self.drive_name(about) {
            let what = Names::Drive(name.clone());
            self.sheet = Some(Sheet::Name(NameSheet::new(what, name)));
            cx.focus(NameSheet::FIELD);
        }
    }

    /// Asks authd for `ask` of a drive.
    pub(crate) fn ask_drive(&mut self, ask: Ask, cx: &mut Cx<Atlas>) {
        let asked = asking::Asked { ask, by: self.asker.by(), at: At::UnderWay };
        cx.send(&self.common, CommonCommand::Drive(asked));
    }

    /// Says what a drive refused that was asked from this window, and leaves
    /// the drives that are being ejected.
    pub(crate) fn follow_drives(&mut self, cx: &mut Cx<Atlas>) {
        let common = self.common.get();
        let mut in_use = None;
        if let Some((ask, why)) = common.asking().refused(&self.asker) {
            let name = asking::name(ask).to_owned();
            let words = common.drive_words(&name);
            match why {
                // The person has just closed the prompt.
                Refused::Canceled => {}
                Refused::InUse(users) if matches!(ask, Ask::Eject { .. }) => {
                    let users = users.clone();
                    for process in users.iter().map(|user| user.process) {
                        let found = move |has| AtlasCommand::HasWindow(process, has);
                        cx.find_window_of(u64::from(process), found);
                    }
                    let drive = name.clone();
                    in_use = Some(Question::DriveInUse { drive, users, seen: None });
                }
                why => self.trouble = Some(file_kit::drives::refused(why, words)),
            }
            cx.send(&self.common, CommonCommand::DriveSaid(name));
        }
        let leaves: Vec<String> = common.ejected().map(str::to_owned).collect();
        drop(common);
        in_use.into_iter().for_each(|question| self.asks(question));
        self.leave(&leaves, &Where::Computer, cx);
    }

    /// Has each pane go to `to` that shows something in one of the folders
    /// `below`, so that nothing of Atlas is open there.
    pub(crate) fn leave(&mut self, below: &[String], to: &Where, cx: &mut Cx<Atlas>) {
        let is_there = |pane: &Pane| {
            pane.path().is_some_and(|path| below.iter().any(|drive| is_in(path, drive)))
        };
        let shown = self.halves().iter().filter(|pane| is_there(pane)).map(Pane::id);
        for id in shown.collect::<Vec<_>>() {
            self.go(id, to.clone(), Left::default(), cx);
        }
        let halves = self.tabs.iter_mut().flat_map(|tab: &mut _| Halves::iter_mut(&mut tab.holds));
        halves.filter(|pane| is_there(pane)).for_each(|pane| pane.step_out(to));
    }
}
