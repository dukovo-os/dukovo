// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drives and phones: what comes of something that is plugged in, and which
//! drives are for everyone here.
//!
//! The desktop does what is chosen for a drive or a phone. That a drive is
//! for everyone is the computer's setting, by the drive's number, which
//! authd(8) writes when an administrator allows it, and by which volumed(8)
//! opens the drive from then on. It can be changed only while the drive is
//! plugged in, since only then it has a name that authd knows.

use std::collections::BTreeSet;

use dukui::Attributes;
use dukui::icon::decorative;
use dukui::menu::{ContextMenu, item};
use dukui::prelude::*;
use file_kit::drives::{self, Drive, Drives};
use file_work::drives::{Ask, Refused};
use serde_json::Value;

use super::folders::{Folder, listed, section};
use super::{Group, Page};
use crate::ai::Ai;
use crate::key::Key::{self, Files};
use crate::look::Ground;
use crate::rows::{Row, choice, heading, note, own};
use crate::store::Store;

/// The drives that are for everyone.
const EVERYONE: Key = Files("drives.everyone");

pub(super) const PAGE: Page = Page {
    id: "drives",
    group: Group::Devices,
    title: || t!("drives"),
    words: || t!("drives-words"),
    rows,
    ..Page::PLAIN
};

fn rows() -> Vec<Row> {
    let drive = || [("notice", t!("plugged-notice")), ("open", t!("plugged-open")), nothing()];
    let phone = [
        ("notice", t!("plugged-notice")),
        ("open", t!("plugged-open")),
        ("photos", t!("plugged-photos")),
        nothing(),
    ];
    vec![
        heading(t!("plugged")),
        choice(Files("drives.stick"), t!("plugged-stick"), drive()).ai(Ai::Change),
        choice(Files("drives.phone"), t!("plugged-phone"), phone).ai(Ai::Change),
        choice(Files("drives.disc"), t!("plugged-disc"), drive()).ai(Ai::Change),
        note(t!("plugged-or")),
        own("drives", [], Shown::new)
            .words(t!("drives-never"))
            .words(t!("drives-everyone"))
            .ai(Ai::Read),
    ]
}

fn nothing() -> (&'static str, Text) {
    ("nothing", t!("plugged-nothing"))
}

/// What is told and done here.
#[derive(Clone, Debug, PartialEq)]
enum DrivesCommand {
    /// The drives changed.
    News(drives::News),
    /// The drive with this name, which shows as this, is to be for everyone.
    Open(String, Text),
    /// The drive with this name is to be only for whoever plugs it in.
    TakeBack(String),
    /// What authd did about the drive with this name.
    Done(String, Result<(), Refused>),
    /// The person read what went wrong.
    Dismiss,
}

impl Commands for DrivesCommand {
    fn id(&self) -> &'static str {
        match self {
            DrivesCommand::News(_) => "drives.news",
            DrivesCommand::Open(..) => "drives.open",
            DrivesCommand::TakeBack(_) => "drives.take-back",
            DrivesCommand::Done(..) => "drives.done",
            DrivesCommand::Dismiss => "drives.dismiss",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            DrivesCommand::News(_) | DrivesCommand::Done(..) => Attributes::new().internal(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            DrivesCommand::Open(_, words) => Some(words.clone()),
            DrivesCommand::TakeBack(_) => Some(t!("drives-take-back")),
            DrivesCommand::Dismiss => Some(t!("dismiss")),
            _ => None,
        }
    }
}

/// The drives that are for everyone, and those that can be.
struct Shown {
    store: Shared<Store>,
    drives: Drives,
    /// The names of those that an administrator is asked about.
    asked: BTreeSet<String>,
    /// What went wrong last, until the person has read it.
    trouble: Option<Text>,
}

impl Shown {
    fn new(store: Shared<Store>) -> Shown {
        let drives = Drives::from_source(store.get().computer().drives.clone());
        Shown { store, drives, asked: BTreeSet::new(), trouble: None }
    }

    /// Has the drive `name` be for everyone, or not.
    fn ask(&mut self, name: String, everyone: bool, cx: &mut Cx<Shown>) {
        let authd = self.store.get().computer().authd.clone();
        let ask = Ask::Everyone { name: name.clone(), everyone };
        self.asked.insert(name.clone());
        cx.announce(t!("shared-asks"));
        cx.spawn(drives::ask_at(authd, ask), move |done| DrivesCommand::Done(name, done));
    }

    /// The rows of the drives that are for everyone: those that are here by
    /// their names, and the others by their numbers.
    fn everyones(&self) -> Vec<Folder<DrivesCommand>> {
        let here = self.drives.all().iter().filter(|drive| drive.is_everyones() == Some(true));
        let mut rows: Vec<_> = here
            .map(|drive| {
                let name = drive.said.called().to_owned();
                Folder {
                    why: self.asked.contains(&name).then(|| t!("asking")),
                    icon: drive.icon(),
                    name: drive.words(),
                    said: vec![t!("drives-all-change")],
                    acts: vec![(t!("drives-take-back"), DrivesCommand::TakeBack(name.clone()))],
                    key: name,
                }
            })
            .collect();
        let is_here = |number: &str| {
            self.drives.all().iter().any(|drive| drive.said.number.as_deref() == Some(number))
        };
        let numbers = self.store.get().value(EVERYONE);
        let away = numbers.as_array().into_iter().flatten().filter_map(Value::as_str);
        rows.extend(away.filter(|number| !is_here(number)).map(|number| Folder {
            key: format!("number/{number}"),
            icon: "drive-removable-media-usb",
            name: t!("drives-number", number = number),
            said: vec![t!("drives-away")],
            acts: vec![(t!("drives-take-back"), DrivesCommand::TakeBack(String::new()))],
            why: Some(t!("drives-plug-in")),
        }));
        rows
    }

    /// The drives that can be opened to everyone and are not.
    fn others(&self) -> impl Iterator<Item = &Drive> {
        self.drives.all().iter().filter(|drive| {
            drive.is_everyones() == Some(false) && !self.asked.contains(drive.said.called())
        })
    }

    fn to_add(&self) -> ContextMenu<DrivesCommand> {
        ContextMenu::untitled(|entries| {
            for drive in self.others() {
                let name = drive.said.called().to_owned();
                entries.push(item(DrivesCommand::Open(name, drive.words())));
            }
        })
    }
}

impl Component for Shown {
    type Command = DrivesCommand;

    fn view(&self) -> Element<DrivesCommand> {
        let trouble = self.trouble.clone().map(|why| {
            let bar = info_bar(InfoKind::Error, why).command(DrivesCommand::Dismiss);
            bar.into_element().key("trouble")
        });
        let never = row![
            decorative("shield").width(Length::Fixed(18.0)).height(Length::Fixed(18.0)),
            text(t!("drives-never")).width(Length::Fill),
        ];
        let never = Ground::Edge.under(never.spacing(12.0).align(Align::Center).padding(12.0));
        let rows = self.everyones();
        let add = match self.others().next() {
            Some(_) => row![menu_button(t!("drives-add"), self.to_add())].into_element(),
            None => text(t!("drives-none-to-add")).caption().into_element(),
        };
        let everyone = col![
            section(t!("drives-everyone")),
            text(t!("drives-yours")).caption(),
            (!rows.is_empty()).then(|| listed(rows, 1)),
            add.key("add"),
        ];
        col![trouble, never.max_width(super::folders::LIST), everyone.spacing(12.0)]
            .spacing(Space::Unrelated)
            .into_element()
    }

    fn subscriptions(&self) -> Subscriptions<DrivesCommand> {
        subscriptions![self.drives.news(DrivesCommand::News)]
    }

    fn run(&mut self, command: DrivesCommand, cx: &mut Cx<Shown>) {
        match command {
            DrivesCommand::News(news) => {
                self.drives.hear(news);
            }
            DrivesCommand::Open(name, _) => self.ask(name, true, cx),
            DrivesCommand::TakeBack(name) => self.ask(name, false, cx),
            DrivesCommand::Done(name, done) => {
                self.asked.remove(&name);
                if let Err(why) = done
                    && why != Refused::Canceled
                {
                    let words = self.drives.get(&name).map(Drive::words);
                    let words = words.unwrap_or_else(|| Text::data(&name));
                    self.trouble = Some(drives::refused(&why, words));
                }
            }
            DrivesCommand::Dismiss => self.trouble = None,
        }
    }
}
