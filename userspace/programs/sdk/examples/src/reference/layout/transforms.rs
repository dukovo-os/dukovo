// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An element moved and sized, by a photo that zooms.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{card, col, text};

use crate::shown;

struct Photo {
    // ANCHOR: layout-Transform
    view: Transform,
    // ANCHOR_END: layout-Transform
}

impl Default for Photo {
    fn default() -> Photo {
        Photo { view: Transform { rotation: -6.0, ..Transform::default() } }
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
        col![
            card(text(t!("photo-name")).display()).into_element().transform(self.view),
            button(PhotoCommand::ZoomIn),
        ]
        .spacing(Space::Unrelated)
        .padding(Space::Margin)
    }

    fn run(&mut self, command: PhotoCommand, _cx: &mut Cx<Self>) {
        match command {
            // Zooms about the middle of the photo.
            PhotoCommand::ZoomIn => {
                let size = Size::new(200.0, 60.0);
                let middle = Point::new(size.width / 2.0, size.height / 2.0);
                self.view = self.view.zoomed_about(middle, 1.1, size);
            }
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
    app.click(Role::Button, "Zoom in");
}
