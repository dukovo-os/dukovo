// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The fields of a file and of a folder in a window, as a person and the
//! screen reader meet them: what the chooser and a drop send, what is
//! refused and why, a file that is gone, a field that cannot run, and their
//! pictures.

use std::cell::RefCell;
use std::rc::Rc;

use super::{FileCmd, Found, file_field, folder_field, looked};
use crate::access::{Action, Role};
use crate::controls::golden::sheets_after;
use crate::controls::own::OwnCommand;
use crate::drag::DropOperation;
use crate::file::{FileKind, FileRef};
use crate::layout::Size;
use crate::testing::{DialogKind, TestApp, TestFolder};
use crate::widget::Event;
use crate::window_tree::WindowTree;
use crate::window_tree::env::Env;
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Element, IntoElement, SetsValue, Text, col,
};

thread_local! {
    static RAN: RefCell<Vec<Command>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<Command> {
    RAN.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Debug, PartialEq)]
enum Command {
    Picture(Option<FileRef>),
    SaveIn(Option<FileRef>),
}

impl Commands for Command {
    fn id(&self) -> &'static str {
        match self {
            Command::Picture(_) => "album.picture",
            Command::SaveIn(_) => "album.save-in",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Command::Picture(_) => "Picture",
            Command::SaveIn(_) => "Save in",
        }))
    }

    fn same_but_value(&self, other: &Command) -> bool {
        self.id() == other.id()
    }
}

impl SetsValue<Option<FileRef>> for Command {
    fn with_value(self, value: Option<FileRef>) -> Command {
        match self {
            Command::Picture(_) => Command::Picture(value),
            Command::SaveIn(_) => Command::SaveIn(value),
        }
    }
}

/// An album with a picture on its cover and a folder that it saves in.
#[derive(Default)]
struct Album {
    picture: Option<FileRef>,
    folder: Option<FileRef>,
    is_clearable: bool,
    is_shared: bool,
    is_locked: bool,
}

impl Component for Album {
    type Command = Command;

    fn run(&mut self, command: Command, cx: &mut Cx<Album>) {
        RAN.with_borrow_mut(|ran| ran.push(command.clone()));
        let before = match command {
            Command::Picture(file) => Command::Picture(std::mem::replace(&mut self.picture, file)),
            Command::SaveIn(folder) => Command::SaveIn(std::mem::replace(&mut self.folder, folder)),
        };
        cx.undo(before);
    }

    fn command_state(&self, _: &Command) -> CommandState {
        if self.is_locked {
            CommandState::unavailable(Text::verbatim("The album is being saved"))
        } else {
            CommandState::available()
        }
    }

    fn view(&self) -> Element<Command> {
        let mut picture =
            file_field(self.picture.clone(), Command::Picture).kinds([FileKind::Image]);
        if self.is_clearable {
            picture = picture.clearable();
        }
        let why = self.is_shared.then(|| Text::verbatim("Others see this album"));
        let folder = folder_field(self.folder.clone(), Command::SaveIn).unavailable(why.clone());
        col![picture.unavailable(why), folder].padding(20.0)
    }
}

const PICTURE: (Role, &str) = (Role::Button, "Picture");
const SAVE_IN: (Role, &str) = (Role::Button, "Save in");

/// `album`, with nothing said or sent yet, and a folder with some files.
fn showing(make: impl FnOnce(&TestFolder) -> Album) -> (TestApp, TestFolder) {
    ran();
    let folder = TestApp::showing(Album::default()).test_folder();
    for name in ["lake.jpg", "hill.png", "notes.txt", "Recordings/one.ogg"] {
        folder.file(name, b"");
    }
    let mut app = TestApp::showing(make(&folder));
    app.settle();
    (app, folder)
}

fn at(folder: &TestFolder, name: &str) -> FileRef {
    FileRef::at(folder.path().join(name))
}

fn with_lake(folder: &TestFolder) -> Album {
    Album { picture: Some(at(folder, "lake.jpg")), is_clearable: true, ..Album::default() }
}

fn said(app: &mut TestApp) -> Vec<String> {
    app.announcements().into_iter().map(|announcement| announcement.text).collect()
}

#[test]
fn a_field_reads_as_a_button_with_the_file_s_name_and_its_whole_path() {
    let (mut app, folder) = showing(with_lake);
    let field = app.find(PICTURE.0, PICTURE.1);
    assert_eq!(field.value(), "lake.jpg");
    assert_eq!(field.description(), folder.path().join("lake.jpg").to_string_lossy());
    assert_eq!(app.find(SAVE_IN.0, SAVE_IN.1).value(), "No folder chosen");
}

#[test]
fn what_is_chosen_is_one_command_that_undo_takes_back() {
    let (mut app, folder) = showing(with_lake);
    app.click(PICTURE.0, PICTURE.1);
    assert_eq!(app.open_dialog(), Some(DialogKind::FileChooser));
    assert_eq!(ran(), [], "a press alone sends nothing");
    app.answer_file_chooser([folder.path().join("hill.png")]);
    let hill = Command::Picture(Some(at(&folder, "hill.png")));
    assert_eq!(names(&ran()), names(&[hill]));
    assert_eq!(app.find(PICTURE.0, PICTURE.1).value(), "hill.png");
    app.press("Ctrl+Z");
    assert_eq!(app.find(PICTURE.0, PICTURE.1).value(), "lake.jpg");
}

/// What `commands` hold, as a file's name: a file that was chosen is known
/// by its number on the disk, and one of a test's own by its path.
fn names(commands: &[Command]) -> Vec<(&'static str, Option<String>)> {
    let held = commands.iter().map(|command| match command {
        Command::Picture(file) | Command::SaveIn(file) => (command.id(), file.as_ref()),
    });
    held.map(|(id, file)| (id, file.map(FileRef::name))).collect()
}

#[test]
fn a_cancel_sends_nothing() {
    let (mut app, _folder) = showing(with_lake);
    app.find(PICTURE.0, PICTURE.1).perform(Action::Focus);
    app.press("Enter");
    app.cancel_file_chooser();
    assert_eq!(app.open_dialog(), None);
    assert_eq!(ran(), []);
    app.press("Space");
    assert_eq!(app.open_dialog(), Some(DialogKind::FileChooser), "it can be asked again");
}

#[test]
fn a_folder_field_opens_the_chooser_of_folders() {
    let (mut app, folder) = showing(with_lake);
    app.click(SAVE_IN.0, SAVE_IN.1);
    assert_eq!(app.open_dialog(), Some(DialogKind::FolderChooser));
    app.answer_file_chooser([folder.path().join("Recordings")]);
    assert_eq!(names(&ran()), [("album.save-in", Some("Recordings".to_owned()))]);
}

#[test]
fn a_file_is_taken_away_by_its_button_or_with_delete() {
    let (mut app, folder) = showing(with_lake);
    app.click(Role::Button, "Clear");
    assert_eq!(ran(), [Command::Picture(None)]);
    assert_eq!(app.find(PICTURE.0, PICTURE.1).value(), "No file chosen");
    app.expect_none(Role::Button, "Clear");
    app.drop_files(PICTURE, &[folder.path().join("lake.jpg")]);
    ran();
    app.press("Delete");
    assert_eq!(ran(), [Command::Picture(None)]);
    app.press("Delete");
    assert_eq!(ran(), [], "there is nothing left to take away");
}

#[test]
fn a_field_that_is_not_clearable_keeps_its_file() {
    let (mut app, _folder) = showing(|folder| Album { is_clearable: false, ..with_lake(folder) });
    app.expect_none(Role::Button, "Clear");
    app.find(PICTURE.0, PICTURE.1).perform(Action::Focus);
    app.press("Delete");
    assert_eq!(ran(), []);
}

#[test]
fn a_file_dropped_on_the_field_is_sent_and_stays_where_it_was() {
    let (mut app, folder) = showing(with_lake);
    app.drop_files(PICTURE, &[folder.path().join("hill.png")]);
    assert_eq!(names(&ran()), [("album.picture", Some("hill.png".to_owned()))]);
    assert_ne!(app.drag_outcome(), Some(Some(DropOperation::Move)));
    assert_eq!(app.find(PICTURE.0, PICTURE.1).value(), "hill.png");
}

#[test]
fn a_drop_that_does_not_fit_is_refused_in_words() {
    let (mut app, folder) = showing(with_lake);
    let path = |name: &str| folder.path().join(name);
    let refused = [
        (PICTURE, vec![path("notes.txt")], "notes.txt is of a kind that does not go here."),
        (PICTURE, vec![path("Recordings")], "Only a file can go here, not a folder."),
        (PICTURE, vec![path("lake.jpg"), path("hill.png")], "Only one can go here."),
        (SAVE_IN, vec![path("lake.jpg")], "Only a folder can go here."),
    ];
    for (field, paths, why) in refused {
        said(&mut app);
        app.drop_files(field, &paths);
        assert_eq!(ran(), [], "{why}");
        assert!(said(&mut app).iter().any(|words| words == why), "{why}");
        assert!(app.find(field.0, field.1).description().contains(why), "{why}");
    }
    app.drop_files(PICTURE, &[path("hill.png")]);
    assert!(!app.find(PICTURE.0, PICTURE.1).description().contains("Only one"));
}

#[test]
fn a_file_that_is_gone_is_said_and_can_come_back() {
    let (mut app, folder) =
        showing(|folder| Album { picture: Some(at(folder, "river.jpg")), ..Album::default() });
    let field = app.find(PICTURE.0, PICTURE.1);
    assert_eq!(field.value(), "river.jpg (missing)");
    assert!(field.description().starts_with("There is nothing by this name there any more."));
    folder.file("river.jpg", b"");
    app.drop_files(PICTURE, &[folder.path().join("river.jpg")]);
    assert_eq!(app.find(PICTURE.0, PICTURE.1).value(), "river.jpg");
}

#[test]
fn a_name_that_turns_text_around_shows_its_true_ending() {
    let name = "photo\u{202e}gpj.exe";
    let (mut app, _folder) = showing(|folder| {
        folder.file(name, b"no picture");
        Album { picture: Some(at(folder, name)), ..Album::default() }
    });
    let field = app.find(PICTURE.0, PICTURE.1);
    assert_eq!(field.value(), "photo\u{25a1}gpj.exe");
    assert!(field.description().ends_with("/photo\u{25a1}gpj.exe"));
}

#[test]
fn a_drop_on_a_field_that_is_taken_back_meanwhile_is_refused() {
    let hill = FileRef::at("/home/robin/Pictures/hill.png");
    let field = |why: Option<Text>| -> Element<Command> {
        file_field(None, Command::Picture).unavailable(why).into_element()
    };
    let mut window = WindowTree::new(Env::for_tests());
    window.show(&field(None).node);
    window.layout(Size::new(300.0, 200.0));
    let dropped = Event::Own(OwnCommand::new(Rc::new(FileCmd::Dropped(vec![hill.clone()]))));
    window.deliver(&[vec![]], &dropped);
    window.show(&field(Some(Text::verbatim("Shared"))).node);
    let found = Found { is_there: true, is_folder: false };
    let after = window.deliver(&[vec![]], &looked(hill, found));
    assert!(after.sent.is_empty());
}

#[test]
fn a_field_that_cannot_run_takes_no_focus_and_says_why() {
    let (mut app, folder) = showing(|folder| Album { is_shared: true, ..with_lake(folder) });
    app.press("Tab Enter");
    app.click(PICTURE.0, PICTURE.1);
    app.expect_none(Role::Button, "Clear");
    assert_eq!(app.open_dialog(), None);
    app.drop_files(PICTURE, &[folder.path().join("hill.png")]);
    assert_eq!(ran(), []);
    let field = app.find(PICTURE.0, PICTURE.1);
    assert_eq!(field.reason(), "Others see this album");
    assert!(field.description().contains("Others see this album"), "of the drop");
}

/// The command is internal, as that of every file field, and the control is
/// locked as one of another command is.
#[test]
fn a_field_whose_command_cannot_run_is_locked_with_its_button() {
    let (mut app, folder) =
        showing(|folder| Album { is_locked: true, is_clearable: true, ..with_lake(folder) });
    app.press("Tab Enter Delete");
    app.click(PICTURE.0, PICTURE.1);
    app.click(Role::Button, "Clear");
    assert_eq!(app.open_dialog(), None);
    app.drop_files(PICTURE, &[folder.path().join("hill.png")]);
    assert_eq!(ran(), []);
    for name in ["Picture", "Clear", "Save in"] {
        assert_eq!(app.find(Role::Button, name).reason(), "The album is being saved", "{name}");
    }
}

#[test]
fn fields_in_their_variants() {
    let file = |path: &str| Some(FileRef::at(path));
    let picture = |path: &str| file_field(file(path), Command::Picture);
    let gone = "/home/robin/Pictures/river.jpg";
    let view: Element<Command> = col![
        picture("/home/robin/Pictures/lake.jpg"),
        folder_field(file("/home/robin/Videos/Recordings"), Command::SaveIn),
        picture("/home/robin/Pictures/Holiday by the lake, day three.jpg").clearable(),
        file_field(None, Command::Picture),
        picture(gone),
        picture("/home/robin/Pictures/hill.png").unavailable(Some(Text::verbatim("Shared"))),
        picture("/home/robin/Pictures/lake.jpg").kinds([FileKind::Image]),
    ]
    .spacing(8.0)
    .padding(12.0);
    sheets_after("file-fields", Size::new(304.0, 260.0), &view, &|tree| {
        let nothing = Found { is_there: false, is_folder: false };
        tree.deliver(&[vec![4]], &looked(FileRef::at(gone), nothing));
        let notes = FileRef::at("/home/robin/notes.txt");
        let dropped = FileCmd::Dropped(vec![notes.clone()]);
        tree.deliver(&[vec![6]], &Event::Own(OwnCommand::new(Rc::new(dropped))));
        tree.deliver(&[vec![6]], &looked(notes, Found { is_there: true, is_folder: false }));
    });
}
