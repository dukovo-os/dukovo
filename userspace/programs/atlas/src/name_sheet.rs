// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The small sheet with one field: the name of a favorite or a drive, and
//! the pattern that chooses files by their names.

use dukui::prelude::*;
use file_kit::names::Name;
use file_kit::settings::Change;
use file_work::drives::{Ask, NAME_MAX};
use settings_file::files::{Kept, is_name};

use crate::commands::{AtlasCommand, OnSheet};
use crate::common::CommonCommand;
use crate::window::Atlas;

/// The sheet while it is open.
#[derive(Clone, Debug, PartialEq)]
pub struct NameSheet {
    /// What the name is for.
    pub names: Names,
    /// What is typed.
    pub text: String,
}

/// What a name is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Names {
    /// The favorite with this path.
    Favorite(String),
    /// The drive with this name.
    Drive(String),
    /// Choosing the rows that fit. These were chosen before.
    Choose(Vec<Name>),
    /// This search, which is to be kept.
    Keep(Kept),
    /// The search that is kept with this name.
    Search(String),
    /// The place on another computer with this path.
    Place(String),
}

impl NameSheet {
    /// The name of the field, for the focus.
    pub const FIELD: &'static str = "atlas.name-sheet";

    /// The sheet for `names`, with `text` in the field.
    #[must_use]
    pub fn new(names: Names, text: String) -> NameSheet {
        NameSheet { names, text }
    }

    /// Whether Enter does something with what is typed.
    fn is_ready(&self) -> bool {
        match self.names {
            // Without a name a favorite has its folder's again, and a place
            // that of its share.
            Names::Favorite(_) | Names::Place(_) => true,
            Names::Drive(_) => (1..=NAME_MAX).contains(&self.text.trim().len()),
            Names::Choose(_) => !self.text.trim().is_empty(),
            Names::Keep(_) | Names::Search(_) => is_name(self.text.trim()),
        }
    }

    /// The sheet's window.
    #[must_use]
    pub fn dialog(&self) -> Dialog<AtlasCommand> {
        let (title, below) = match &self.names {
            Names::Favorite(_) => (t!("atlas-name-favorite"), Some(t!("atlas-name-favorite-here"))),
            Names::Drive(_) => (t!("atlas-name-drive"), None),
            Names::Choose(_) => (t!("atlas-choose-by-name"), Some(t!("atlas-choose-example"))),
            Names::Keep(_) => (t!("atlas-keep-search"), Some(t!("atlas-keep-search-where"))),
            Names::Search(_) => (t!("atlas-name-search"), None),
            Names::Place(_) => (t!("atlas-name-place"), Some(t!("atlas-name-place-here"))),
        };
        let done = AtlasCommand::Sheet(OnSheet::Done);
        let field = text_field(&self.text, |text| AtlasCommand::Sheet(OnSheet::Typed(text)))
            .selected()
            .on_submit(done.clone())
            .into_element()
            .id(NameSheet::FIELD)
            .accessible_name(title.clone())
            .width(Length::Fill);
        let below = below.map(|below| text(below).caption());
        dialog(col![text(title).heading(), field, below].spacing(Space::Related))
            .button(done)
            .on_cancel(AtlasCommand::Sheet(OnSheet::Leave))
    }
}

impl Atlas {
    /// Something was done in the sheet with one field.
    pub(crate) fn named(&mut self, said: OnSheet, sheet: NameSheet, cx: &mut Cx<Atlas>) {
        match (said, sheet.names) {
            (OnSheet::Typed(text), names) => {
                if let Names::Choose(_) = names {
                    self.choose_fitting(&text);
                }
                self.sheet = Some(crate::window::Sheet::Name(NameSheet { names, text }));
            }
            (OnSheet::Leave, Names::Choose(before)) => {
                self.halves_mut().used_mut().chosen_mut().select_keys(before);
            }
            (OnSheet::Leave, _) | (OnSheet::Done, Names::Choose(_)) => {}
            (OnSheet::Done, Names::Favorite(path)) => {
                let name = Some(sheet.text.trim().to_owned()).filter(|name| !name.is_empty());
                let change = Change::NameFavorite { path, name };
                cx.send(&self.common, CommonCommand::Change(change));
            }
            (OnSheet::Done, Names::Keep(search)) => {
                let search = Kept { name: sheet.text.trim().to_owned(), ..search };
                cx.send(&self.common, CommonCommand::Change(Change::KeepSearch(search)));
            }
            (OnSheet::Done, Names::Search(from)) => {
                let to = sheet.text.trim().to_owned();
                cx.send(&self.common, CommonCommand::Change(Change::NameSearch { from, to }));
            }
            (OnSheet::Done, Names::Place(path)) => {
                let name = Some(sheet.text.trim().to_owned()).filter(|name| !name.is_empty());
                self.name_place(path, name, cx);
            }
            (OnSheet::Done, Names::Drive(name)) => {
                let to = sheet.text.trim().to_owned();
                if to != name {
                    self.ask_drive(Ask::Rename { name, to }, cx);
                }
            }
        }
    }

    /// Chooses the rows whose names fit `pattern`, and no others.
    fn choose_fitting(&mut self, pattern: &str) {
        let after = self.working.last();
        let pane = self.halves_mut().used_mut();
        pane.chose(after);
        let fitting = pane.rows().map_or_default(|rows| rows.fitting(pattern));
        pane.chosen_mut().select_keys(fitting);
    }

    /// Whether the sheet that is open takes Enter.
    pub(crate) fn sheet_is_ready(&self) -> bool {
        match &self.sheet {
            Some(crate::window::Sheet::Name(sheet)) => sheet.is_ready(),
            Some(crate::window::Sheet::Rename(sheet)) => sheet.is_ready(),
            _ => true,
        }
    }
}
