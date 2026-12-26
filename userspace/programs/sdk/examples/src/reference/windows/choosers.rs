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
    folder: Option<FileRef>,
    cover: Option<FileRef>,
    problem: Option<FileError>,
}

#[derive(Commands)]
enum AlbumCommand {
    /// Asks for photos to add.
    Add,
    /// Asks for the folder that keeps the album.
    Folder,
    /// Asks for a picture for the cover.
    Cover,
    /// Asks where to save a list of the photos.
    Export,
    /// Takes the photos the person chose.
    #[command(internal)]
    Added(Option<Vec<FileRef>>),
    /// Takes the folder the person chose.
    #[command(internal)]
    FolderChosen(Option<FileRef>),
    /// Takes the picture the person chose.
    #[command(internal)]
    CoverChosen(Option<FileRef>),
    /// Writes the list to the file the person named.
    #[command(internal)]
    ExportTo(Option<FileRef>),
    /// Takes how the writing went.
    #[command(internal)]
    Exported(Result<(), FileError>),
}

impl Component for Album {
    type Command = AlbumCommand;

    fn view(&self) -> Element<AlbumCommand> {
        col![
            text(t!("album-count", count = self.photos.len())),
            self.folder.as_ref().map(|file| text(t!("album-kept-in", name = file.name()))),
            self.cover.as_ref().map(|file| text(t!("album-cover-is", name = file.name()))),
            row![button(AlbumCommand::Add), button(AlbumCommand::Folder)],
            row![button(AlbumCommand::Cover), button(AlbumCommand::Export)],
            self.problem.as_ref().map(|error| text(error.reason())),
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: AlbumCommand, cx: &mut Cx<Self>) {
        match command {
            AlbumCommand::Add => cx.choose_file(photos(), AlbumCommand::Added),
            // ANCHOR: FolderRequest
            AlbumCommand::Folder => {
                let request = FolderRequest::new().title(t!("album-folder-title"));
                cx.choose_folder(request, AlbumCommand::FolderChosen);
            }
            // `None` is a cancel, which keeps the folder chosen before.
            AlbumCommand::FolderChosen(chosen) => self.folder = chosen.or(self.folder.take()),
            // ANCHOR_END: FolderRequest
            AlbumCommand::Cover => cx.choose_file(one_photo(), AlbumCommand::CoverChosen),
            AlbumCommand::CoverChosen(chosen) => self.cover = chosen.or(self.cover.take()),
            AlbumCommand::Export => cx.save_file(list_file(), AlbumCommand::ExportTo),
            AlbumCommand::ExportTo(None) => {}
            AlbumCommand::ExportTo(Some(file)) => {
                let list: String = self.photos.iter().map(|photo| photo.name() + "\n").collect();
                cx.spawn(async move { file.write(list).await }, AlbumCommand::Exported);
            }
            AlbumCommand::Exported(result) => self.problem = result.err(),
            AlbumCommand::Added(files) => self.photos.extend(files.unwrap_or_default()),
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

#[test]
fn a_cancel_keeps_the_cover() {
    let mut app = TestApp::showing(Album::default());
    app.click(Role::Button, "Choose cover…");
    app.answer_file_chooser(["/photos/tram.jpg"]);
    app.expect(Role::Label, "Cover: tram.jpg");
    app.run(AlbumCommand::CoverChosen(None));
    app.expect(Role::Label, "Cover: tram.jpg");
}
