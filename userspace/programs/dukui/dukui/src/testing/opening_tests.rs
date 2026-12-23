// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a launch opens in the app, and on whose behalf the app's windows
//! come forward (sections 7.1, 7.2 and 7.7).

use std::cell::RefCell;

use dukui_platform::Claim;

use super::{Ending, TestApp, TestFile, TestFolder};
use crate::element::{Element, IntoElement};
use crate::host::WindowHost;
use crate::ids::Address;
use crate::launch::Request;
use crate::window::Window;
use crate::{
    App, Attributes, Commands, Component, Cx, FileRef, Model, ModelCommands, ModelCx, Opened,
    Origin, Restore, Stored, Text, col, text,
};

thread_local! {
    /// What the app was told it was opened with, in order.
    static TOLD: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn told() -> Vec<String> {
    TOLD.with_borrow_mut(std::mem::take)
}

/// Notes who asked for `opened`, and what it holds.
fn note(who: &str, by: &Origin, opened: &Opened) {
    let files = opened.files().iter().map(FileRef::name);
    let links = opened.links().iter().map(ToString::to_string);
    let what: Vec<String> = files.chain(links).collect();
    let by = if by.is_person() { "the person" } else { "the app" };
    TOLD.with_borrow_mut(|told| told.push(format!("{who}: {} for {by}", what.join(", "))));
}

#[derive(Clone, Debug, PartialEq)]
enum Edit {
    Opened(Opened),
    /// Opens another window.
    Another,
    /// Has the app open one of itself.
    Apart,
    /// Brings the window of the file forward.
    Find(FileRef),
    /// Opens a window that opens again with the app.
    Read,
}

impl Commands for Edit {
    fn id(&self) -> &'static str {
        match self {
            Edit::Opened(_) => "edit.opened",
            Edit::Another => "edit.another",
            Edit::Apart => "edit.apart",
            Edit::Find(_) => "edit.find",
            Edit::Read => "edit.read",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Edit::Opened(_) => Attributes::new().internal(),
            _ => Attributes::new(),
        }
    }
}

/// A window that shows a file, or none.
struct Editor(String);

impl Editor {
    fn first() -> Editor {
        Editor("Nothing".into())
    }

    fn open(file: FileRef) -> Window<Editor> {
        Window::new(Editor(file.name())).unique(file)
    }
}

impl Component for Editor {
    type Command = Edit;

    fn view(&self) -> Element<Edit> {
        col![text(Text::data(&self.0))].window_title(Text::data(&self.0))
    }

    fn run(&mut self, command: Edit, cx: &mut Cx<Self>) {
        match command {
            Edit::Opened(opened) => note(&self.0, cx.origin(), &opened),
            Edit::Another => {
                cx.open_window(Editor::first());
            }
            Edit::Apart => cx.run_apart(Edit::Another),
            Edit::Find(file) => {
                cx.open_window(Editor::open(file));
            }
            Edit::Read => {
                cx.open_window(Window::new(Reader));
            }
        }
    }
}

/// A window that opens again with the app, and takes nothing it is opened
/// with.
struct Reader;

#[derive(Clone, Debug, PartialEq)]
struct Turn;

impl Commands for Turn {
    fn id(&self) -> &'static str {
        "reader.turn"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl Component for Reader {
    type Command = Turn;

    fn view(&self) -> Element<Turn> {
        text(Text::data("Reader")).window_title(Text::data("Reader"))
    }

    fn run(&mut self, Turn: Turn, _cx: &mut Cx<Self>) {}
}

impl Restore for Reader {
    type Saved = Page;

    fn name(&self) -> String {
        "reader".into()
    }

    fn save(&self) -> Page {
        Page::default()
    }

    fn restore(_saved: Page) -> Reader {
        Reader
    }
}

/// What a reader keeps.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
struct Page {
    number: u16,
}

/// A model that takes what the app is opened with.
struct Shelf;

#[derive(Clone, Debug, PartialEq)]
struct Shelve(Opened);

impl Commands for Shelve {
    fn id(&self) -> &'static str {
        "shelf.shelve"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

impl ModelCommands for Shelve {
    type Model = Shelf;
}

impl Model for Shelf {
    type Command = Shelve;

    fn run(&mut self, Shelve(opened): Shelve, cx: &mut ModelCx<Self>) {
        note("shelf", cx.origin(), &opened);
    }
}

fn editor() -> App {
    App::new("org.example.editor").window(Editor::first).opens_files(Editor::open)
}

fn collector() -> App {
    App::new("org.example.collector").window(Editor::first).on_open(Edit::Opened)
}

/// The titles of the app's windows, in the order they opened.
fn titles(app: &mut TestApp) -> Vec<String> {
    let count = app.windows();
    (0..count).map(|n| app.window(n).title()).collect()
}

/// On whose behalf window `n` last came forward.
fn claim(app: &mut TestApp, n: usize) -> Option<Claim> {
    app.window(n);
    let engine = app.engine();
    engine.host.platform().claim(engine.window()).cloned()
}

fn files(folder: &TestFolder) -> [TestFile; 2] {
    [folder.file("Plans.txt", "one"), folder.file("Notes.txt", "two")]
}

#[test]
fn an_app_started_with_files_opens_a_window_for_each_and_not_its_first() {
    let mut app = TestApp::new(editor());
    let [plans, notes] = files(&app.test_folder());
    app.open_files([&plans, &notes]);
    assert_eq!(titles(&mut app), ["Plans.txt", "Notes.txt"]);
    // The last is the one the person is to work in.
    assert_eq!(claim(&mut app, 0), Some(Claim::Nobody));
    assert_eq!(claim(&mut app, 1), None);
}

#[test]
fn a_file_opened_while_the_app_runs_has_a_window_and_one_that_is_open_comes_forward() {
    let mut app = TestApp::new(editor());
    let [plans, notes] = files(&app.test_folder());
    assert_eq!(titles(&mut app), ["Nothing"]);
    app.open_files([&plans]);
    app.open_files([&notes]);
    app.open_files([&plans]);
    assert_eq!(titles(&mut app), ["Nothing", "Plans.txt", "Notes.txt"]);
}

#[test]
fn a_file_opened_again_after_a_save_comes_forward() {
    let mut app = TestApp::new(editor());
    let [plans, _] = files(&app.test_folder());
    app.open_files([&plans]);
    FileRef::chosen(plans.path().into()).write_blocking(b"saved").unwrap();
    app.open_files([&plans]);
    assert_eq!(titles(&mut app), ["Plans.txt"]);
}

#[test]
fn a_launch_with_a_token_brings_its_window_forward_by_it() {
    let mut app = TestApp::new(editor());
    let [plans, _] = files(&app.test_folder());
    app.open_files([&plans]);
    let mut again = |opened| {
        let request = Request { opened, token: Some("a1".into()), ..Request::default() };
        app.engine_mut().host.open_request(request);
    };
    let opened = Opened { files: vec![FileRef::chosen(plans.path().into())], links: Vec::new() };
    again(opened);
    assert_eq!(claim(&mut app, 0), Some(Claim::Token("a1".into())));
    assert_eq!(app.windows(), 1);
}

#[test]
fn a_first_launch_with_a_link_brings_its_window_before_those_that_open_again() {
    let mut app = TestApp::new(collector().restores::<Reader>());
    app.run(Edit::Read);
    let mut app = app.restarted(Ending::SignOut, collector().restores::<Reader>());
    let opened = Opened { files: Vec::new(), links: vec!["notes://today/".parse().unwrap()] };
    app.asked = Some(Request { opened, token: Some("a1".into()), ..Request::default() });
    assert_eq!(titles(&mut app), ["Reader", "Nothing"]);
    assert_eq!(told(), ["Nothing: notes://today/ for the person"]);
    assert_eq!(claim(&mut app, 0), Some(Claim::Nobody));
    assert_eq!(claim(&mut app, 1), Some(Claim::Token("a1".into())));
}

#[test]
fn files_and_links_reach_the_window_the_person_used_last_as_one_command() {
    let mut app = TestApp::new(collector());
    let [plans, notes] = files(&app.test_folder());
    app.open_files([&plans, &notes]);
    assert_eq!(told(), ["Nothing: Plans.txt, Notes.txt for the person"]);
    assert_eq!(app.windows(), 1);
    app.open_link("notes://today/", Origin::Person);
    assert_eq!(told(), ["Nothing: notes://today/ for the person"]);
    assert_eq!(app.windows(), 1);
}

#[test]
fn a_link_a_client_followed_comes_as_the_app_s_and_is_marked_and_comes_up_behind() {
    let mut app = TestApp::new(collector());
    app.open_link("notes://today/", Origin::client("Notetaker"));
    assert_eq!(told(), ["Nothing: notes://today/ for the app"]);
    let chains = app.chains();
    let chain = chains.last().unwrap();
    assert_eq!(chain.origin, Origin::App);
    assert_eq!(chain.first, "link.open");
    assert_eq!(claim(&mut app, 0), Some(Claim::Nobody));
}

#[test]
fn a_window_of_a_file_a_client_sent_begins_with_its_mark() {
    let mut app = TestApp::new(editor());
    let [plans, notes] = files(&app.test_folder());
    let sent = |file: &TestFile| Opened {
        files: vec![FileRef::chosen(file.path().to_owned())],
        links: Vec::new(),
    };
    app.start();
    app.open(sent(&plans), Origin::Person);
    app.open(sent(&notes), Origin::client("Notetaker"));
    let host = &mut app.engine_mut().host;
    let roots: Vec<_> = host.windows().iter().map(WindowHost::root).collect();
    let marked: Vec<Vec<Origin>> = roots
        .into_iter()
        .map(|root| host.runtime_mut().marks_on(Address::Instance(root)))
        .map(|marks| marks.into_iter().map(|(_, mark)| mark.origin).collect())
        .collect();
    assert_eq!(marked, [vec![], vec![], vec![Origin::client("Notetaker")]]);
}

#[test]
fn an_app_with_both_has_windows_for_its_files_and_a_command_for_its_links() {
    let app = App::new("org.example.both").window(Editor::first).model(Shelf);
    let mut app = TestApp::new(app.opens_files(Editor::open).on_open(Shelve));
    let [plans, _] = files(&app.test_folder());
    app.open_files([&plans]);
    app.open_link("notes://today/", Origin::Person);
    assert_eq!(titles(&mut app), ["Plans.txt"]);
    assert_eq!(told(), ["shelf: notes://today/ for the person"]);
}

#[test]
fn a_launch_with_nothing_to_open_has_a_new_window_or_the_one_there_may_be() {
    let mut app = TestApp::new(editor());
    app.launch_again();
    assert_eq!(app.windows(), 2);
    drop(app);
    let mut one = TestApp::new(editor().single_window());
    one.launch_again();
    assert_eq!(one.windows(), 1);
    assert_eq!(claim(&mut one, 0), Some(Claim::Nobody));
    drop(one);
    // An app that opens no files has a window for a launch with one.
    let mut plain = TestApp::new(App::new("org.example.plain").window(Editor::first));
    let [plans, _] = files(&plain.test_folder());
    plain.open_files([&plans]);
    plain.open_files([&plans]);
    assert_eq!(plain.windows(), 2);
}

#[test]
fn a_window_comes_forward_for_the_person_and_behind_for_the_app_s_own_work() {
    let mut app = TestApp::new(editor());
    app.run(Edit::Another);
    app.run(Edit::Apart);
    assert_eq!(claim(&mut app, 0), None);
    assert_eq!(claim(&mut app, 1), Some(Claim::Person));
    assert_eq!(claim(&mut app, 2), Some(Claim::Nobody));
    let [plans, _] = files(&app.test_folder());
    app.open_files([&plans]);
    assert_eq!(claim(&mut app, 3), None);
    app.run(Edit::Find(FileRef::chosen(plans.path().into())));
    assert_eq!(claim(&mut app, 3), Some(Claim::Person));
}
