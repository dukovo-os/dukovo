// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a launch opens in the app, and on whose behalf the app's windows
//! come forward (sections 7.1, 7.2 and 7.7).

use std::cell::RefCell;
use std::time::Duration;

use dukui_platform::Claim;

use super::{Ending, TestApp, TestFile, TestFolder};
use crate::element::{Element, IntoElement};
use crate::host::WindowHost;
use crate::ids::Address;
use crate::launch::Request;
use crate::subscription::every;
use crate::window::Window;
use crate::{
    App, Attributes, Commands, Component, Cx, FileRef, Model, ModelCommands, ModelCx, Opened,
    Origin, Restore, Stored, Subscriptions, Text, col, subscriptions, text,
};

thread_local! {
    /// What the app was told it was opened with, in order.
    static TOLD: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn told() -> Vec<String> {
    TOLD.with_borrow_mut(std::mem::take)
}

/// Notes who asked for `opened`, what it holds, and a window made for it.
fn note(who: &str, by: &Origin, opened: &Opened) {
    let files = opened.files().iter().map(FileRef::name);
    let links = opened.links().iter().map(ToString::to_string);
    let what: Vec<String> = files.chain(links).collect();
    let by = if by.is_person() { "the person" } else { "the app" };
    let anew = if opened.has_new_window() { ", anew" } else { "" };
    TOLD.with_borrow_mut(|told| told.push(format!("{who}: {} for {by}{anew}", what.join(", "))));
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
    /// Closes the window.
    Close,
}

impl Commands for Edit {
    fn id(&self) -> &'static str {
        match self {
            Edit::Opened(_) => "edit.opened",
            Edit::Another => "edit.another",
            Edit::Apart => "edit.apart",
            Edit::Find(_) => "edit.find",
            Edit::Read => "edit.read",
            Edit::Close => "edit.close",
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
            Edit::Close => cx.close_window(),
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
    let opened = Opened { files: vec![FileRef::chosen(plans.path().into())], ..Opened::default() };
    again(opened);
    assert_eq!(claim(&mut app, 0), Some(Claim::Token("a1".into())));
    assert_eq!(app.windows(), 1);
}

#[test]
fn a_first_launch_with_a_link_brings_its_window_before_those_that_open_again() {
    let mut app = TestApp::new(collector().restores::<Reader>());
    app.run(Edit::Read);
    let mut app = app.restarted(Ending::SignOut, collector().restores::<Reader>());
    let opened = Opened { links: vec!["notes://today/".parse().unwrap()], ..Opened::default() };
    app.asked = Some(Request { opened, token: Some("a1".into()), ..Request::default() });
    assert_eq!(titles(&mut app), ["Reader", "Nothing"]);
    assert_eq!(told(), ["Nothing: notes://today/ for the person, anew"]);
    assert_eq!(claim(&mut app, 0), Some(Claim::Nobody));
    assert_eq!(claim(&mut app, 1), Some(Claim::Token("a1".into())));
}

#[test]
fn files_and_links_reach_the_window_the_person_used_last_as_one_command() {
    let mut app = TestApp::new(collector());
    let [plans, notes] = files(&app.test_folder());
    app.open_files([&plans, &notes]);
    assert_eq!(told(), ["Nothing: Plans.txt, Notes.txt for the person, anew"]);
    assert_eq!(app.windows(), 1);
    app.open_link("notes://today/", Origin::Person);
    assert_eq!(told(), ["Nothing: notes://today/ for the person"]);
    assert_eq!(app.windows(), 1);
}

#[test]
fn a_link_a_client_followed_comes_as_the_app_s_and_is_marked_and_comes_up_behind() {
    let mut app = TestApp::new(collector());
    app.open_link("notes://today/", Origin::client("Notetaker"));
    assert_eq!(told(), ["Nothing: notes://today/ for the app, anew"]);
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
        ..Opened::default()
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

/// An app whose links to a page have a window each.
fn pages() -> App {
    collector().opens_links(|link| {
        let page = link.as_str().strip_prefix("page://")?.to_owned();
        Some(Window::new(Editor(page.clone())).unique(page))
    })
}

#[test]
fn an_app_started_with_a_link_that_has_a_window_opens_that_and_not_its_first() {
    let mut app = TestApp::new(pages());
    app.open_link("page://one", Origin::Person);
    assert_eq!(titles(&mut app), ["one"]);
    app.open_link("page://two", Origin::Person);
    app.open_link("page://one", Origin::Person);
    assert_eq!(titles(&mut app), ["one", "two"]);
    assert_eq!(claim(&mut app, 0), Some(Claim::Nobody), "it came forward");
    assert_eq!(told(), Vec::<String>::new());
}

#[test]
fn links_without_a_window_of_their_own_come_as_a_command() {
    let mut app = TestApp::new(pages());
    let links = ["page://one", "notes://today"].map(|link| link.parse().unwrap()).to_vec();
    app.asked =
        Some(Request { opened: Opened { links, ..Opened::default() }, ..Request::default() });
    assert_eq!(titles(&mut app), ["one"]);
    assert_eq!(told(), ["one: notes://today for the person"]);
}

#[test]
fn each_kind_of_window_takes_the_links_that_are_its_own() {
    let mut app = TestApp::new(pages().opens_links(|link| {
        let name = link.as_str().split_once("://")?.1.to_owned();
        (name == "one" || name == "two").then(|| Window::new(Editor(format!("also {name}"))))
    }));
    app.open_link("page://one", Origin::Person);
    app.open_link("part://two", Origin::Person);
    assert_eq!(titles(&mut app), ["one", "also two"], "the first that gives a window has it");
    assert_eq!(told(), Vec::<String>::new());
}

#[test]
fn what_is_opened_together_has_one_window_and_what_has_none_goes_its_own_way() {
    let mut app = TestApp::new(pages().opens_files(Editor::open).opens_together(|opened| {
        let [link] = opened.links() else { return None };
        (link.as_str() == "side://by/side").then(|| {
            let names: Vec<_> = opened.files().iter().map(FileRef::name).collect();
            Window::new(Editor(names.join(" and ")))
        })
    }));
    let files = files(&app.test_folder());
    let [plans, notes] = files.each_ref().map(|file| file.path().as_os_str());
    app.launch_with(["side://by/side".as_ref(), plans, notes]);
    assert_eq!(titles(&mut app), ["Plans.txt and Notes.txt"], "and no first window");
    app.launch_with(["page://one".as_ref(), plans]);
    assert_eq!(titles(&mut app), ["Plans.txt and Notes.txt", "Plans.txt", "one"]);
    app.launch_again();
    assert_eq!(app.windows(), 4, "nothing to open is no request to look at");
    assert_eq!(told(), Vec::<String>::new());
}

/// How many seconds a transfer has left.
struct Transfer(u32);

#[derive(Clone, Debug, PartialEq)]
struct Second;

impl ModelCommands for Second {
    type Model = Transfer;
}

impl Commands for Second {
    fn id(&self) -> &'static str {
        "transfer.second"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

impl Model for Transfer {
    type Command = Second;

    fn run(&mut self, Second: Second, _cx: &mut ModelCx<Self>) {
        self.0 -= 1;
    }

    fn subscriptions(&self) -> Subscriptions<Second> {
        let second = every(Duration::from_secs(1), |_| Second).in_background();
        subscriptions![(self.0 > 0).then_some(second)]
    }
}

#[test]
fn an_app_goes_on_without_a_window_while_its_model_has_it_stay() {
    let app = App::new("org.example.transfer").window(Editor::first).model(Transfer(3));
    // The first second is over at once.
    let mut app = TestApp::new(app.stays_while(|transfer: &Transfer| transfer.0 > 0));
    app.run(Edit::Close);
    assert!(app.is_running());
    app.launch_again();
    assert_eq!(titles(&mut app), ["Nothing"], "a launch opens a window in it");
    app.run(Edit::Close);
    app.advance(Duration::from_secs(1));
    assert!(app.is_running());
    app.advance(Duration::from_secs(1));
    assert!(!app.is_running());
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

#[cfg(any(target_os = "linux", target_os = "radix"))]
#[test]
fn a_launch_that_waits_ends_as_the_window_of_its_file_closes() {
    use crate::launch::single::{self, Joined, Service};

    let mut app = TestApp::new(editor());
    let folder = app.test_folder();
    let [plans, notes] = files(&folder);
    app.open_files([&notes]);
    let runs = folder.path().join("runs");
    std::fs::create_dir(&runs).unwrap();
    let patience = std::time::Duration::from_secs(20);
    let join = |request: &Request| {
        single::join(&runs, "org.example.editor", request, &Service::Brought, patience).unwrap()
    };
    let Joined::App(serving) = join(&Request::default()) else { panic!("nobody else runs") };
    app.engine_mut().host.serve(Some(serving));
    let opened = Opened { files: vec![FileRef::chosen(plans.path().into())], ..Opened::default() };
    let request = Request { opened, waits: true, ..Request::default() };
    let at = runs.clone();
    let launch = std::thread::spawn(move || {
        single::join_and_wait(&at, "org.example.editor", &request, patience, || panic!("it runs"))
    });
    let begun = std::time::Instant::now();
    while app.windows() < 2 {
        assert!(begun.elapsed() < patience, "the file does not open");
        std::thread::sleep(std::time::Duration::from_millis(5));
        app.settle();
    }
    assert!(!launch.is_finished());
    app.window(1).close();
    app.settle();
    launch.join().unwrap().unwrap();
    assert_eq!(app.windows(), 1);
}
