// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page "Bring in photos": the photos on a phone or a camera by day,
//! which of them to bring in, and where to.
//!
//! A pane at [`Where::Photos`](file_kit::places::Where::Photos) has one.
//! Which photos are new and what the job is, file-kit's
//! [`photos`](file_kit::photos) says; here is what a person sees of that
//! and chooses. What the window does for the page, from asking the phone to
//! asking docd, is in `acts/photos.rs`.
//!
//! When photos that came in still show as new, look at what docd's job
//! wrote to the ledger (`~/.local/state/files/ledgers/photos`).

mod command;
mod goal;
mod page;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use dukui::Visible;
use dukui::prelude::*;
use dukui::subscription::{self, Subscription};
use file_kit::names::Name;
use file_kit::phones::{Look, Phones};
use file_kit::photos::{self, Before, Goal, Photos};
use file_kit::pictures::Wanted;
use file_work::phones::Phone;
use file_work::said::Why;

use crate::commands::AtlasCommand;
use crate::common::Common;
use crate::pane::PaneId;
pub use command::PhotosCommand;
pub use goal::{Habits, Size, make};
pub use page::page;

/// How far the photos were looked for.
#[derive(Clone, Debug, PartialEq)]
enum Looking {
    /// Not at all, or on.
    GoesOn,
    /// All were found.
    Done,
    /// All but so many files, which the phone could not read.
    AllBut(u64),
    /// The rest was not.
    Failed(Why),
}

/// The page of one pane.
pub struct BringIn {
    /// The folder of the phone.
    path: String,
    /// The phone, while it is there.
    phone: Option<Phone>,
    /// What came in before, once that was read.
    before: Option<Arc<Before>>,
    photos: Photos,
    looking: Looking,
    /// Which look at the photos this is: one that is asked for again, or for
    /// a phone that came back, is another.
    turn: u32,
    /// Never remembered, and for one round alone: what deletes is chosen
    /// each time.
    delete_after: bool,
    /// Whether photos are being brought in.
    brings: bool,
    /// The folder that some were brought into from here.
    went_to: Option<String>,
    trouble: Option<Text>,
    /// The photos on the screen, and those that come next.
    seen: Option<Visible<Name>>,
}

impl BringIn {
    /// The photos on the phone with the folder `path`.
    #[must_use]
    pub fn new(path: &str, common: &Common) -> BringIn {
        let mut page = BringIn {
            path: path.to_owned(),
            phone: None,
            before: None,
            photos: Photos::new("", Before::default()),
            looking: Looking::GoesOn,
            turn: 0,
            delete_after: false,
            brings: false,
            went_to: None,
            trouble: None,
            seen: None,
        };
        page.follow(common);
        page
    }

    /// The folder of the phone.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Takes in how the phone is now. One that was locked and shows its
    /// files, or came back, is looked at from the start.
    pub fn follow(&mut self, common: &Common) {
        let was_open = self.is_open();
        self.phone = common.phone(&self.path).cloned();
        if self.is_open() && !was_open {
            self.look_again();
        }
    }

    /// Whether the phone is there and shows its files.
    fn is_open(&self) -> bool {
        self.phone.as_ref().is_some_and(|phone| phone.is_open)
    }

    /// Looks for the photos from the start.
    pub fn look_again(&mut self) {
        let known_by = self.phone.as_ref().map_or("", |phone| &phone.known_by);
        let before = self.before.as_deref().cloned().unwrap_or_default();
        let shows_all = self.photos.shows_all();
        self.photos = Photos::new(known_by, before);
        self.photos.show_all(shows_all);
        self.looking = Looking::GoesOn;
        self.turn += 1;
    }

    /// The look for photos, while there is one, for the pane `id`.
    #[must_use]
    pub fn looks(&self, id: PaneId, phones: &Phones) -> Option<Subscription<AtlasCommand>> {
        // What is new is not known before the ledger was read.
        let goes_on = self.before.is_some() && self.looking == Looking::GoesOn;
        (self.is_open() && goes_on).then(|| {
            let (phones, path) = (phones.clone(), self.path.clone());
            let name = ("atlas.photos", id, self.turn);
            subscription::stream(name, move || phones.photos(&path))
                .map(move |look| AtlasCommand::Photos(id, PhotosCommand::Look(look)))
        })
    }

    /// The phone told something of its photos.
    pub fn looked(&mut self, look: Look) {
        match look {
            Look::Found(photos) => self.photos.add(photos),
            Look::Done => self.looking = Looking::Done,
            Look::AllBut(unread) => self.looking = Looking::AllBut(unread),
            Look::Failed(why) => self.looking = Looking::Failed(why),
        }
    }

    /// Takes in what came in before, as the ledger has it now.
    pub fn came(&mut self, before: Arc<Before>) {
        self.photos.came(before.as_ref().clone());
        self.before = Some(before);
    }

    /// The photos.
    #[must_use]
    pub fn photos(&self) -> &Photos {
        &self.photos
    }

    /// The photos, of which others are to be chosen or to show.
    pub fn photos_mut(&mut self) -> &mut Photos {
        &mut self.photos
    }

    /// These photos are on the screen now.
    pub fn sees(&mut self, seen: Visible<Name>) {
        self.seen = Some(seen);
    }

    /// The pictures of the photos on the screen, each `width` points wide,
    /// and then of those that come next as the person scrolls.
    pub fn wanted(&self, width: f64) -> impl Iterator<Item = Wanted> {
        let keys = self.seen.iter().flat_map(|seen| seen.keys().iter().chain(seen.ahead()));
        let shots = keys.filter_map(|key| self.photos.get(key));
        shots.map(move |shot| Wanted::of_photo(&shot.photo, width))
    }

    /// Whether each photo goes from the phone once it was read back here.
    pub fn delete_after(&mut self, delete: bool) {
        self.delete_after = delete;
    }

    /// The work that brings in what is chosen, asked for at `now`, in
    /// seconds from 1970.
    pub fn begin(&mut self, habits: &Habits, common: &Common, now: i64) -> Option<photos::BringIn> {
        let goal = Goal {
            folder: habits.folder(common.places()),
            folders: habits.folders,
            delete_after: self.delete_after,
            check: false,
        };
        let work = self.photos.bring_in(&goal, now)?;
        self.trouble = None;
        self.brings = true;
        self.went_to = Some(goal.folder);
        Some(work)
    }

    /// The folders for the photos were not made, because of `why`.
    pub fn failed(&mut self, why: &str) {
        self.brings = false;
        self.trouble = Some(t!("atlas-photos-no-folder", why = why));
    }

    /// The work ended.
    pub fn ended(&mut self) {
        self.brings = false;
        self.delete_after = false;
    }

    /// Why `command` cannot be done now.
    #[must_use]
    pub fn refusal(&self, command: &PhotosCommand, common: &Common) -> Option<Text> {
        match command {
            // What comes in is new until it is there.
            PhotosCommand::BringIn(_) if self.brings || common.is_worked_on(&self.path) => {
                Some(t!("atlas-photos-under-way"))
            }
            PhotosCommand::BringIn(0) => Some(t!("atlas-photos-none-chosen")),
            _ => None,
        }
    }
}
