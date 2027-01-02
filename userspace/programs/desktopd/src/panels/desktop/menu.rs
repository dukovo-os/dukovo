// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The menus of the desktop, each made as it opens.

use std::sync::Arc;

use dukui::menu;
use dukui::prelude::*;
use file_kit::kinds;
use file_kit::list::Item;
use file_kit::menus::Around;
use file_kit::paste::Pasting;
use file_kit::places::Where;
use file_kit::views::{self, View};

use super::{Desktop, DesktopCommand};
use crate::desk::Desk;
use crate::desktop_files::DesktopFiles;
use file_kit::folder_lines::keep_offered;

use crate::desktop_icons::Id;
use crate::menus::{self, desktop::of_chosen};
use crate::panels::lines;

impl Desktop {
    /// What `make` makes of what is around in the Desktop folder, for the
    /// files `chosen`.
    pub(super) fn around<T>(
        &self,
        desk: &Desk,
        files: &DesktopFiles,
        chosen: &[Arc<Item>],
        make: impl FnOnce(&Around<'_>) -> T,
    ) -> T {
        let at = Where::Folder(files.folder());
        let first = views::first(&at, files.settings().get(), files.places());
        let view = View { order: files.order(desk.icon_settings().sort), ..first };
        let goals = files.goals();
        let mut openers = files.openers().of_menu(chosen.iter().map(|item| kinds_of(item)));
        let folder = files.folder();
        let paths = || chosen.iter().map(|item| (item.path(&folder), item.is_folder()));
        keep_offered(&mut openers, paths, files.places().home());
        make(&Around {
            chosen,
            openers: &openers,
            rows: self.folder.as_ref().map_or(0, |folder| folder.keys().len()),
            pasting: Pasting::now(),
            undo: files.back().undo.as_ref(),
            redo: files.back().redo.as_ref(),
            goals: &goals,
            templates: files.templates(),
            ..Around::new(files.places(), &at, &view)
        })
    }

    /// The menu of the icon of `id`, or of all that are chosen with it.
    pub(super) fn icon_menu(&self, id: &Id) -> Menu<DesktopCommand> {
        let (desk, files) = (self.desk.get(), self.files.get());
        let chosen = if self.surface.is_chosen(id) {
            self.surface.chosen(&self.icons(&desk))
        } else {
            vec![id.clone()]
        };
        let act = |line| DesktopCommand::ActOn(chosen.clone(), line);
        let items: Option<Vec<Arc<Item>>> =
            chosen.iter().map(|id| self.item(id.file()?).cloned()).collect();
        if let Some(items) = items {
            #[expect(
                clippy::redundant_closure_for_method_calls,
                reason = "the method alone is not for an Around of any lifetime"
            )]
            let menu = self.around(&desk, &files, &items, |around| around.on_desktop());
            let (row, below) = menus::desktop::of_files(&files.settings().edited(menu), &of_chosen);
            return Menu::untitled(|menu| {
                if !row.is_empty() {
                    menu.push(menu::icon_row(row.into_iter().map(act)));
                }
                lines::fill(menu, &desk, menus::keyed(below, desk.keys()), act);
            });
        }
        let entries = match &chosen[..] {
            [Id::Drive(device)] => files.drive(device).map_or_default(menus::desktop::drive),
            chosen => menus::desktop::icon(chosen, desk.apps(), desk.settings(), desk.rules()),
        };
        lines::menu(&desk, entries, act)
    }

    /// The menu of the ground between the icons.
    pub(super) fn ground_menu(&self) -> Menu<DesktopCommand> {
        let (desk, files) = (self.desk.get(), self.files.get());
        let ground = |around: Option<&Around<'_>>| {
            menus::desktop::ground(desk.apps(), desk.settings(), desk.rules(), around)
        };
        let entries = if self.folder.is_some() {
            self.around(&desk, &files, &[], |around| ground(Some(around)))
        } else {
            ground(None)
        };
        lines::menu(&desk, entries, DesktopCommand::Act)
    }
}

/// The kind of `item`, by which it opens.
fn kinds_of(item: &Item) -> kinds::Kind {
    item.kind
}
