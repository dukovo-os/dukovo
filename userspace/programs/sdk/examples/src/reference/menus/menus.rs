// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The menu bar, context menu and popup buttons of a photo viewer.

use dukui::access::Role;
use dukui::menu::{ContextMenu, Entry, IntoEntries, Menu, MenuBar, PopupButton};
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{context_menu, menu, menu_bar, submenu};

use crate::shown;

#[derive(CommandArg, Clone, Copy, Debug, PartialEq)]
enum PhotoOrder {
    Date,
    Name,
}

#[derive(Default)]
struct Viewer {
    photos: u32,
    captions: bool,
    order: Option<PhotoOrder>,
}

#[derive(Commands)]
enum ViewerCommand {
    /// Imports a photo.
    Import,
    /// Shows or hides the captions.
    #[command(view)]
    Captions(bool),
    /// Sorts the photos.
    #[command(view)]
    Order(PhotoOrder),
    /// Removes the last photo.
    Remove,
}

impl Component for Viewer {
    type Command = ViewerCommand;

    fn view(&self) -> Element<ViewerCommand> {
        col![
            self.bar(),
            col![
                text(t!("viewer-count", count = self.photos)).context_menu(Self::photo_menu),
                row![self.add_button(), self.more_button()].spacing(Space::Related),
            ]
            .spacing(Space::Related)
            .padding(Space::Margin),
        ]
    }

    fn run(&mut self, command: ViewerCommand, _cx: &mut Cx<Self>) {
        match command {
            ViewerCommand::Import => self.photos += 1,
            ViewerCommand::Captions(shown) => self.captions = shown,
            ViewerCommand::Order(order) => self.order = Some(order),
            ViewerCommand::Remove => self.photos = self.photos.saturating_sub(1),
        }
    }
}

impl Viewer {
    // ANCHOR: menu_bar
    // ANCHOR: MenuBar
    // ANCHOR: menu
    fn bar(&self) -> MenuBar<ViewerCommand> {
        menu_bar![
            self.file_menu(),
            dukui::menu::view![check_item(self.captions, ViewerCommand::Captions)],
        ]
    }
    // ANCHOR_END: menu
    // ANCHOR_END: MenuBar
    // ANCHOR_END: menu_bar

    // ANCHOR: Menu
    // ANCHOR: Entry
    fn file_menu(&self) -> Menu<ViewerCommand> {
        menu![t!("viewer-photo"), import_entry(), self.sort_menu()]
    }
    // ANCHOR_END: Entry
    // ANCHOR_END: Menu

    // ANCHOR: submenu
    // ANCHOR: IntoEntries
    fn sort_menu(&self) -> impl IntoEntries<ViewerCommand> + use<> {
        submenu![t!("viewer-sort"), sort_items(self.order.unwrap_or(PhotoOrder::Date))]
    }
    // ANCHOR_END: IntoEntries
    // ANCHOR_END: submenu

    // ANCHOR: context_menu
    // ANCHOR: ContextMenu
    fn photo_menu(&self) -> ContextMenu<ViewerCommand> {
        context_menu![
            item(ViewerCommand::Import),
            separator(),
            (self.photos > 0).then(|| item(ViewerCommand::Remove)),
        ]
    }
    // ANCHOR_END: ContextMenu
    // ANCHOR_END: context_menu

    // ANCHOR: menu_button
    // ANCHOR: PopupButton
    fn more_button(&self) -> PopupButton<ViewerCommand> {
        menu_button(t!("viewer-more"), Self::photo_menu)
    }
    // ANCHOR_END: PopupButton
    // ANCHOR_END: menu_button

    // ANCHOR: split_button
    fn add_button(&self) -> PopupButton<ViewerCommand> {
        split_button(ViewerCommand::Import, Self::photo_menu)
    }
    // ANCHOR_END: split_button
}

fn import_entry() -> Entry<ViewerCommand> {
    item(ViewerCommand::Import)
}

// ANCHOR: radio_items
fn sort_items(order: PhotoOrder) -> impl IntoEntries<ViewerCommand> {
    radio_items(order, ViewerCommand::Order)
}
// ANCHOR_END: radio_items

#[dukui::preview]
fn menu_bar_picture() -> App {
    shown(Viewer::default, 360.0, 200.0)
}

#[dukui::preview]
fn split_button_picture() -> App {
    shown(Viewer::default, 360.0, 200.0)
}

#[dukui::preview]
fn menu_button_picture() -> App {
    shown(Viewer::default, 360.0, 200.0)
}

#[test]
fn the_menus_reach_the_commands() {
    let mut app = TestApp::showing(Viewer::default());
    app.click(Role::MenuItem, "Photo");
    app.click(Role::MenuItem, "Import photo");
    app.expect(Role::Label, "1 photo");
    app.right_click(Role::Label, "1 photo");
    app.click(Role::MenuItem, "Remove photo");
    app.expect(Role::Label, "No photos");
}
