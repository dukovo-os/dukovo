// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the windows of one app share: the turn that carries out what one
//! leaves for the others with no event after it, the states of commands,
//! the global shortcuts, the Preferences window, and what windowd is told
//! of each window (sections 7.1 to 7.3 and 7.8).

use std::cell::Cell;
use std::time::Duration;

use dukui_platform::{Event, HintKind, Hints, Size, WindowId, WindowState};

use super::TestApp;
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::window::{Window, WindowKind};
use crate::{
    App, Attributes, CommandState, Commands, Component, Cx, Model, ModelCommands, ModelCx, Part,
    Shared, SizeClass, Text, button, col, menu, menu_bar, part, text,
};

thread_local! {
    /// How often the unseen component's view was built.
    static VIEWED: Cell<u32> = const { Cell::new(0) };
}

/// Whether the desk is locked, which every window's Send reads.
#[derive(Default)]
struct Lock {
    locked: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum LockCommand {
    Toggle,
}

impl Commands for LockCommand {
    fn id(&self) -> &'static str {
        "lock.toggle"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl ModelCommands for LockCommand {
    type Model = Lock;
}

impl Model for Lock {
    type Command = LockCommand;

    fn run(&mut self, _: LockCommand, _: &mut ModelCx<Lock>) {
        self.locked = !self.locked;
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Do {
    Another,
    Private,
    Tool,
    Sized,
    Send,
    Edit,
    Look,
    Counted,
    Popped,
    Lock,
    Inbox,
    Drafts,
    Summon,
}

impl Commands for Do {
    fn id(&self) -> &'static str {
        match self {
            Do::Another => "do.another",
            Do::Private => "do.private",
            Do::Tool => "do.tool",
            Do::Sized => "do.sized",
            Do::Send => "do.send",
            Do::Edit => "do.edit",
            Do::Look => "do.look",
            Do::Counted => "do.counted",
            Do::Popped => "do.popped",
            Do::Lock => "do.lock",
            Do::Inbox => "do.inbox",
            Do::Drafts => "do.drafts",
            Do::Summon => "do.summon",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Do::Summon => Attributes::new().global_shortcut("Ctrl+Alt+M"),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Do::Another => "Another",
            Do::Private => "Private",
            Do::Tool => "Tool",
            Do::Sized => "Sized",
            Do::Send => "Send",
            Do::Edit => "Edit",
            Do::Look => "Look",
            Do::Counted => "Counted",
            Do::Popped => "Popped",
            Do::Lock => "Toggle Lock",
            Do::Inbox => "Inbox",
            Do::Drafts => "Drafts",
            Do::Summon => "Summon",
        }))
    }
}

/// A window of the app's first kind.
struct Mail {
    lock: Shared<Lock>,
    edited: bool,
    summoned: u32,
    /// The tab that pops out into a window of its own.
    tab: Option<Part<Tab>>,
}

impl Mail {
    fn new() -> Mail {
        Mail { lock: Shared::of_app(), edited: false, summoned: 0, tab: Some(Part::new(Tab)) }
    }
}

impl Component for Mail {
    type Command = Do;

    fn start(&self, cx: &mut Cx<Mail>) {
        cx.global_shortcut(Do::Summon);
    }

    fn view(&self) -> Element<Do> {
        let class = match crate::system::size_class() {
            SizeClass::Compact => "Compact",
            SizeClass::Regular => "Regular",
            SizeClass::Expanded => "Expanded",
        };
        let popped = |command: &Pop| (*command == Pop::Out).then_some(Do::Popped);
        let tab = part!(self.tab).map_or_else(
            || text(Text::verbatim("Popped out")).into_element(),
            |tab| tab.on_command(popped).into_element(),
        );
        col![
            menu_bar![menu::file![], menu::edit![], menu::help![]],
            button(Do::Another),
            button(Do::Private),
            button(Do::Tool),
            button(Do::Sized),
            button(Do::Send),
            button(Do::Edit),
            button(Do::Look),
            button(Do::Counted),
            button(Do::Lock),
            text(Text::verbatim(class)),
            text(Text::data(&format!("Summoned {}", self.summoned))),
            col![button(Do::Inbox)].window_title(Text::verbatim("Inbox")),
            col![button(Do::Drafts)].window_title(Text::verbatim("Drafts")),
            tab,
        ]
        .edited(self.edited)
    }

    fn command_state(&self, command: &Do) -> CommandState {
        match command {
            Do::Send if self.lock.get().locked => {
                CommandState::unavailable(Text::verbatim("The desk is locked"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: Do, cx: &mut Cx<Mail>) {
        match command {
            Do::Another => {
                cx.open_window(Mail::new());
            }
            Do::Private => {
                cx.open_window(Window::new(Mail::new()).private());
            }
            Do::Tool => {
                let tool = Window::new(Mail::new()).kind(WindowKind::Utility).extend_glass();
                cx.open_window(tool);
            }
            Do::Sized => {
                let sized = Window::new(Settings).size(400.0, 300.0).min_size(200.0, 100.0);
                cx.open_window(sized);
            }
            Do::Edit => self.edited = !self.edited,
            Do::Look => {
                cx.open_window(Quiet { lock: self.lock.clone(), titled: false });
            }
            Do::Counted => {
                cx.open_window(Quiet { lock: self.lock.clone(), titled: true });
            }
            Do::Popped => self.tab = None,
            Do::Lock => {
                cx.send(&self.lock, LockCommand::Toggle);
            }
            Do::Summon => self.summoned += 1,
            Do::Send | Do::Inbox | Do::Drafts => {}
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Pop {
    Out,
}

impl Commands for Pop {
    fn id(&self) -> &'static str {
        "pop.out"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Pop Out"))
    }
}

/// A tab that opens a window as its holder lets it go.
struct Tab;

impl Component for Tab {
    type Command = Pop;

    fn view(&self) -> Element<Pop> {
        button(Pop::Out).into_element()
    }

    fn run(&mut self, _: Pop, cx: &mut Cx<Tab>) {
        cx.open_window(Window::new(Settings).unique("tab"));
    }
}

/// A window that follows the lock, and titles itself with it if `titled`.
struct Quiet {
    lock: Shared<Lock>,
    titled: bool,
}

impl Component for Quiet {
    type Command = Do;

    fn view(&self) -> Element<Do> {
        VIEWED.set(VIEWED.get() + 1);
        let said = Text::verbatim(if self.lock.get().locked { "Locked" } else { "Open" });
        let shown = text(said.clone()).into_element();
        if self.titled { shown.window_title(said) } else { shown }
    }

    fn run(&mut self, _: Do, _: &mut Cx<Quiet>) {}
}

struct Settings;

impl Component for Settings {
    type Command = Do;

    fn view(&self) -> Element<Do> {
        text(Text::verbatim("Mail settings")).into_element()
    }

    fn run(&mut self, _: Do, _: &mut Cx<Settings>) {}
}

fn mail() -> App {
    App::new("org.dukovo.mail").model(Lock::default()).window(Mail::new)
}

/// Opens the menu bar's `menu` and picks `item`, with no event after.
fn pick(app: &mut TestApp, menu: &str, item: &str) {
    app.click(Role::MenuItem, menu);
    app.click(Role::MenuItem, item);
}

/// The platform's window of the app's window `n`, which the test drives
/// from now on.
fn drive(app: &mut TestApp, n: usize) -> WindowId {
    let _ = app.window(n);
    app.engine().window()
}

/// What windowd was last told to show of the app's window `n`.
fn hints(app: &mut TestApp, n: usize) -> Hints {
    let window = drive(app, n);
    app.engine().host.platform().hints(window).expect("the window is open")
}

/// Whether Send is offered in the driven window.
fn sends(app: &mut TestApp) -> bool {
    app.find(Role::Button, "Send").is_enabled()
}

#[test]
fn new_window_and_close_from_a_menu_are_carried_out_with_no_event_after() {
    let mut app = TestApp::new(mail());
    pick(&mut app, "File", "New Window");
    assert_eq!(app.windows(), 2);
    let _ = app.window(1);
    pick(&mut app, "File", "Close");
    assert_eq!(app.windows(), 1);
    assert!(app.is_running());
}

#[test]
fn quit_from_a_menu_ends_the_app_with_no_event_after() {
    let mut app = TestApp::new(mail());
    app.click(Role::Button, "Another");
    pick(&mut app, "File", "Quit");
    assert!(!app.is_running());
}

#[test]
fn a_part_let_go_as_it_opens_a_window_still_opens_it() {
    let mut app = TestApp::new(mail());
    app.click(Role::Button, "Pop Out");
    assert_eq!(app.windows(), 2);
    app.expect_none(Role::Button, "Pop Out");
    let popped = app.window_of::<Settings>(&"tab").is_some();
    assert!(popped, "the window the part opened is not the app's");
    // Closed, its key opens another.
    app.press("Ctrl+W");
    assert_eq!(app.windows(), 1);
    assert!(app.window_of::<Settings>(&"tab").is_none());
}

#[test]
fn a_command_in_one_window_changes_what_another_offers() {
    let mut app = TestApp::new(mail());
    app.click(Role::Button, "Another");
    assert!(sends(&mut app));
    let _ = app.window(1);
    app.click(Role::Button, "Toggle Lock");
    assert!(!sends(&mut app));
    let _ = app.window(0);
    assert!(!sends(&mut app), "the first window ran nothing and shows the lock too");
}

#[test]
fn each_window_reads_its_own_size_class() {
    let mut app = TestApp::new(mail());
    app.click(Role::Button, "Another");
    let _ = app.window(1);
    app.resize(400, 480);
    app.expect(Role::Label, "Compact");
    let _ = app.window(0);
    app.expect(Role::Label, "Regular");
    // A batch run for the wide window leaves the narrow one's class.
    app.click(Role::Button, "Edit");
    app.expect(Role::Label, "Regular");
    let _ = app.window(1);
    app.expect(Role::Label, "Compact");
}

#[test]
fn a_global_shortcut_goes_to_the_window_used_last() {
    let mut app = TestApp::new(mail());
    app.click(Role::Button, "Another");
    for (n, count) in [(1, 1), (0, 1), (1, 2)] {
        let window = drive(&mut app, n);
        app.engine_mut().host.platform_mut().push(Event::Focus { window, focused: true });
        app.settle();
        app.press_global("Ctrl+Alt+M");
        app.expect(Role::Label, &format!("Summoned {count}"));
    }
    // The window that proposed it last closes: the other has it still.
    app.press("Ctrl+W");
    app.press_global("Ctrl+Alt+M");
    app.expect(Role::Label, "Summoned 2");
}

/// The window server hides the driven window.
fn hide(app: &mut TestApp) {
    let window = app.engine().window();
    let state = WindowState { suspended: true, ..WindowState::default() };
    let configure = Event::Configure { window, size: None, state, scale: 1.0, serial: None };
    app.engine_mut().host.platform_mut().push(configure);
    app.settle();
}

#[test]
fn a_hidden_window_whose_view_says_nothing_of_it_is_not_built() {
    let mut app = TestApp::new(mail());
    app.click(Role::Button, "Look");
    let _ = app.window(1);
    hide(&mut app);
    let _ = app.window(0);
    let built = VIEWED.get();
    for _ in 0..3 {
        app.click(Role::Button, "Toggle Lock");
        app.advance(Duration::from_secs(2));
    }
    assert_eq!(VIEWED.get(), built);
}

#[test]
fn a_hidden_window_is_read_once_a_second_at_most() {
    let mut app = TestApp::new(mail());
    app.click(Role::Button, "Counted");
    assert_eq!(app.window(1).title(), "Open");
    hide(&mut app);
    let _ = app.window(0);
    app.advance(Duration::from_secs(2));
    let built = VIEWED.get();
    for _ in 0..5 {
        app.click(Role::Button, "Toggle Lock");
    }
    assert!(VIEWED.get() <= built + 1, "{} views within the second", VIEWED.get() - built);
    app.advance(Duration::from_secs(2));
    assert_eq!(app.window(1).title(), "Locked");
    assert!(VIEWED.get() <= built + 2, "{} views", VIEWED.get() - built);
}

#[test]
fn the_pane_with_the_focus_titles_the_window() {
    let mut app = TestApp::new(mail());
    app.click(Role::Button, "Drafts");
    assert_eq!(app.window(0).title(), "Drafts");
    app.click(Role::Button, "Inbox");
    assert_eq!(app.window(0).title(), "Inbox");
}

#[test]
fn a_window_s_options_reach_windowd_and_outlast_its_edited_mark() {
    let mut app = TestApp::new(mail());
    app.click(Role::Button, "Private");
    let _ = app.window(1);
    app.click(Role::Button, "Edit");
    let told = hints(&mut app, 1);
    assert!(told.private && told.edited, "{told:?}");
    app.click(Role::Button, "Edit");
    let told = hints(&mut app, 1);
    assert!(told.private && !told.edited, "{told:?}");
    let _ = app.window(0);
    app.click(Role::Button, "Tool");
    let told = hints(&mut app, 2);
    assert_eq!((told.kind, told.glass), (HintKind::Utility, true));
}

#[test]
fn preferences_opens_one_utility_window_and_brings_it_forward() {
    let mut app = TestApp::new(mail().preferences(|| Settings));
    app.press("Ctrl+,");
    assert_eq!(app.windows(), 2);
    let settings = drive(&mut app, 1);
    app.expect(Role::Label, "Mail settings");
    assert_eq!(hints(&mut app, 1).kind, HintKind::Utility);
    let _ = app.window(0);
    pick(&mut app, "Edit", "Preferences");
    assert_eq!(app.windows(), 2);
    assert_eq!(app.engine().host.platform().active(), Some(settings));
}

#[test]
fn about_opens_one_window_that_names_the_app() {
    let mut app = TestApp::new(mail());
    pick(&mut app, "Help", "About");
    assert_eq!(app.windows(), 2);
    let about = drive(&mut app, 1);
    assert_eq!(app.window(1).title(), "About \u{2068}org.dukovo.mail\u{2069}");
    let _ = app.window(0);
    pick(&mut app, "Help", "About");
    assert_eq!(app.windows(), 2);
    assert_eq!(app.engine().host.platform().active(), Some(about));
}

#[test]
fn an_app_with_no_preferences_window_offers_none() {
    let mut app = TestApp::new(mail());
    app.press("Ctrl+,");
    assert_eq!(app.windows(), 1);
    app.click(Role::MenuItem, "Edit");
    app.expect_none(Role::MenuItem, "Preferences");
}

#[test]
fn limits_are_told_again_in_the_points_of_a_new_text_size() {
    let mut app = TestApp::new(mail());
    app.click(Role::Button, "Sized");
    let min = |app: &mut TestApp| app.window(1).limits().min;
    assert_eq!(min(&mut app), Some(Size { width: 200, height: 100 }));
    app.set_text_size(150);
    app.settle();
    assert_eq!(min(&mut app), Some(Size { width: 300, height: 150 }));
}

#[test]
fn a_window_opens_as_large_as_its_text_size_makes_it() {
    let mut app = TestApp::new(mail());
    app.set_text_size(150);
    app.click(Role::Button, "Sized");
    assert_eq!(app.window(1).size(), (600, 450));
}
