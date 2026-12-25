// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desk does for the person's phones and cameras: it follows which
//! there are, has their photos counted, and sends the notifications that
//! [`files::phones`](crate::files::phones) makes, or opens Atlas for one.

use dukui::prelude::*;
use dukui::subscription::{Subscription, stream};
use file_kit::phones::words::Counted;
use file_kit::phones::{News, Phones};

use super::work::ask;
use super::{Desk, DeskCommand, Follows};
use crate::desktop_files::DesktopFiles;
use crate::files::phones::{Watch, count};
use crate::notes::Notes;

/// What reaches the desk of the phones.
#[derive(Clone, Debug, PartialEq)]
pub enum PhonesCommand {
    /// These are there now.
    Heard(News),
    /// The photos on the phone at this path were counted, or could not be.
    Counted(String, Option<Counted>),
    /// The person waited for long enough to be told of one.
    Due,
}

/// The phones as the desk knows them.
#[derive(Debug)]
pub(super) struct AllPhones {
    phones: Phones,
    watch: Watch,
}

impl AllPhones {
    /// Those of the person with the number `uid`.
    pub(super) fn new(uid: u32) -> AllPhones {
        AllPhones { phones: Phones::of(uid), watch: Watch::default() }
    }
}

impl Desk {
    pub(super) fn phones_command(&mut self, command: PhonesCommand, cx: &mut ModelCx<Desk>) {
        let chosen = Shared::<DesktopFiles>::of_app().get().settings().get().drives.phone;
        let chosen = Shared::<Notes>::of_app().get().now_for(chosen);
        let watch = &mut self.phones.watch;
        let asks = match command {
            PhonesCommand::Heard(news) => watch.hears(news, chosen, self.now),
            PhonesCommand::Counted(path, counted) => {
                watch.counted(&path, counted, chosen, self.now)
            }
            PhonesCommand::Due => watch.look(chosen, self.now),
        };
        ask(asks.requests, cx);
        for opens in asks.opens {
            self.open_by_itself(opens, cx);
        }
        for phone in self.phones.watch.to_count() {
            let (phones, home) = (self.phones.phones.clone(), self.places.home.clone());
            let path = phone.path.clone();
            let counted = async move { count(phones, phone, &home).await };
            let key = ("photos", path.clone());
            let command = move |counted| PhonesCommand::Counted(path.clone(), counted);
            cx.spawn(counted, move |counted| DeskCommand::Phones(command(counted))).replacing(key);
        }
    }

    /// What the desk follows for the phones: which there are, and when the
    /// person waited for long enough.
    pub(super) fn phones_subscriptions(&self) -> [Option<Subscription<DeskCommand>>; 2] {
        let phones = self.phones.phones.clone();
        let there = (self.follows == Follows::TheSystem).then(|| {
            let there = stream("phones", move || phones.follow());
            there.map(|news| DeskCommand::Phones(PhonesCommand::Heard(news)))
        });
        let due = self.phones.watch.due().map(|due| {
            let due = self.clock.time_of(due, self.now);
            at(due, |_| DeskCommand::Phones(PhonesCommand::Due)).in_background()
        });
        [there, due]
    }
}
