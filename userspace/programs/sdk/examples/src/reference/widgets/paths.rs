// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A file and a folder, by a program that makes flyers.

use std::{env, fs};

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::{TestApp, file_ref};

use crate::reference::roles;
use crate::shown;

struct Flyer {
    picture: Option<FileRef>,
    folder: Option<FileRef>,
}

impl Default for Flyer {
    /// The picture and the folder are really there, as the fields say it of
    /// what is not.
    fn default() -> Flyer {
        let place = env::temp_dir().join("dukui-flyer");
        let (picture, folder) = (place.join("lake.jpg"), place.join("Flyers"));
        fs::create_dir_all(&folder).and_then(|()| fs::write(&picture, "")).unwrap();
        Flyer { picture: Some(file_ref(picture)), folder: Some(file_ref(folder)) }
    }
}

#[derive(Commands)]
enum FlyerCommand {
    /// Sets the picture on the flyer.
    #[command(internal)]
    Picture(Option<FileRef>),
    /// Sets the folder the flyer is saved in.
    #[command(internal)]
    SaveIn(Option<FileRef>),
}

impl Component for Flyer {
    type Command = FlyerCommand;

    fn view(&self) -> Element<FlyerCommand> {
        form![
            // ANCHOR: file_field
            file_field(self.picture.clone(), FlyerCommand::Picture)
                .kinds([FileKind::Image])
                .clearable()
                .accessible_name(t!("flyer-photo")),
            // ANCHOR_END: file_field
            // ANCHOR: folder_field
            folder_field(self.folder.clone(), FlyerCommand::SaveIn)
                .accessible_name(t!("flyer-place")),
            // ANCHOR_END: folder_field
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: FlyerCommand, _cx: &mut Cx<Self>) {
        match command {
            FlyerCommand::Picture(picture) => self.picture = picture,
            FlyerCommand::SaveIn(folder) => self.folder = folder,
        }
    }
}

#[dukui::preview]
fn file_field_picture() -> App {
    shown(Flyer::default, 420.0, 110.0)
}

#[dukui::preview]
fn folder_field_picture() -> App {
    file_field_picture()
}

#[test]
fn a_chosen_picture_goes_on_the_flyer() {
    let mut app = TestApp::showing(Flyer::default());
    app.click(Role::Button, "Picture");
    app.answer_file_chooser(["/home/ada/Pictures/tram.jpg"]);
    assert!(app.find(Role::Button, "Picture").value().starts_with("tram.jpg"));
}

#[test]
fn a_flyer_can_do_without_a_picture() {
    let mut app = TestApp::showing(Flyer::default());
    app.click(Role::Button, "Clear");
    assert_eq!(app.find(Role::Button, "Picture").value(), "No file chosen");
}

#[test]
fn the_fields_are_read_as_buttons() {
    let mut app = TestApp::showing(Flyer::default());
    let fields =
        [("file_field", Role::Button, "Picture"), ("folder_field", Role::Button, "Save in")];
    roles::hold(&mut app, &fields);
}
