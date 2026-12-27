// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Atlas remembers of its windows from one day to the next: which
//! parts of them show, and how wide the columns are. What a person chooses
//! about files is in their settings (files.json(5)), and how each folder is
//! shown in file-kit's views.

use std::collections::BTreeMap;

use dukui::prelude::*;
use file_kit::order::Column;

use crate::bring_in::Habits;

/// What is remembered.
#[derive(Stored, Clone, Debug, PartialEq)]
#[stored(name = "windows")]
pub struct Kept {
    /// Whether the sidebar shows.
    pub sidebar: bool,
    /// Whether the pane with details shows.
    pub details: bool,
    /// Whether the pane with the preview shows.
    pub preview: bool,
    /// Whether the row of recent files above the home folder shows.
    pub home_row: bool,
    /// Whether the line for somebody who is new here was read.
    pub greeted: bool,
    /// The groups of the sidebar that are folded, by their names.
    pub folded: Vec<String>,
    /// The folders in the home that the person has seen, by their paths:
    /// others are new. None until the home was read for the first time.
    pub known: Option<Vec<String>>,
    /// How wide the columns are that were made wider or narrower, by their
    /// names.
    pub widths: BTreeMap<String, f64>,
    /// How photos are brought in.
    pub photos: Habits,
}

impl Default for Kept {
    fn default() -> Kept {
        Kept {
            sidebar: true,
            details: true,
            preview: false,
            home_row: true,
            greeted: false,
            folded: Vec::new(),
            known: None,
            widths: BTreeMap::new(),
            photos: Habits::default(),
        }
    }
}

/// What changes in what is remembered.
#[derive(Commands)]
#[commands(prefix = "atlas-kept", model = Kept)]
pub enum KeptCommand {
    /// The sidebar is to show, or not.
    #[command(internal)]
    Sidebar(bool),
    /// The pane with details is to show, or not.
    #[command(internal)]
    Details(bool),
    /// The pane with the preview is to show, or not.
    #[command(internal)]
    Preview(bool),
    /// The row above the home folder is to show, or not.
    #[command(internal)]
    HomeRow(bool),
    /// The line for somebody new was read.
    #[command(internal)]
    Greeted,
    /// The groups of the sidebar that are folded.
    #[command(internal)]
    Folded(Vec<String>),
    /// These folders in the home were seen.
    #[command(internal)]
    Known(Vec<String>),
    /// These columns have these widths.
    #[command(internal)]
    Widths(Vec<(Column, f64)>),
    /// The columns have the widths they had at first.
    #[command(internal)]
    WidthsBack,
    /// Photos are brought in like this.
    #[command(internal)]
    Photos(Habits),
}

impl Kept {
    /// How wide `column` was made, if somebody did.
    #[must_use]
    pub fn width(&self, column: Column) -> Option<f64> {
        self.widths.get(name(column)).copied()
    }
}

impl Model for Kept {
    type Command = KeptCommand;

    fn run(&mut self, command: KeptCommand, _cx: &mut ModelCx<Kept>) {
        match command {
            KeptCommand::Sidebar(show) => self.sidebar = show,
            KeptCommand::Details(show) => self.details = show,
            KeptCommand::Preview(show) => self.preview = show,
            KeptCommand::HomeRow(show) => self.home_row = show,
            KeptCommand::Greeted => self.greeted = true,
            KeptCommand::Folded(groups) => self.folded = groups,
            KeptCommand::Known(folders) => {
                let known = self.known.get_or_insert_default();
                known.extend(folders);
                known.sort();
                known.dedup();
            }
            KeptCommand::Widths(widths) => {
                self.widths.extend(widths.iter().map(|&(column, px)| (name(column).into(), px)));
            }
            KeptCommand::WidthsBack => self.widths.clear(),
            KeptCommand::Photos(habits) => self.photos = habits,
        }
    }
}

/// The name of a column in the file, which never changes.
fn name(column: Column) -> &'static str {
    match column {
        Column::Name => "name",
        Column::Changed => "changed",
        Column::Made => "made",
        Column::Kind => "kind",
        Column::Size => "size",
        Column::Owner => "owner",
        Column::Rights => "rights",
        Column::Ending => "ending",
        Column::Deleted => "deleted",
        Column::From => "from",
        Column::Goes => "goes",
        Column::Best => "best",
        Column::Folder => "folder",
        Column::Opened => "opened",
    }
}
