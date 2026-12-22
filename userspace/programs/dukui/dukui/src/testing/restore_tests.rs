// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Windows that come back (sections 21.2 and 21.3): what each comes back
//! with after the person signs out, quits or the app crashes, and what
//! happens to one whose state cannot be read or ends the app.

use std::cell::Cell;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use dukui_platform::Claim;

use super::{Ending, TestApp};
use crate::access::{Action, Role};
use crate::element::{Element, IntoElement};
use crate::layout::{Arrangement, Vector, arrange, pane, scroll, split};
use crate::window::Window;
use crate::{
    App, Attributes, Commands, Component, Cx, FileRef, FileToken, Restore, Stored, Text, button,
    col, log, text,
};

thread_local! {
    /// The version of the note's saved state that `restore` takes as one
    /// it cannot open, as a bug in an app would.
    static BROKEN: Cell<bool> = const { Cell::new(false) };
}

#[derive(Clone, Debug, PartialEq)]
enum Cmd {
    Open(u16),
    Private,
    Tool,
    Count,
    Rename,
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Open(_) => "note.open",
            Cmd::Private => "note.private",
            Cmd::Tool => "note.tool",
            Cmd::Count => "note.count",
            Cmd::Rename => "note.rename",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::data(&format!("{self:?}")))
    }
}

/// A window of a numbered note, which counts.
struct Note {
    number: u16,
    count: u16,
}

#[derive(Stored, Clone, Debug, Default, PartialEq)]
struct NoteSaved {
    number: u16,
    count: u16,
}

impl Note {
    fn new(number: u16) -> Note {
        Note { number, count: 0 }
    }
}

impl Component for Note {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let lines = (0..100).map(|line| text(Text::data(&format!("Line {line}"))));
        let lines =
            arrange(Arrangement::Col, lines.map(IntoElement::into_element).collect::<Vec<_>>());
        let controls = col![
            text(Text::data(&format!("Note {} counted {}", self.number, self.count))),
            button(Cmd::Count).id("count"),
            button(Cmd::Open(2)).id("open"),
            button(Cmd::Private),
            button(Cmd::Tool),
            button(Cmd::Rename),
        ];
        split([
            pane(controls).min_width(100.0).title(Text::verbatim("Controls")),
            pane(scroll(lines).id("lines")).min_width(100.0).title(Text::verbatim("Page")),
        ])
        .id("panes")
        .into_element()
    }

    fn run(&mut self, command: Cmd, cx: &mut Cx<Note>) {
        match command {
            Cmd::Open(number) => {
                cx.open_window(Window::new(Note::new(number)).unique(number));
            }
            Cmd::Private => {
                cx.open_window(Window::new(Note::new(90)).private());
            }
            Cmd::Tool => {
                cx.open_window(Window::new(Note::new(80)).owned().size(300.0, 200.0));
            }
            Cmd::Count => self.count += 1,
            Cmd::Rename => self.number += 100,
        }
    }
}

impl Restore for Note {
    type Saved = NoteSaved;

    fn name(&self) -> String {
        format!("note:{}", self.number)
    }

    fn save(&self) -> NoteSaved {
        NoteSaved { number: self.number, count: self.count }
    }

    fn restore(saved: NoteSaved) -> Note {
        assert!(!BROKEN.get(), "a note that cannot be opened");
        Note { number: saved.number, count: saved.count }
    }
}

/// A window of a file.
struct Page(FileToken);

#[derive(Stored, Clone, Default)]
struct PageSaved {
    file: Option<FileToken>,
}

impl Page {
    fn open(file: FileRef) -> Window<Page> {
        Window::new(Page(file.keep())).unique(file)
    }
}

impl Component for Page {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        text(Text::data("Page")).into_element()
    }

    fn run(&mut self, _command: Cmd, _cx: &mut Cx<Page>) {}
}

impl Restore for Page {
    type Saved = PageSaved;

    fn name(&self) -> String {
        self.0.window_name()
    }

    fn save(&self) -> PageSaved {
        PageSaved { file: Some(self.0.clone()) }
    }

    fn restore(saved: PageSaved) -> Page {
        Page(saved.file.expect("each page has a file"))
    }
}

fn pages() -> App {
    App::new("org.example.pages")
        .window(|| Page(FileRef::at("/nothing").keep()))
        .opens_files(Page::open)
        .restores::<Page>()
}

fn notes() -> App {
    App::new("org.example.notes").window(|| Note::new(1)).restores::<Note>()
}

fn own_file(app: &TestApp, name: &str) -> PathBuf {
    app.data_folder().join(".dukui").join(name)
}

/// The words of each window's first line, by the window.
fn titles(app: &mut TestApp) -> Vec<String> {
    (0..app.windows())
        .map(|n| {
            app.window(n);
            app.find_containing(Role::Label, "Note ").text()
        })
        .collect()
}

fn select(app: &mut TestApp, n: usize) {
    app.window(n);
}

/// How far down the first line of the page is from the window's top, less
/// than nothing once it is scrolled out of sight.
fn first_line(app: &mut TestApp) -> i32 {
    app.find(Role::Label, "Line 0").place().expect("the line is laid out")[1]
}

fn controls_width(app: &mut TestApp) -> i32 {
    app.find(Role::Group, "Controls").place().expect("the pane shows")[2]
}

#[test]
fn every_window_comes_back_after_a_sign_out_with_what_it_held() {
    let mut app = TestApp::new(notes());
    app.click(Role::Button, "Count");
    app.click(Role::Button, "Open(2)");
    select(&mut app, 1);
    app.click(Role::Button, "Count");
    app.click(Role::Button, "Count");
    assert_eq!(titles(&mut app), ["Note 1 counted 1", "Note 2 counted 2"]);

    let mut app = app.restarted(Ending::SignOut, notes());
    assert_eq!(titles(&mut app), ["Note 1 counted 1", "Note 2 counted 2"]);
    select(&mut app, 0);
    app.click(Role::Button, "Open(2)");
    assert_eq!(app.windows(), 2, "the window restored has its `.unique` key");
}

#[test]
fn a_restored_window_of_a_file_is_not_that_of_another_file_of_its_name() {
    let mut app = TestApp::new(pages());
    let folder = app.test_folder();
    let first = folder.file("a/README.md", "a");
    let second = folder.file("b/README.md", "b");
    app.open_files([&first]);

    let mut app = app.restarted(Ending::SignOut, pages());
    assert_eq!(app.windows(), 1);
    app.open_files([&second]);
    assert_eq!(app.windows(), 2, "the other file has a window of its own");
    app.open_files([&first]);
    app.open_files([&second]);
    assert_eq!(app.windows(), 2, "and each comes forward");
}

#[test]
fn the_last_window_that_opens_comes_forward_when_the_last_saved_one_does_not() {
    let mut app = TestApp::new(notes());
    app.click(Role::Button, "Open(2)");
    let app = app.restarted(Ending::SignOut, notes());
    let file = own_file(&app, "windows.toml");
    let saved = fs::read_to_string(&file).unwrap();
    let kind = "component = \"Note\"";
    let last = saved.rfind(kind).expect("the last window is a note");
    let gone = saved[last..].replacen(kind, "component = \"Gone\"", 1);
    fs::write(&file, saved[..last].to_owned() + &gone).unwrap();

    let mut app = app;
    assert_eq!(titles(&mut app), ["Note 2 counted 0"]);
    let engine = app.engine();
    let claim = engine.host.platform().claim(engine.window());
    assert_ne!(claim, Some(&Claim::Nobody), "it opens in front, as the app's first window does");
}

#[test]
fn a_window_comes_back_scrolled_split_and_focused_as_it_was() {
    let mut app = TestApp::new(notes());
    app.scroll(Role::Label, "Line 3", Vector::new(0.0, 200.0));
    app.find(Role::Separator, "Resize panes").perform(Action::Focus);
    app.press("Right Right Right");
    app.find(Role::Button, "Open(2)").perform(Action::Focus);
    app.settle();
    let (line, width) = (first_line(&mut app), controls_width(&mut app));

    let mut app = app.restarted(Ending::SignOut, notes());
    app.settle();
    assert_eq!(first_line(&mut app), line);
    assert_eq!(controls_width(&mut app), width);
    assert_eq!(app.focused().map(|found| found.text()).as_deref(), Some("Open(2)"));
}

#[test]
fn an_app_that_was_quit_opens_its_first_window_as_it_was_left() {
    let mut app = TestApp::new(notes());
    app.click(Role::Button, "Count");
    app.click(Role::Button, "Open(2)");
    select(&mut app, 0);
    app.scroll(Role::Label, "Line 3", Vector::new(0.0, 200.0));
    app.settle();
    let line = first_line(&mut app);

    let mut app = app.restarted(Ending::Quit, notes());
    assert_eq!(titles(&mut app), ["Note 1 counted 0"], "a new window, not a restored one");
    assert_eq!(first_line(&mut app), line, "but of the same name, so at the same place");
}

#[test]
fn a_crash_loses_what_changed_since_the_last_save() {
    let mut app = TestApp::new(notes());
    app.click(Role::Button, "Count");
    app.advance(Duration::from_secs(29));
    assert!(!own_file(&app, "windows.toml").exists(), "30 seconds have not passed");
    app.advance(Duration::from_secs(1));
    app.click(Role::Button, "Count");

    let mut app = app.restarted(Ending::Crash, notes());
    assert_eq!(titles(&mut app), ["Note 1 counted 1"]);
}

#[test]
fn a_new_window_has_the_arrangement_of_its_kind_and_not_the_place() {
    let mut app = TestApp::new(notes());
    let line = first_line(&mut app);
    app.scroll(Role::Label, "Line 3", Vector::new(0.0, 200.0));
    app.find(Role::Separator, "Resize panes").perform(Action::Focus);
    app.press("Right Right Right");
    app.settle();
    let width = controls_width(&mut app);
    app.click(Role::Button, "Open(2)");
    select(&mut app, 1);
    app.settle();
    assert_eq!(controls_width(&mut app), width);
    assert_eq!(first_line(&mut app), line);
}

#[test]
fn a_private_window_is_never_saved_and_an_owned_one_comes_with_its_owner() {
    let mut app = TestApp::new(notes());
    app.click(Role::Button, "Tool");
    select(&mut app, 0);
    app.click(Role::Button, "Private");
    // What the private window owns goes with it.
    select(&mut app, 2);
    app.click(Role::Button, "Tool");
    assert_eq!(app.windows(), 4);
    app.advance(Duration::from_secs(30));
    for file in ["windows.toml", "places.toml"] {
        let saved = fs::read_to_string(own_file(&app, file)).unwrap();
        assert!(!saved.contains("note:90"), "{file} names the private window: {saved}");
    }

    let mut app = app.restarted(Ending::SignOut, notes());
    assert_eq!(titles(&mut app), ["Note 1 counted 0", "Note 80 counted 0"]);
    select(&mut app, 0);
    app.press("Ctrl+W");
    assert!(!app.is_running(), "the owned window closes with its owner");
}

#[test]
fn a_window_whose_state_cannot_be_read_opens_as_new_and_the_others_come_back() {
    let mut app = TestApp::new(notes());
    app.click(Role::Button, "Count");
    app.click(Role::Button, "Open(2)");
    select(&mut app, 1);
    app.click(Role::Button, "Count");
    let app = app.restarted(Ending::SignOut, notes());
    let file = own_file(&app, "windows.toml");
    let saved = fs::read_to_string(&file).unwrap();
    // The first window's state is of a version this build does not know.
    let newer = saved.replacen("[windows.saved]", "[windows.saved]\nstored-version = 9", 1);
    assert_ne!(newer, saved, "{saved}");
    fs::write(&file, &newer).unwrap();

    let mut app = app;
    log::take();
    assert_eq!(titles(&mut app), ["Note 1 counted 0", "Note 2 counted 1"]);
    let lines = log::take();
    let why = "the Note window note:1 opens as a new one, since what was saved of it cannot be \
               read: a newer version of the app wrote it";
    assert!(lines.iter().any(|line| line.contains(why)), "{lines:?}");
    assert_eq!(fs::read_to_string(own_file(&app, "windows-unread.toml")).unwrap(), newer);
}

#[test]
fn keys_this_build_does_not_know_stay_in_a_window_s_state() {
    let mut app = TestApp::new(notes());
    app.click(Role::Button, "Count");
    let mut app = app.restarted(Ending::SignOut, notes());
    let file = own_file(&app, "windows.toml");
    let saved = fs::read_to_string(&file).unwrap();
    fs::write(&file, saved.replacen("[windows.saved]", "[windows.saved]\nink = \"blue\"", 1))
        .unwrap();
    app.click(Role::Button, "Count");
    let app = app.restarted(Ending::SignOut, notes());
    let saved = fs::read_to_string(&file).unwrap();
    assert!(saved.contains("ink = \"blue\"") && saved.contains("count = 2"), "{saved}");
    drop(app);
}

#[test]
fn a_restore_that_ends_the_app_is_not_tried_again_until_the_person_asks() {
    let mut app = TestApp::new(notes());
    app.click(Role::Button, "Count");
    let app = app.restarted(Ending::SignOut, notes());
    let marker = own_file(&app, "restoring");
    let held = own_file(&app, "windows-held.toml");
    let folder = app.data_folder();

    // The restored window ends the app before ten seconds have passed.
    let mut app = app;
    assert_eq!(titles(&mut app), ["Note 1 counted 1"]);
    app.advance(Duration::from_secs(9));
    assert!(marker.exists() && !held.exists());

    let mut app = app.restarted(Ending::Crash, notes());
    assert_eq!(app.data_folder(), folder);
    assert_eq!(titles(&mut app), ["Note 1 counted 0"]);
    app.find_containing(Role::Status, "Your windows from last time were not opened");
    assert!(!marker.exists() && held.exists());
    app.click(Role::Button, "Restore Windows");
    app.settle();
    assert_eq!(titles(&mut app), ["Note 1 counted 0", "Note 1 counted 1"]);
    assert!(marker.exists() && held.exists());
    app.advance(Duration::from_secs(10));
    assert!(!marker.exists() && !held.exists(), "the windows showed for ten seconds");
}

#[test]
fn a_component_whose_restore_panics_ends_the_app_once() {
    let mut app = TestApp::new(notes());
    app.click(Role::Button, "Count");
    let mut app = app.restarted(Ending::SignOut, notes());
    BROKEN.set(true);
    let started = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.windows()));
    assert!(started.is_err());
    let mut app = app.restarted(Ending::Crash, notes());
    assert_eq!(titles(&mut app), ["Note 1 counted 0"]);
    app.click(Role::Button, "Not Now");
    app.settle();
    app.expect_none(Role::Button, "Restore Windows");
}

#[test]
fn a_window_is_saved_under_the_name_it_has_now() {
    let mut app = TestApp::new(notes());
    app.click(Role::Button, "Rename");
    let app = app.restarted(Ending::SignOut, notes());
    let saved = fs::read_to_string(own_file(&app, "windows.toml")).unwrap();
    assert!(saved.contains("name = \"note:101\""), "{saved}");
}

#[test]
#[should_panic(expected = "the app restores a component named Note already")]
fn a_component_is_restored_once() {
    let _ = notes().restores::<Note>();
}
