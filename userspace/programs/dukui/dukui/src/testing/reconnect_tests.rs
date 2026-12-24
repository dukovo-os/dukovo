// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app whose window server ends (section 25.4): what goes on without
//! one, what every window comes back with on the next, and how an app that
//! finds none ends.

use std::time::{Duration, Instant};

use dukui_platform::{Event, PlatformError, Role as Shell, WindowId};

use super::{Ending, TestApp};
use crate::access::{Action, Role};
use crate::element::{Element, IntoElement};
use crate::layout::{Arrangement, Vector, arrange, scroll};
use crate::window::Window;
use crate::{
    App, Attributes, Commands, Component, Cx, Restore, SetsValue, Stored, Text, button, col,
    dialog, popover_button, text, text_field,
};

#[derive(Clone, Debug, PartialEq)]
enum Cmd {
    Count,
    Name(String),
    Ask,
    Answer,
    Tool,
    Other,
    Private,
    Summon,
    Menu(bool),
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Count => "page.count",
            Cmd::Name(_) => "page.name",
            Cmd::Ask => "page.ask",
            Cmd::Answer => "page.answer",
            Cmd::Tool => "page.tool",
            Cmd::Other => "page.other",
            Cmd::Private => "page.private",
            Cmd::Summon => "page.summon",
            Cmd::Menu(_) => "page.menu",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Cmd::Summon => Attributes::new().global_shortcut("Ctrl+Alt+M"),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(self.id().trim_start_matches("page.")))
    }
}

impl SetsValue<bool> for Cmd {
    fn with_value(self, value: bool) -> Cmd {
        Cmd::Menu(value)
    }
}

impl SetsValue<String> for Cmd {
    fn with_value(self, value: String) -> Cmd {
        Cmd::Name(value)
    }
}

/// A window with a field, a list of lines, a menu and a question.
#[derive(Default)]
struct Page {
    count: u32,
    name: String,
    asks: bool,
    menu: bool,
}

#[derive(Stored, Clone, Debug, Default, PartialEq)]
struct PageSaved {
    count: u32,
    name: String,
}

impl Component for Page {
    type Command = Cmd;

    fn start(&self, cx: &mut Cx<Page>) {
        cx.global_shortcut(Cmd::Summon);
    }

    fn view(&self) -> Element<Cmd> {
        let lines = (0..100).map(|line| text(Text::data(&format!("Line {line}"))));
        let lines =
            arrange(Arrangement::Col, lines.map(IntoElement::into_element).collect::<Vec<_>>());
        let asked = self.asks.then(|| dialog(text(Text::verbatim("Sure?"))).button(Cmd::Answer));
        col![
            text(Text::data(&format!("Counted {}", self.count))),
            text_field(&self.name, Cmd::Name),
            button(Cmd::Count),
            button(Cmd::Ask),
            popover_button(self.menu, Cmd::Menu, || text(Text::verbatim("More")).into_element()),
            scroll(lines).id("lines"),
        ]
        .dialog(asked)
        .into_element()
    }

    fn run(&mut self, command: Cmd, cx: &mut Cx<Page>) {
        match command {
            Cmd::Count | Cmd::Summon => self.count += 1,
            Cmd::Name(name) => self.name = name,
            Cmd::Ask => self.asks = true,
            Cmd::Answer => self.asks = false,
            Cmd::Tool => {
                cx.open_window(Window::new(Page::default()).owned().size(300.0, 200.0));
            }
            Cmd::Other => {
                cx.open_window(Window::new(Page::default()));
            }
            Cmd::Private => {
                cx.open_window(Window::new(Page::default()).private());
            }
            Cmd::Menu(open) => self.menu = open,
        }
    }
}

impl Restore for Page {
    type Saved = PageSaved;

    fn name(&self) -> String {
        if self.name.is_empty() { "untitled".into() } else { self.name.clone() }
    }

    fn save(&self) -> PageSaved {
        PageSaved { count: self.count, name: self.name.clone() }
    }

    fn restore(saved: PageSaved) -> Page {
        Page { count: saved.count, name: saved.name, ..Page::default() }
    }
}

fn pages() -> App {
    App::new("org.example.pages").window(Page::default).restores::<Page>()
}

impl TestApp {
    /// The window server ends, and the app's wait finds it gone.
    fn end_server(&mut self) {
        self.settle();
        let host = &mut self.engine_mut().host;
        host.platform_mut().end_server();
        host.wait(Instant::now()).expect("the app goes on without a window server");
        self.settle();
    }

    /// The window server is there again, and the app finds it at its next
    /// try, a second later.
    fn start_server(&mut self) {
        self.engine_mut().host.platform_mut().start_server();
        self.elapse(Duration::from_secs(1));
    }

    /// Lets `time` pass, and what a new window server says in it reach
    /// the app.
    fn elapse(&mut self, time: Duration) {
        self.advance(time);
        self.settle();
    }

    /// Whether the window the test drives is open on a window server.
    fn is_shown(&self) -> bool {
        let host = &self.engine().host;
        host.is_connected() && host.platform().title(self.engine().window()).is_some()
    }

    fn shell(&self) -> Option<Shell> {
        self.engine().host.platform().role(self.engine().window())
    }

    fn name(&self) -> Option<String> {
        let window = self.engine().window();
        self.engine().host.platform().name(window).map(str::to_owned)
    }

    fn platform_window(&self) -> WindowId {
        self.engine().window()
    }
}

/// How far down the first line is from the window's top.
fn first_line(app: &mut TestApp) -> i32 {
    app.find(Role::Label, "Line 0").place().expect("the line is laid out")[1]
}

#[test]
fn every_window_opens_again_with_all_it_held() {
    let mut app = TestApp::new(pages());
    app.click(Role::Button, "count");
    app.send_as(Cmd::Tool, crate::Origin::Person);
    app.window(0);
    app.scroll(Role::Label, "Line 3", Vector::new(0.0, 200.0));
    app.click(Role::TextField, "name");
    app.type_text("Plan");
    let before = app.platform_window();
    let line = first_line(&mut app);

    app.end_server();
    app.start_server();
    assert_eq!(app.windows(), 2);
    app.window(0);
    assert_ne!(app.platform_window(), before, "a window of another connection");
    assert!(app.is_shown(), "drawn whole, with nothing asked of the person");
    // The reader is told of the whole window, which is as it was.
    app.find(Role::Label, "Counted 1");
    assert_eq!(first_line(&mut app), line);
    assert_eq!(app.focused().map(|found| found.value()).as_deref(), Some("Plan"));
    app.type_text("s");
    assert_eq!(app.find(Role::TextField, "name").value(), "Plans");
    app.click(Role::Button, "count");
    app.find(Role::Label, "Counted 2");
    let owner = app.platform_window();
    app.window(1);
    assert_eq!(app.shell(), Some(Shell::Dialog { parent: owner, modal: false }));
}

#[test]
fn the_app_goes_on_with_no_window_server_and_tries_ever_less_often() {
    let mut app = TestApp::new(pages());
    app.end_server();
    // Commands run, and windows open, whether or not anyone sees them.
    app.send_as(Cmd::Count, crate::Origin::App);
    app.send_as(Cmd::Other, crate::Origin::App);
    app.send_as(Cmd::Ask, crate::Origin::App);
    // The tries are at 0, 1, 3 and 7 seconds, and then every 5.
    for wait in [1, 2, 4] {
        app.elapse(Duration::from_secs(wait));
    }
    app.engine_mut().host.platform_mut().start_server();
    app.elapse(Duration::from_millis(4_500));
    assert!(!app.is_shown(), "11.5 seconds");
    app.elapse(Duration::from_millis(500));
    assert!(app.is_shown(), "12 seconds");
    app.window(0);
    app.find(Role::Dialog, "Sure?");
    app.click(Role::Button, "answer");
    app.find(Role::Label, "Counted 1");
    assert_eq!(app.windows(), 2);
    app.window(1);
    assert!(app.is_shown());
}

#[test]
fn a_popup_and_what_is_held_end_with_the_connection_and_a_dialog_stays() {
    let mut app = TestApp::new(pages());
    app.click(Role::ToggleButton, "menu");
    assert_eq!(app.surfaces().len(), 1, "the popover is open");
    app.end_server();
    app.start_server();
    assert_eq!(app.surfaces().len(), 0, "it closed, as one the person left does");

    app.click(Role::Button, "ask");
    let dialog = app.surfaces()[0].0;
    app.end_server();
    app.start_server();
    let surfaces = app.surfaces();
    assert_eq!(surfaces.len(), 1, "{surfaces:?}");
    assert_ne!(surfaces[0].0, dialog);
    let shell = app.engine().host.platform().role(surfaces[0].0);
    let parent = app.platform_window();
    assert_eq!(shell, Some(Shell::Dialog { parent, modal: true }));
    assert_eq!(app.focused().map(|found| found.text()).as_deref(), Some("answer"));
    app.press("Enter");
    app.expect_none(Role::Dialog, "Sure?");
}

#[test]
fn the_shortcuts_and_the_clipboard_are_those_of_the_new_window_server() {
    let mut app = TestApp::new(pages());
    app.click(Role::TextField, "name");
    app.type_text("Plan");
    app.press("Ctrl+A Ctrl+C");
    app.end_server();
    app.start_server();
    app.press_global("Ctrl+Alt+M");
    app.find(Role::Label, "Counted 1");
    assert_eq!(app.clipboard(), None, "the copy went with the window server");
    app.press("Ctrl+C");
    assert!(app.clipboard().is_some());
}

#[test]
fn a_window_has_a_lasting_name_no_other_has_and_a_private_one_none() {
    let mut app = TestApp::new(pages());
    app.send_as(Cmd::Other, crate::Origin::Person);
    app.window(0);
    app.send_as(Cmd::Private, crate::Origin::Person);
    let names: Vec<Option<String>> = (0..3)
        .map(|n| {
            app.window(n);
            app.name()
        })
        .collect();
    let named = |name: &str| Some(name.to_owned());
    assert_eq!(names, [named("Page:untitled"), named("Page:untitled 2"), None]);
    app.window(0);
    app.find(Role::TextField, "name").perform(Action::Focus);
    app.type_text("Plan");
    assert_eq!(app.name(), named("Page:Plan"), "the name follows the page's");
    let long = "x".repeat(300);
    app.type_text(&long);
    let short = app.name().expect("a name");
    assert!(short.len() <= dukui_platform::NAME_MOST && !short.contains("xxx"), "{short}");

    app.end_server();
    app.start_server();
    assert_eq!(app.name(), Some(short));
    app.window(2);
    assert_eq!(app.name(), None);
}

#[test]
fn an_app_with_no_window_server_for_a_minute_saves_its_windows_and_ends() {
    let mut app = TestApp::new(pages());
    app.click(Role::Button, "count");
    app.end_server();
    app.elapse(Duration::from_secs(58));
    assert!(app.is_running());
    let engine = app.engine_mut();
    engine.pass(2_000_000_000);
    assert!(matches!(engine.host.turn(), Err(PlatformError::Gone)));
    app.engine = None;

    let mut app = app.restarted(Ending::Crash, pages());
    app.find(Role::Label, "Counted 1");
}

#[test]
fn a_second_connection_is_not_taken_for_a_lost_one() {
    let mut app = TestApp::new(pages());
    app.settle();
    let window = app.platform_window();
    app.engine_mut().host.platform_mut().push(Event::Connected);
    app.settle();
    assert_eq!(app.platform_window(), window, "a connection the app did not ask for");
}

/// A window that shows its progress on the taskbar button and counts there.
#[derive(Default)]
struct Loading {
    count: u32,
}

impl Component for Loading {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        col![button(Cmd::Count)].taskbar_progress(Some(0.25))
    }

    fn run(&mut self, _: Cmd, cx: &mut Cx<Loading>) {
        self.count += 1;
        cx.set_badge(Some(self.count));
    }
}

#[test]
fn a_new_window_server_is_told_the_taskbar_button_s_count_and_progress() {
    let mut app = TestApp::new(App::new("org.example.loading").window(Loading::default));
    app.send_as(Cmd::Count, crate::Origin::App);
    app.settle();

    app.end_server();
    app.start_server();
    let window = app.platform_window();
    let platform = app.engine().host.platform();
    assert_eq!((platform.badge(), platform.on_taskbar(window).0), (1, Some(0.25)));

    // Counted while there is no window server to tell.
    app.end_server();
    app.send_as(Cmd::Count, crate::Origin::App);
    app.start_server();
    assert_eq!(app.engine().host.platform().badge(), 2);
}
