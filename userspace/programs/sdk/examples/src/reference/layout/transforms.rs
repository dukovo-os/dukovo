// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An element moved and sized, by a photo that zooms.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

struct Photo {
    zoom: f64,
}

impl Default for Photo {
    fn default() -> Photo {
        Photo { zoom: 1.0 }
    }
}

#[derive(Commands)]
enum PhotoCommand {
    /// Makes the photo larger.
    ZoomIn,
}

impl Component for Photo {
    type Command = PhotoCommand;

    fn view(&self) -> Element<PhotoCommand> {
        let photo = card(text(t!("photo-name")).display()).into_element();
        // ANCHOR: layout-Transform
        let tilted = Transform { scale: self.zoom, rotation: -6.0, ..Transform::default() };
        let photo = photo.transform(tilted);
        // ANCHOR_END: layout-Transform
        col![photo, button(PhotoCommand::ZoomIn)].spacing(Space::Unrelated).padding(Space::Margin)
    }

    fn run(&mut self, command: PhotoCommand, _cx: &mut Cx<Self>) {
        match command {
            PhotoCommand::ZoomIn => self.zoom *= 1.1,
        }
    }
}

#[dukui::preview]
fn layout_transform_picture() -> App {
    shown(Photo::default, 240.0, 140.0)
}

#[test]
fn the_photo_can_be_zoomed() {
    let mut app = TestApp::showing(Photo::default());
    let before = app.find(Role::Label, "Porto.jpg").place();
    app.click(Role::Button, "Zoom in");
    app.settle();
    assert_ne!(app.find(Role::Label, "Porto.jpg").place(), before);
}
