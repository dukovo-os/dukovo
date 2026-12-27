// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files and folders from before: "Previous versions", which shows them, and
//! "Put this one back".

use dukui::Cx;
use dukui::prelude::*;
use file_kit::earlier::{self, Back, Past, Was};
use file_kit::places::Where;
use file_kit::work::{Asked, Then, words};
use file_work::plan::{Act, Item as Planned};

use crate::commands::{AtlasCommand, Said};
use crate::pane::{Left, Moments, PaneId};
use crate::programs;
use crate::properties::{Of, Properties, PropertiesPage};
use crate::questions::Question;
use crate::window::Atlas;

/// What is read of the past for a pane: where its folder can be seen, or the
/// moments of the one that shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Reads {
    Way(PaneId),
    Moments(PaneId),
}

impl Atlas {
    /// Shows what there is from before of what is chosen: a file's versions
    /// in its properties, or the folder as it was last. With nothing chosen
    /// that is the folder in use.
    pub(super) fn earlier_versions(&mut self, cx: &mut Cx<Atlas>) {
        let pane = self.used();
        let Some(folder) = pane.path().map(str::to_owned) else { return };
        let items = pane.chosen_items();
        let path = match &items[..] {
            [] => folder,
            [item] if item.is_folder() => item.path(&folder),
            [_] => {
                let of = Of::Items { folder, items };
                let window = Properties::window_at(
                    PropertiesPage::Earlier,
                    self.common.clone(),
                    of,
                    self.now,
                );
                cx.open_window(window);
                return;
            }
            _ => return,
        };
        Atlas::look_back(pane.id(), path, cx);
    }

    /// Looks for the last moment at which the folder at `path` was kept, for
    /// the pane `id` to go there.
    pub(crate) fn look_back(id: PaneId, path: String, cx: &mut Cx<Atlas>) {
        cx.spawn_blocking(
            move || earlier::moments(&path).map_err(|error| words::error(&error)),
            move |found| AtlasCommand::Pane(id, Said::Past(found)),
        )
        .latest(Reads::Way(id));
    }

    /// `found` is the past of the folder that the pane `id` is to show as it
    /// was.
    pub(crate) fn go_back_in_time(
        &mut self,
        id: PaneId,
        found: Result<Past<Was>, Text>,
        cx: &mut Cx<Atlas>,
    ) {
        match found {
            Ok(past) => match past.rows.into_iter().next() {
                Some(was) => self.go(id, Where::Earlier(was), Left::default(), cx),
                None => self.question = Some(Question::NothingEarlier(past.copies)),
            },
            Err(why) => self.trouble = Some(t!("atlas-earlier-unread", why = why)),
        }
    }

    /// Reads the past of the folders on the screen that show as they were,
    /// where that is not known yet or may be another by now.
    pub(crate) fn read_moments(&mut self, cx: &mut Cx<Atlas>) {
        for pane in self.halves_mut().iter_mut() {
            let id = pane.id();
            if let Some(was) = pane.moments_to_read() {
                // Without the moments the folder can be looked at all the
                // same, and it says itself what is wrong with it.
                cx.spawn_blocking(
                    move || Moments::read(&was).ok(),
                    move |found| AtlasCommand::Pane(id, Said::Moments(found)),
                )
                .latest(Reads::Moments(id));
            }
        }
    }

    /// Puts what is chosen in a folder as it was back into the folder as it
    /// is.
    pub(super) fn return_chosen(&self, was: &Was, cx: &mut Cx<Atlas>) {
        let things: Vec<Was> =
            self.used().chosen().keys().iter().map(|name| was.child(name)).collect();
        cx.spawn_blocking(
            move || earlier::put_back(&things).map_err(|error| words::error(&error)),
            AtlasCommand::Return,
        );
    }

    /// Does `back`, which puts versions back: first the folders that are
    /// gone, then what was in them.
    pub(crate) fn return_versions(&mut self, back: Result<Back, Text>, cx: &mut Cx<Atlas>) {
        match back {
            Err(why) => self.trouble = Some(t!("atlas-earlier-unread", why = why)),
            Ok(Back { folders, copies }) if folders.is_empty() => self.copy_back(copies, cx),
            Ok(Back { folders, copies }) => {
                let place = self.used().place().clone();
                let asked = Asked::new(&Act::MakeFolder, &folders, place);
                self.ask_for(asked.followed_by(Then::Return(copies)), folders, cx);
            }
        }
    }

    /// Asks docd for `copies` of versions in the places where they were.
    pub(super) fn copy_back(&mut self, copies: Vec<Planned>, cx: &mut Cx<Atlas>) {
        if copies.is_empty() {
            return;
        }
        let asked = Asked::returning(&copies, self.used().place().clone());
        let told = self.common.get().docd().act(Act::Copy, copies);
        self.follow_work(asked, told, cx);
    }

    /// Opens the settings where they say what is copied.
    pub(crate) fn storage_settings(&mut self) {
        self.trouble = programs::settings(programs::STORAGE_PAGE).err();
    }
}
