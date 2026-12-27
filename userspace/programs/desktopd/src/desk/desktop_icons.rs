// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desk does for the icons on the desktop: which there are, what
//! is written when they change, and what of the picture behind them is
//! bright.

use dukui::layout::Rect;
use dukui::prelude::*;
use dukui::shell::{How, ScreenId};
use serde_json::Value;
use settings_file::desktop::{IconScreens, Icons, Item, Sort};

use super::{Desk, DeskCommand};
use crate::desktop_icons::Id;
use crate::desktop_icons::edit::Change;
use crate::icons::Side;
use crate::menus::IconsAct;
use crate::preferences::Pins;

/// What the person does on the desktop that the desk carries out.
#[derive(Clone, Debug, PartialEq)]
pub enum DesktopCommand {
    /// Change the list of the icons.
    Change(Change),
    /// Show the icons, or not.
    Show(bool),
    /// Have the icons this large.
    Size(u32),
    /// Have a dropped icon go to a cell, or not.
    Grid(bool),
    /// Keep the icons in order with no gaps, or not.
    Arrange(bool),
    /// Put the icons in this order once.
    Sort(Sort),
    /// Open these apps.
    Open(Vec<String>),
    /// Pin these apps.
    Pin(Pins, Vec<String>),
}

impl DesktopCommand {
    /// What the desk does for a line of a menu; none for one that only the
    /// desktop can do.
    #[must_use]
    pub fn of(act: IconsAct) -> Option<DesktopCommand> {
        Some(match act {
            IconsAct::Open(ids) => DesktopCommand::Open(apps_of(&ids)),
            IconsAct::Add(launcher) => {
                DesktopCommand::Change(Change::Add { launcher, at: None, before: None })
            }
            IconsAct::Remove(ids) => DesktopCommand::Change(Change::Remove(ids, Vec::new())),
            IconsAct::Pin(pins, ids) => DesktopCommand::Pin(pins, ids),
            IconsAct::Size(size) => DesktopCommand::Size(size),
            IconsAct::Grid(on) => DesktopCommand::Grid(on),
            IconsAct::Arrange(on) => DesktopCommand::Arrange(on),
            IconsAct::Show(on) => DesktopCommand::Show(on),
            IconsAct::Sort(sort) => DesktopCommand::Sort(sort),
            IconsAct::Rename(_)
            | IconsAct::Details(_)
            | IconsAct::Files(_)
            | IconsAct::Atlas(..)
            | IconsAct::Eject(_)
            | IconsAct::AddDialog => return None,
        })
    }
}

/// The launchers of the apps among `ids`.
fn apps_of(ids: &[Id]) -> Vec<String> {
    ids.iter().filter_map(|id| id.app().map(str::to_owned)).collect()
}

/// An icon that is on the desktop and whose app is there.
#[derive(Clone, Debug, PartialEq)]
pub struct DesktopItem {
    /// As the settings have it.
    pub item: Item,
    /// The name under it: the person's, or the app's.
    pub name: String,
}

impl Desk {
    /// The settings of the icons.
    #[must_use]
    pub fn icon_settings(&self) -> &Icons {
        &self.settings().icons
    }

    /// The icons whose apps are there, in the list's order.
    #[must_use]
    pub fn desktop_items(&self) -> Vec<DesktopItem> {
        let items = self.icon_settings().items.iter();
        items
            .filter_map(|item| {
                let app = self.apps().get(&item.launcher)?;
                let name = item.name.clone().unwrap_or_else(|| app.launcher.name.clone());
                Some(DesktopItem { item: item.clone(), name })
            })
            .collect()
    }

    /// The apps that the menus list and whose names hold `typed`, each by
    /// its ID and name, in the order of their names.
    #[must_use]
    pub fn apps_named(&self, typed: &str) -> Vec<(String, String)> {
        let typed = self.language.plain(typed);
        let apps = self.apps.listed().map(|app| &app.launcher);
        let found = apps.filter(|app| self.language.plain(&app.name).contains(&typed));
        let mut found: Vec<(String, String)> =
            found.map(|app| (app.id.clone(), app.name.clone())).collect();
        found.sort_by_cached_key(|(_, name)| self.language.sort_key(name));
        found
    }

    /// Whether `screen` shows icons.
    #[must_use]
    pub fn icons_on(&self, screen: ScreenId) -> bool {
        let icons = self.icon_settings();
        icons.show && (icons.screens == IconScreens::All || self.main_screen() == Some(screen))
    }

    /// The screen whose desktop takes the keyboard when it is asked for on
    /// `screen`: that one, or the one that shows the icons if it has none.
    #[must_use]
    pub fn keyboard_desktop(&self, screen: ScreenId) -> ScreenId {
        if self.icons_on(screen) {
            return screen;
        }
        self.main_screen().filter(|&main| self.icons_on(main)).unwrap_or(screen)
    }

    /// Whether the picture behind the windows of `screen` is too bright for
    /// white letters anywhere under `rect`, in the screen's points.
    #[must_use]
    pub fn bright_under(&self, screen: ScreenId, rect: Rect) -> bool {
        let Some((its, size)) = self.brightness(screen).zip(self.screen(screen)) else {
            return false;
        };
        let (width, height) =
            (f64::from(size.size.width.max(1)), f64::from(size.size.height.max(1)));
        let share = Rect::new(
            dukui::layout::Point::new(rect.origin.x / width, rect.origin.y / height),
            dukui::layout::Size::new(rect.size.width / width, rect.size.height / height),
        );
        its.light.bright(share)
    }

    pub(super) fn desktop_command(&mut self, command: DesktopCommand, cx: &mut ModelCx<Desk>) {
        let done = match command {
            DesktopCommand::Change(change) => self.change_icons(change),
            DesktopCommand::Show(on) => self.preferences.set_icons("show", Value::from(on)),
            DesktopCommand::Size(size) => self.preferences.set_icons("size", Value::from(size)),
            DesktopCommand::Grid(on) => self.preferences.set_icons("grid", Value::from(on)),
            DesktopCommand::Arrange(on) => self.preferences.set_icons("arrange", Value::from(on)),
            DesktopCommand::Sort(sort) => self.sort_icons(sort),
            DesktopCommand::Open(apps) => {
                for app in apps {
                    self.start_app(&app, None, None, How::Person, "", cx);
                }
                Ok(())
            }
            DesktopCommand::Pin(pins, ids) => {
                ids.iter().try_for_each(|id| self.preferences.pin(pins, id))
            }
        };
        self.changed(done, cx);
        self.draw_desktop(cx);
    }

    /// Does `change` to the list of the apps, and to the switches of what
    /// else is there.
    fn change_icons(&mut self, change: Change) -> Result<(), Text> {
        let (ids, on) = match &change {
            Change::Remove(ids, _) => (&ids[..], false),
            Change::PutBack(_, ids) => (&ids[..], true),
            _ => (&[][..], true),
        };
        for key in ids.iter().filter_map(Id::switch) {
            self.preferences.set_icons(key, Value::from(on))?;
        }
        self.preferences.change_icons(change)
    }

    /// Puts the icons in the order `sort`, once, and keeps the word. Files
    /// are read in that order from then on.
    fn sort_icons(&mut self, sort: Sort) -> Result<(), Text> {
        let mut items = self.desktop_items();
        items.sort_by_cached_key(|icon| {
            // By kind the system's own apps come first.
            let bundles = sort == Sort::Kind
                && self.apps().get(&icon.item.launcher).is_some_and(|app| !app.systems);
            (bundles, self.language.sort_key(&icon.name))
        });
        let order = items.into_iter().map(|icon| icon.item.launcher).collect();
        self.preferences.change_icons(Change::Order(order))?;
        self.preferences.set_icons("sort", Value::from(sort.word()))
    }

    /// Has the icons of the desktop drawn at their size.
    pub(super) fn draw_desktop(&mut self, cx: &mut ModelCx<Desk>) {
        let size = u16::try_from(self.icon_settings().size).unwrap_or(u16::MAX);
        let ids: Vec<String> =
            self.icon_settings().items.iter().map(|item| item.launcher.clone()).collect();
        if let Some(work) = self.icons.stand(&ids, Side::Desktop(size), &self.places.bundled) {
            cx.spawn_blocking(|| work.draw(), DeskCommand::Icons);
        }
    }
}
