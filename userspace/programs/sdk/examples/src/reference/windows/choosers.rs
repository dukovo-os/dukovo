// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The system's own dialogs for files and folders, by the photos of a trip.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{OpenMany, OpenOne, SaveAs};

#[derive(Default)]
struct Album {
    photos: Vec<FileRef>,
    cover: Option<FileRef>,
}

#[derive(Commands)]
enum AlbumCommand {
    /// Asks for photos to add.
    Add,
    /// Asks for the folder to read photos from.
    Folder,
    /// Asks for a picture for the cover.
    Cover,
    /// Asks where to save a list of the photos.
    Export,
    /// Takes the photos the person chose.
    #[command(internal)]
    Added(Option<Vec<FileRef>>),
    /// Takes the file or the folder the person chose.
    #[command(internal)]
    Chosen(Option<FileRef>),
}

impl Component for Album {
    type Command = AlbumCommand;

    fn view(&self) -> Element<AlbumCommand> {
        col![
            text(t!("album-count", count = self.photos.len())),
            self.cover.as_ref().map(|file| text(Text::data(&file.name()))),
            row![button(AlbumCommand::Add), button(AlbumCommand::Folder)],
            row![button(AlbumCommand::Cover), button(AlbumCommand::Export)],
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    fn run(&mut self, command: AlbumCommand, cx: &mut Cx<Self>) {
        match command {
            AlbumCommand::Add => cx.choose_file(photos(), AlbumCommand::Added),
            // ANCHOR: FolderRequest
            AlbumCommand::Folder => {
                let request = FolderRequest::new().title(t!("album-folder-title"));
                cx.choose_folder(request, AlbumCommand::Chosen);
            }
            // ANCHOR_END: FolderRequest
            AlbumCommand::Cover => cx.choose_file(one_photo(), AlbumCommand::Chosen),
            AlbumCommand::Export => cx.save_file(list_file(), AlbumCommand::Chosen),
            AlbumCommand::Added(files) => self.photos.extend(files.unwrap_or_default()),
            AlbumCommand::Chosen(file) => self.cover = file,
        }
    }
}

// ANCHOR: OpenMany
fn photos() -> FileRequest<OpenMany> {
    FileRequest::open().kinds([FileKind::Image]).multiple()
}
// ANCHOR_END: OpenMany

// ANCHOR: OpenOne
fn one_photo() -> FileRequest<OpenOne> {
    FileRequest::open().kinds([FileKind::Image]).title(t!("album-cover-title"))
}
// ANCHOR_END: OpenOne

// ANCHOR: SaveAs
fn list_file() -> FileRequest<SaveAs> {
    FileRequest::save("photos.txt").kinds([FileKind::Text])
}
// ANCHOR_END: SaveAs

#[test]
fn chosen_photos_are_added() {
    let mut app = TestApp::showing(Album::default());
    app.click(Role::Button, "Add photos…");
    app.answer_file_chooser(["/photos/tram.jpg", "/photos/river.jpg"]);
    app.expect(Role::Label, "2 photos");
}
