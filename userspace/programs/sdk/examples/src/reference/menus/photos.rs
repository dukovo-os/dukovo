// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The menu bar, context menu and popup buttons of a photo viewer.

use dukui::access::Role;
use dukui::menu::{Entry, IntoEntries, PopupButton, radio_items_of};
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::reference::roles;
use crate::shown;

#[derive(CommandArg, Clone, Copy, Debug, Default, PartialEq)]
enum PhotoOrder {
    #[default]
    Date,
    Name,
}

#[derive(Default)]
struct Viewer {
    photos: u32,
    captions: bool,
    order: PhotoOrder,
    actual_size: bool,
    /// How large the photos show, in percent.
    zoom: u32,
    /// The names of the person's albums.
    albums: Vec<String>,
    /// Which of them is shown.
    album: u32,
}

fn viewer() -> Viewer {
    Viewer { albums: vec!["Porto".to_owned(), "Garden".to_owned()], zoom: 100, ..Viewer::default() }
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
    /// Fits the photos to the window.
    #[command(view)]
    Fit,
    /// Shows the photos in their own size.
    #[command(view)]
    ActualSize,
    /// Shows an album, by its place in the list.
    #[command(view)]
    Album(u32),
    /// Sets how large the photos show.
    #[command(view)]
    Zoom(u32),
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
                row![self.add_button(), self.more_button()],
            ]
            .padding(Space::Margin),
        ]
    }

    fn run(&mut self, command: ViewerCommand, _cx: &mut Cx<Self>) {
        match command {
            ViewerCommand::Import => self.photos += 1,
            ViewerCommand::Captions(shown) => self.captions = shown,
            ViewerCommand::Order(order) => self.order = order,
            ViewerCommand::Fit => self.actual_size = false,
            ViewerCommand::ActualSize => self.actual_size = true,
            ViewerCommand::Album(album) => self.album = album,
            ViewerCommand::Zoom(zoom) => self.zoom = zoom,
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
            menu::view![
                check_item(self.captions, ViewerCommand::Captions),
                separator(),
                self.sizes(),
                self.zoom_item(),
                separator(),
                self.album_items(),
            ],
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

    // ANCHOR: radio_item
    /// Two commands, of which one holds.
    fn sizes(&self) -> Vec<Entry<ViewerCommand>> {
        vec![
            radio_item(!self.actual_size, ViewerCommand::Fit),
            radio_item(self.actual_size, ViewerCommand::ActualSize),
        ]
    }
    // ANCHOR_END: radio_item

    // ANCHOR: slider_item
    /// A number that is set by eye. The command's message labels the line.
    fn zoom_item(&self) -> Entry<ViewerCommand> {
        slider_item(self.zoom, 25..=400, ViewerCommand::Zoom)
    }
    // ANCHOR_END: slider_item

    // ANCHOR: radio_items_of
    /// The albums are known only while the app runs.
    fn album_items(&self) -> Entry<ViewerCommand> {
        let named = (0..).zip(&self.albums).map(|(at, name)| (at, Text::data(name)));
        radio_items_of(self.album, named, ViewerCommand::Album)
    }
    // ANCHOR_END: radio_items_of

    // ANCHOR: submenu
    // ANCHOR: IntoEntries
    fn sort_menu(&self) -> impl IntoEntries<ViewerCommand> + use<> {
        submenu![t!("viewer-sort"), sort_items(self.order)]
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
    shown(viewer, 360.0, 200.0)
}

#[dukui::preview]
fn split_button_picture() -> App {
    shown(viewer, 360.0, 200.0)
}

#[dukui::preview]
fn menu_button_picture() -> App {
    shown(viewer, 360.0, 200.0)
}

#[test]
fn the_menus_reach_the_commands() {
    let mut app = TestApp::showing(viewer());
    app.click(Role::MenuItem, "Photo");
    app.click(Role::MenuItem, "Import photo");
    app.expect(Role::Label, "1 photo");
    app.right_click(Role::Label, "1 photo");
    app.click(Role::MenuItem, "Remove photo");
    app.expect(Role::Label, "No photos");
}

#[test]
fn an_album_is_chosen_by_its_name() {
    let mut app = TestApp::showing(viewer());
    app.click(Role::MenuItem, "View");
    app.click(Role::RadioMenuItem, "Garden");
    app.click(Role::MenuItem, "View");
    assert!(app.find(Role::RadioMenuItem, "Garden").is_checked());
    assert!(app.find(Role::RadioMenuItem, "Fit to window").is_checked());
}

#[test]
fn what_opens_a_menu_says_so() {
    let mut app = TestApp::new(menu_bar_picture());
    let elements = [
        ("menu_bar!", Role::MenuBar, ""),
        ("split_button", Role::PopupButton, "Import photo"),
        ("menu_button", Role::PopupButton, "More"),
    ];
    roles::hold(&mut app, &elements);
}
