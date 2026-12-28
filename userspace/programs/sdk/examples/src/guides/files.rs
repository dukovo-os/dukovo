// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files guide, by a travel diary.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::{TestApp, file_ref};
use dukui::{InfoBar, RelativePath};

// ANCHOR: add_line
/// Puts `line` at the end of a text file, keeping the file whole if the disk
/// fills up on the way.
async fn add_line(file: FileRef, line: String) -> Result<(), FileError> {
    let mut bytes = file.read().await?;
    bytes.extend_from_slice(line.as_bytes());
    bytes.push(b'\n');
    file.write(bytes).await
}
// ANCHOR_END: add_line

// ANCHOR: pictures
async fn pictures(folder: FileRef) -> Vec<RelativePath> {
    let mut found = Vec::new();
    let mut files = folder.children();
    while let Some(file) = files.next().await {
        let Ok(file) = file else { continue };
        if file.kind().is(FileKind::Image)
            && let Some(path) = folder.path_of(&file)
        {
            found.push(path);
        }
    }
    found
}
// ANCHOR_END: pictures

// ANCHOR: reopen
async fn reopen(recent: Vec<FileToken>) -> Vec<FileRef> {
    let mut found = Vec::new();
    for token in recent {
        if let Ok(file) = token.open().await {
            found.push(file);
        }
    }
    found
}
// ANCHOR_END: reopen

#[derive(Default)]
struct Diary {
    files: Vec<FileRef>,
    links: Vec<Url>,
    photo: Option<FileRef>,
    /// The `https` address of the writer's face, where the diary has one.
    face: Option<String>,
    problem: Option<FileError>,
}

#[derive(Commands)]
#[commands(prefix = "diary")]
enum DiaryCommand {
    /// Opens pages of the diary.
    Open,
    #[command(internal)]
    OpenChosen(Option<Vec<FileRef>>),
    /// Receives the links the person followed to the app.
    #[command(internal)]
    Opened(Opened),
    /// Adds today's line to the first page.
    Note,
    #[command(internal)]
    Noted(Result<(), FileError>),
    /// Shows the first page in the folder it is in.
    Show,
}

impl Component for Diary {
    type Command = DiaryCommand;

    fn view(&self) -> Element<DiaryCommand> {
        let pages = self.files.iter().map(|file| text(Text::data(&file.name())).key(file.path()));
        let links = self.links.iter().map(|link| text(Text::data(link.as_str())));
        // ANCHOR: image
        let photo =
            self.photo.as_ref().map(|file| image(ImageSource::file(file), t!("diary-photo")));
        // ANCHOR_END: image
        // ANCHOR: web
        let face =
            self.face.as_deref().map(|address| image(ImageSource::url(address), Text::data("Ada")));
        // ANCHOR_END: web
        col![
            row![
                button(DiaryCommand::Open),
                button(DiaryCommand::Note),
                button(DiaryCommand::Show),
            ],
            col(pages),
            col(links),
            photo,
            face,
            self.problem_bar(),
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: DiaryCommand, cx: &mut Cx<Self>) {
        match command {
            DiaryCommand::Open => choose_pages(cx),
            DiaryCommand::OpenChosen(Some(files)) => self.files = files,
            DiaryCommand::OpenChosen(None) => {}
            DiaryCommand::Opened(opened) => self.links.extend_from_slice(opened.links()),
            DiaryCommand::Note => {
                if let Some(page) = self.files.first().cloned() {
                    cx.spawn(add_line(page, "Arrived.".into()), DiaryCommand::Noted);
                }
            }
            // ANCHOR: show
            DiaryCommand::Show => {
                if let Some(page) = self.files.first() {
                    cx.show_in_folder(page);
                }
            }
            // ANCHOR_END: show
            DiaryCommand::Noted(result) => self.problem = result.err(),
        }
    }
}

// ANCHOR: chooser
/// Asks for pages. The answer comes back as `OpenChosen`.
fn choose_pages(cx: &mut Cx<Diary>) {
    let request = FileRequest::open().kinds([FileKind::Text, FileKind::Markdown]).multiple();
    cx.choose_file(request, DiaryCommand::OpenChosen);
}
// ANCHOR_END: chooser

// ANCHOR: error
impl Diary {
    /// The reason of the last failure, as a sentence for the person.
    fn problem_bar(&self) -> Option<InfoBar<DiaryCommand>> {
        self.problem.clone().map(|error| info_bar(InfoKind::Error, error.reason()))
    }
}
// ANCHOR_END: error

// ANCHOR: open
fn diary() -> App {
    App::new("org.example.diary")
        .window(Diary::default)
        .opens_files(|file| {
            Window::new(Diary { files: vec![file.clone()], ..Diary::default() }).unique(file)
        })
        .on_open(DiaryCommand::Opened)
}
// ANCHOR_END: open

fn two_pages() -> Diary {
    let files = ["/trips/oslo.md", "/trips/bergen.md"].map(FileRef::at).into();
    Diary { files, ..Diary::default() }
}

#[dukui::preview]
fn chooser_picture() -> App {
    crate::shown(two_pages, 360.0, 140.0)
}

// ANCHOR: test
#[test]
fn a_chosen_page_gets_a_line() {
    let mut app = TestApp::new(diary());
    let folder = app.test_folder();
    let page = folder.file("oslo.md", "Day one.\n");
    app.click(Role::Button, "Open…");
    app.answer_file_chooser([page.path()]);
    app.click(Role::Button, "Add line");
    app.settle();
    assert_eq!(std::fs::read_to_string(page.path()).unwrap(), "Day one.\nArrived.\n");
}
// ANCHOR_END: test

#[test]
fn a_page_is_shown_in_its_folder() {
    let mut app = TestApp::showing(two_pages());
    app.click(Role::Button, "Show in folder");
    assert_eq!(app.shown_in_folders(), [FileRef::at("/trips/oslo.md")]);
}

#[test]
fn a_folder_s_pictures_and_a_kept_file_are_found() {
    let app = TestApp::new(diary());
    let folder = app.test_folder();
    folder.file("fjord.png", "");
    let page = file_ref(folder.file("oslo.md", "").path());
    let found = crate::wait(pictures(file_ref(folder.path())));
    assert_eq!(found.len(), 1);
    assert_eq!(crate::wait(reopen(vec![page.keep()])).len(), 1);
}

#[test]
fn a_page_the_app_is_started_with_has_a_window() {
    let mut app = TestApp::new(diary());
    let folder = app.test_folder();
    app.open_files([&folder.file("oslo.md", "")]);
    app.expect(Role::Label, "oslo.md");
}

#[test]
fn a_link_followed_to_the_app_is_listed() {
    let mut app = TestApp::new(diary());
    app.open_link("diary://oslo", Origin::Person);
    app.expect(Role::Label, "diary://oslo");
}
