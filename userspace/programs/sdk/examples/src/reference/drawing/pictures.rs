// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pictures and icons, by the cover of an album.

use dukui::access::Role;
use dukui::image::{Alpha, ImageError, decorative, retry_button};
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::reference::roles;
use crate::shown;

struct Album {
    cover: Image,
    photo: Option<FileRef>,
    /// The icon that the album's own file names.
    badge: String,
}

#[derive(Commands)]
enum PictureCommand {}

impl Component for Album {
    type Command = PictureCommand;

    fn view(&self) -> Element<PictureCommand> {
        // ANCHOR: image
        // ANCHOR: ImageSource
        // ANCHOR: Fit
        let cover = image(ImageSource::held(self.cover.clone()), t!("picture-cover"))
            .fit(Fit::Cover)
            .size_hint(160.0, 90.0);
        // ANCHOR_END: Fit
        // ANCHOR_END: ImageSource
        // ANCHOR_END: image
        // ANCHOR: decorative
        // Beside words that say the same, the reader passes over it.
        let thumbnail = decorative(self.cover.clone()).size_hint(32.0, 18.0);
        // ANCHOR_END: decorative
        // ANCHOR: retry_button
        // ANCHOR: ImageFailure
        let photo = self.photo.as_ref().map(|file| {
            image(ImageSource::file(file), t!("picture-photo"))
                .failed(|failure: &ImageFailure| retry_button(failure))
        });
        // ANCHOR_END: ImageFailure
        // ANCHOR_END: retry_button
        col![
            cover,
            // ANCHOR: icon
            row![
                icon("image-x-generic", t!("picture-photos")),
                text(t!("picture-name")),
                thumbnail
            ],
            // ANCHOR_END: icon
            // ANCHOR: decorative_or
            // A name read from a file may be misspelled, so there is another.
            icon::decorative_or(&self.badge, "folder-pictures"),
            // ANCHOR_END: decorative_or
            photo,
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: PictureCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

/// A sky over a sea, made in code.
fn sea() -> Result<Image, ImageError> {
    let pixels = (0..90u8).flat_map(|row| {
        let color = if row < 50 { [130, 180, 240, 255] } else { [20, 90, 140, 255] };
        std::iter::repeat_n(color, 160).flatten()
    });
    Image::new(160, 90, pixels.collect(), Alpha::Straight)
}

fn album() -> Album {
    let cover = sea().expect("the pixels fill the picture");
    Album { cover, photo: None, badge: "summer".to_owned() }
}

#[dukui::preview]
fn image_picture() -> App {
    shown(album, 240.0, 180.0)
}

#[test]
fn the_cover_is_named_for_the_reader() {
    let mut app = TestApp::showing(album());
    app.expect(Role::Image, "Cover of the album");
}

#[test]
fn the_pictures_are_read_as_images() {
    let mut app = TestApp::new(image_picture());
    roles::hold(&mut app, &[("image", Role::Image, "Cover of the album")]);
}
