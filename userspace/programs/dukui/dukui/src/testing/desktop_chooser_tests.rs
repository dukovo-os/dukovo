// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's chooser in place of DukUI's own, with a stand-in for
//! docd(8) that has it open.

use std::cell::RefCell;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use dukui_platform::Event;
use file_work::apps::{Ask, Choose, How, Kind, Refused};

use super::{DialogKind, TestApp};
use crate::access::Role;
use crate::file::service::stand_in::StandIn;
use crate::{
    App, Attributes, Commands, Component, Cx, Element, FileKind, FileRef, FileRequest,
    FolderRequest, IntoElement, Text, button, col, dialog, text,
};

thread_local! {
    /// Where each file chosen really is, or none for each cancel.
    static ANSWERS: RefCell<Vec<Option<PathBuf>>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Debug, PartialEq)]
enum Cmd {
    Open,
    Save,
    Folder,
    Upload,
    Work,
    Answered(Option<FileRef>),
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Open => "editor.open",
            Cmd::Save => "editor.save",
            Cmd::Folder => "editor.folder",
            Cmd::Upload => "editor.upload",
            Cmd::Work => "editor.work",
            Cmd::Answered(_) => "editor.answered",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::data(self.id()))
    }
}

/// It saves beside the file that it opened.
#[derive(Default)]
struct Editor {
    file: Option<FileRef>,
}

impl Component for Editor {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        col![
            button(Cmd::Open),
            button(Cmd::Save),
            button(Cmd::Folder),
            button(Cmd::Upload),
            button(Cmd::Work)
        ]
    }

    fn run(&mut self, command: Cmd, cx: &mut Cx<Editor>) {
        let kinds = [FileKind::Markdown, FileKind::named("org.example.drawing")];
        match command {
            Cmd::Open => cx.choose_file(
                FileRequest::open().kinds(kinds).title(Text::data("Pick a note")),
                Cmd::Answered,
            ),
            Cmd::Save => {
                let request = FileRequest::save("note.md");
                let request = match &self.file {
                    Some(file) => request.beside(file),
                    None => request,
                };
                cx.save_file(request, Cmd::Answered);
            }
            Cmd::Folder => cx.choose_folder(FolderRequest::new(), Cmd::Answered),
            Cmd::Upload => cx.choose_folder(FolderRequest::new().read_only(), Cmd::Answered),
            Cmd::Work => cx.choose_folder(FolderRequest::new().in_place(), Cmd::Answered),
            Cmd::Answered(file) => {
                let place = file.as_ref().map(FileRef::place);
                self.file = file;
                ANSWERS.with_borrow_mut(|answers| answers.push(place));
            }
        }
    }
}

/// The editor, whose files `docd` hands over.
fn editor(docd: &StandIn) -> TestApp {
    served(docd, App::new("org.example.editor").window(Editor::default))
}

/// `app` as it runs, whose files `docd` hands over.
fn served(docd: &StandIn, app: App) -> TestApp {
    ANSWERS.take();
    let mut app = TestApp::new(app);
    app.start();
    app.engine_mut().host.runtime_mut().hand_over_by(Some(docd.service.clone()));
    app
}

/// Runs `app` until `done`, as docd answers on a thread of its own.
fn until(app: &mut TestApp, mut done: impl FnMut(&mut TestApp) -> bool) {
    let start = Instant::now();
    while !done(app) {
        assert!(start.elapsed() < Duration::from_secs(10), "docd answers");
        std::thread::sleep(Duration::from_millis(1));
        app.settle();
    }
}

/// Whether DukUI's own chooser shows.
fn own_shows(app: &mut TestApp) -> bool {
    format!("{:?}", app.reader()).contains("Files")
}

/// What the app is answered next.
fn answer(app: &mut TestApp) -> Option<PathBuf> {
    until(app, |_| ANSWERS.with_borrow(|answers| !answers.is_empty()));
    ANSWERS.take().remove(0)
}

/// What docd is asked for as the person uses the button `name`.
fn asked(app: &mut TestApp, docd: &StandIn, name: &str) -> Choose {
    let had = docd.asked().len();
    app.click(Role::Button, name);
    app.settle();
    until(app, |_| docd.asked().len() > had);
    match docd.asked().pop() {
        Some(Ask::Choose(choose)) => choose,
        other => panic!("a chooser is asked for: {other:?}"),
    }
}

#[test]
fn the_desktops_chooser_opens_over_the_window_and_its_answer_is_the_apps() {
    let docd = StandIn::new(true);
    let mut app = editor(&docd);
    let choose = asked(&mut app, &docd, "editor.open");
    let window = format!("{:?}", app.engine().window());
    let markdown =
        Kind { name: "Markdown".to_owned(), endings: vec!["md".to_owned(), "markdown".to_owned()] };
    let title = Some("Pick a note".to_owned());
    // No name tells a drawing, so a kind of it would show no file.
    let expected = Choose { how: How::One, kinds: vec![markdown], title, window, folder: None };
    assert_eq!(choose, expected);
    assert_eq!(app.open_dialog(), Some(DialogKind::FileChooser));
    assert!(!own_shows(&mut app), "DukUI's own does not");

    let file = docd.file("notes.md", b"notes");
    docd.choose(Ok(vec![file.clone()]));
    assert_eq!(answer(&mut app), Some(file));
    assert_eq!(app.open_dialog(), None);

    assert_eq!(asked(&mut app, &docd, "editor.save").how, How::Save("note.md".to_owned()));
    docd.choose(Ok(Vec::new()));
    assert_eq!(answer(&mut app), None, "the person closed it");
    assert_eq!(asked(&mut app, &docd, "editor.folder").how, How::Folder);
    docd.choose(Ok(Vec::new()));
    assert_eq!(answer(&mut app), None);
    assert_eq!(asked(&mut app, &docd, "editor.upload").how, How::FolderToRead);
}

#[test]
fn an_app_in_a_sandbox_asks_for_a_folder_to_work_in_and_gets_none_without_the_desktop() {
    let docd = StandIn::new(true);
    let mut app = editor(&docd);
    assert_eq!(asked(&mut app, &docd, "editor.work").how, How::FolderInPlace);
    let folder = docd.file("note.md", b"").parent().unwrap().to_owned();
    docd.choose(Ok(vec![folder.clone()]));
    assert_eq!(answer(&mut app), Some(folder));
    // Its bundle.toml does not name the permission. DukUI's own chooser would
    // show what is in the sandbox.
    asked(&mut app, &docd, "editor.work");
    docd.choose(Err(Refused::NotAllowed));
    assert_eq!(answer(&mut app), None);
    assert!(!own_shows(&mut app));
}

/// Each folder is at its own path there anyway.
#[test]
fn an_app_outside_a_sandbox_asks_for_a_folder_to_work_in_as_for_any() {
    let docd = StandIn::new(false);
    let mut app = editor(&docd);
    assert_eq!(asked(&mut app, &docd, "editor.work").how, How::Folder);
}

/// A window with a dialog in which the person is asked for a file, as Save
/// as PDF is.
struct Asking;

impl Component for Asking {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let sheet = dialog(text(Text::verbatim("Which?"))).button(Cmd::Open);
        col![button(Cmd::Save)].dialog(Some(sheet))
    }

    fn run(&mut self, command: Cmd, cx: &mut Cx<Asking>) {
        if matches!(command, Cmd::Open) {
            cx.choose_file(FileRequest::open(), Cmd::Answered);
        }
    }
}

/// As a dialog of the window it could lie behind the one that asks, which may
/// be the larger.
#[test]
fn the_desktops_chooser_opens_over_the_dialog_that_asks_for_it() {
    let docd = StandIn::new(true);
    let mut app = served(&docd, App::new("org.example.editor").window(|| Asking));
    let sheet = app.surfaces()[0].0;
    assert_eq!(asked(&mut app, &docd, "editor.open").window, format!("{sheet:?}"));
}

#[test]
fn where_no_desktop_opens_one_dukuis_own_chooser_does() {
    let docd = StandIn::new(false);
    let mut app = editor(&docd);
    asked(&mut app, &docd, "editor.open");
    docd.choose(Err(Refused::NoDesktop));
    until(&mut app, own_shows);
    assert_eq!(app.open_dialog(), Some(DialogKind::FileChooser));
    app.cancel_file_chooser();
    assert_eq!(answer(&mut app), None);
}

#[test]
fn a_chooser_begins_in_the_folder_of_the_file_that_it_is_beside() {
    // The app has the file as number 1.
    let folder_of = |docd: &StandIn, app: &mut TestApp| {
        asked(app, docd, "editor.open");
        docd.choose(Ok(vec![docd.file("notes.md", b"notes")]));
        answer(app).expect("the file");
        asked(app, docd, "editor.save").folder.expect("where to begin")
    };
    let docd = StandIn::new(false);
    let folder = folder_of(&docd, &mut editor(&docd));
    assert!(folder.ends_with("/documents/1"), "{folder}");

    // In a sandbox only docd knows which folder a file is in.
    let docd = StandIn::new(true);
    let mut app = editor(&docd);
    let file = folder_of(&docd, &mut app);
    assert!(file.ends_with("/documents/1/notes.md"), "{file}");
    // The person took the file back meanwhile.
    docd.choose(Err(Refused::NotYours));
    let choosers = || docd.asked().into_iter().filter(|ask| matches!(ask, Ask::Choose(_)));
    until(&mut app, |_| choosers().count() == 3);
    let Some(Ask::Choose(last)) = choosers().next_back() else { panic!("it asks again") };
    assert_eq!((last.how, last.folder), (How::Save("note.md".to_owned()), None));
    docd.choose(Ok(Vec::new()));
    assert_eq!(answer(&mut app), None);
}

/// DukUI's own chooser in a sandbox, where a second file beside one that was
/// handed over by itself is docd's to remove after the run.
#[test]
fn dukuis_own_chooser_saves_nothing_where_it_would_be_lost() {
    let docd = StandIn::new(true);
    let mut app = editor(&docd);
    asked(&mut app, &docd, "editor.open");
    docd.choose(Ok(vec![docd.file("notes.md", b"notes")]));
    answer(&mut app).expect("the file");
    let file = asked(&mut app, &docd, "editor.save").folder.expect("where to begin");
    let folder = PathBuf::from(file).parent().unwrap().to_path_buf();
    docd.choose(Err(Refused::NoDesktop));
    until(&mut app, own_shows);
    let began = format!("{:?}", app.reader());
    assert!(!began.contains("notes.md"), "it begins where files last: {began}");

    // The person goes there all the same.
    app.press("Ctrl+L");
    app.settle();
    app.press("Ctrl+A");
    app.type_text(folder.to_str().unwrap());
    app.press("Enter");
    app.settle();
    app.click(Role::Button, "Save");
    let lost = "What is saved here is gone once the app closes. Choose another folder.";
    until(&mut app, |app| app.announcements().iter().any(|said| said.text == lost));
    assert_eq!(app.open_dialog(), Some(DialogKind::FileChooser));
    assert!(!folder.join("note.md").exists());
}

#[test]
fn a_window_has_one_chooser_which_closes_with_it() {
    let docd = StandIn::new(true);
    let mut app = editor(&docd);
    asked(&mut app, &docd, "editor.open");
    app.click(Role::Button, "editor.save");
    assert_eq!(answer(&mut app), None, "there is one already");
    assert_eq!(docd.asked().len(), 1);
    let window = app.engine().window();
    app.engine_mut().host.platform_mut().push(Event::Close(window));
    app.settle();
    let start = Instant::now();
    while docd.closed() == 0 {
        assert!(start.elapsed() < Duration::from_secs(10), "docd hears that it closed");
        std::thread::sleep(Duration::from_millis(1));
    }
}
