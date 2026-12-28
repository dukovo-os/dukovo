// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A tree, by the folders of a mail program.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::reference::roles;
use crate::shown;

struct Folders {
    expanded: Keys<u32>,
}

impl Default for Folders {
    fn default() -> Folders {
        Folders { expanded: [1].into_iter().collect() }
    }
}

#[derive(Commands)]
enum DriveCommand {
    /// Shows or hides the folders inside folders.
    #[command(internal)]
    Expand(Keys<u32>),
    /// Loads the folders of the archive.
    Load(u32),
}

impl Folders {
    fn roots(&self) -> &[u32] {
        &[1, 4]
    }

    // ANCHOR: TreeChildren
    fn children(&self, folder: &u32) -> TreeChildren<u32> {
        match folder {
            1 => TreeChildren::Keys([2, 3].into_iter().collect()),
            // Not read from the server yet: the arrow shows, and `on_expand` asks.
            4 => TreeChildren::Loading,
            _ => TreeChildren::None,
        }
    }
    // ANCHOR_END: TreeChildren

    fn row(&self, folder: &u32) -> Element<DriveCommand> {
        let name = match folder {
            1 => "Inbox",
            2 => "Receipts",
            3 => "Travel",
            _ => "Archive",
        };
        text(Text::data(name)).into_element()
    }
}

impl Component for Folders {
    type Command = DriveCommand;

    fn view(&self) -> Element<DriveCommand> {
        // ANCHOR: tree
        tree(Self::roots, Self::children, Self::row)
            .expanded(&self.expanded, DriveCommand::Expand)
            .on_expand(DriveCommand::Load)
            // ANCHOR_END: tree
            .accessible_name(t!("folders-title"))
    }

    fn run(&mut self, command: DriveCommand, _cx: &mut Cx<Self>) {
        match command {
            DriveCommand::Expand(expanded) => self.expanded = expanded,
            DriveCommand::Load(_) => {}
        }
    }
}

#[dukui::preview]
fn tree_picture() -> App {
    shown(Folders::default, 240.0, 130.0)
}

#[dukui::preview]
fn tree_children_picture() -> App {
    tree_picture()
}

#[test]
fn an_open_folder_shows_what_it_holds() {
    let mut app = TestApp::showing(Folders::default());
    app.expect(Role::TreeItem, "Receipts");
}

#[test]
fn the_folders_are_read_as_a_tree() {
    let mut app = TestApp::new(tree_picture());
    roles::hold(&mut app, &[("tree", Role::Tree, "Folders")]);
}
