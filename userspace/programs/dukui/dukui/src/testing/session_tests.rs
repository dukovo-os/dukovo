// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The session's end, an app's last writes and its updates (sections 7.6,
//! 18.1, 18.2 and 21.3).

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use dukui_platform::{Button, Event, FrameTiming, PointerKind};

use super::{Ending, Modifiers, TestApp};
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::window::Window;
use crate::{
    App, Attributes, Commands, Component, Cx, Restore, Standard, Stored, Text, button, col, log,
    task_dialog, text,
};

/// What holds a document's write until the test lets it end.
#[derive(Default)]
struct Gate {
    open: AtomicBool,
    /// The write saw that it was canceled.
    canceled: AtomicBool,
}

thread_local! {
    static GATE: RefCell<Arc<Gate>> = RefCell::default();
}

/// A new gate for this test's writes.
fn gate() -> Arc<Gate> {
    let gate = Arc::new(Gate::default());
    GATE.set(Arc::clone(&gate));
    gate
}

#[derive(Clone, Debug, PartialEq)]
enum Cmd {
    Edit,
    Open(u16),
    Save,
    Saved,
    Close,
    Discard,
    Stay,
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Edit => "doc.edit",
            Cmd::Open(_) => "doc.open",
            Cmd::Save => "doc.save",
            Cmd::Saved => "doc.saved",
            Cmd::Close => "doc.close",
            Cmd::Discard => "doc.discard",
            Cmd::Stay => "doc.stay",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Cmd::Close => Attributes::new().standard("app.close"),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::data(match self {
            Cmd::Edit => "Edit",
            Cmd::Open(_) => "Open",
            Cmd::Save => "Save Plans",
            Cmd::Saved => "Saved",
            Cmd::Close => "Close Document",
            Cmd::Discard => "Don't Save",
            Cmd::Stay => "Stay",
        }))
    }
}

/// A window of a document, which asks before it closes while it has
/// changes, or while it is asked to: document 9 in a dialog, and the
/// others in their text.
struct Doc {
    number: u16,
    edits: u16,
    edited: bool,
    asking: bool,
}

#[derive(Stored, Clone, Debug, Default, PartialEq)]
struct DocSaved {
    number: u16,
    edits: u16,
}

impl Doc {
    fn new(number: u16) -> Doc {
        Doc { number, edits: 0, edited: false, asking: false }
    }
}

impl Component for Doc {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let asking = if self.asking { " asking" } else { "" };
        col![
            text(Text::data(&format!("Doc {} edits {}{asking}", self.number, self.edits))),
            button(Cmd::Edit),
            button(Cmd::Open(self.number + 1)),
            button(Cmd::Save),
            button(Cmd::Close),
        ]
        .edited(self.edited)
        .dialog((self.asking && self.number == 9).then(|| {
            task_dialog(Text::data("Save the changes?")).button(Cmd::Discard).on_cancel(Cmd::Stay)
        }))
        .into_element()
    }

    fn run(&mut self, command: Cmd, cx: &mut Cx<Doc>) {
        match command {
            Cmd::Edit => {
                self.edits += 1;
                self.edited = true;
            }
            Cmd::Open(number) => {
                cx.open_window(Window::new(Doc::new(number)));
            }
            Cmd::Save => {
                let gate = GATE.with_borrow(Arc::clone);
                cx.spawn_blocking_with_progress(
                    move |progress| {
                        while !gate.open.load(Ordering::Acquire) {
                            if progress.is_canceled() {
                                gate.canceled.store(true, Ordering::Release);
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(1));
                        }
                    },
                    |()| Cmd::Saved,
                )
                .latest("save");
            }
            Cmd::Saved => {}
            // A second document asks without being edited, as one with a
            // question of its own does.
            Cmd::Close if self.edited || self.number == 7 => self.asking = true,
            Cmd::Close | Cmd::Discard => cx.close_window(),
            Cmd::Stay => self.asking = false,
        }
    }
}

impl Restore for Doc {
    type Saved = DocSaved;

    fn name(&self) -> String {
        format!("doc:{}", self.number)
    }

    fn save(&self) -> DocSaved {
        DocSaved { number: self.number, edits: self.edits }
    }

    fn restore(saved: DocSaved) -> Doc {
        Doc { edits: saved.edits, ..Doc::new(saved.number) }
    }
}

fn app_of(number: u16) -> App {
    App::new("org.example.docs").window(move || Window::new(Doc::new(number))).restores::<Doc>()
}

fn app() -> App {
    app_of(1)
}

/// What each of the app's windows shows first, in order of their words: the
/// order they come back in is that in which they were used.
fn shown(app: &mut TestApp) -> Vec<String> {
    let mut shown: Vec<String> = (0..app.windows())
        .map(|n| {
            app.window(n);
            app.find_containing(Role::Label, "Doc ").text()
        })
        .collect();
    shown.sort();
    shown
}

fn click(app: &mut TestApp, name: &str) {
    app.click(Role::Button, name);
}

#[test]
fn a_sign_out_closes_every_window_and_each_comes_back_as_it_was_saved() {
    let mut test = TestApp::new(app());
    click(&mut test, "Open");
    let told = test.sign_out();
    assert_eq!((told.unsaved.len(), told.done), (0, true));
    assert!(!test.is_running());
    let mut test = test.restarted(Ending::Crash, app());
    assert_eq!(shown(&mut test), ["Doc 1 edits 0", "Doc 2 edits 0"]);
}

#[test]
fn an_edited_window_holds_the_sign_out_and_the_list_holds_the_one_that_closed() {
    let mut test = TestApp::new(app());
    click(&mut test, "Open");
    test.window(0);
    click(&mut test, "Edit");
    let told = test.sign_out();
    assert_eq!(told.unsaved, ["org.example.docs"]);
    assert!(told.done);
    assert_eq!(shown(&mut test), ["Doc 1 edits 1 asking"]);
    // Neither the time that passes nor the writes after replace the list.
    test.advance(Duration::from_mins(2));
    let mut test = test.restarted(Ending::Crash, app());
    assert_eq!(shown(&mut test), ["Doc 1 edits 1", "Doc 2 edits 0"]);
}

#[test]
fn a_window_edited_while_hidden_holds_the_sign_out_before_its_view_is_read() {
    let mut test = TestApp::new(app());
    test.window(0).hide();
    // A hidden window's view is read once a second at most: the second
    // command finds what the first changed, and the edit then waits.
    test.run(Cmd::Stay);
    test.run(Cmd::Stay);
    test.run(Cmd::Edit);
    let told = test.sign_out();
    assert_eq!((told.unsaved.len(), told.done), (1, true));
}

#[test]
fn a_window_whose_close_asks_and_is_not_edited_holds_nothing_back() {
    let mut test = TestApp::new(app_of(7));
    let told = test.sign_out();
    assert_eq!((told.unsaved.len(), told.done), (0, true));
    assert_eq!(shown(&mut test), ["Doc 7 edits 0 asking"]);
}

#[test]
fn the_app_says_done_only_once_its_writes_are() {
    let gate = gate();
    let mut test = TestApp::new(app());
    click(&mut test, "Save Plans");
    let told = test.sign_out();
    assert!(!told.done, "a write still runs");
    gate.open.store(true, Ordering::Release);
    test.finish_writes();
    assert!(test.signed_out(&told).done);
}

#[test]
fn a_cancel_that_comes_while_the_last_writes_run_keeps_the_saved_windows() {
    let gate = gate();
    let mut test = TestApp::new(app());
    click(&mut test, "Save Plans");
    let told = test.sign_out();
    test.cancel_sign_out(&told);
    test.advance(Duration::from_secs(1));
    gate.open.store(true, Ordering::Release);
    test.finish_writes();
    let mut test = test.restarted(Ending::Crash, app());
    assert_eq!(shown(&mut test), ["Doc 1 edits 0"]);
}

#[test]
fn a_canceled_sign_out_saves_the_windows_left_and_a_later_quit_is_a_quit() {
    let mut test = TestApp::new(app());
    click(&mut test, "Open");
    test.window(0);
    click(&mut test, "Edit");
    let told = test.sign_out();
    test.cancel_sign_out(&told);
    let mut test = test.restarted(Ending::Crash, app());
    assert_eq!(shown(&mut test), ["Doc 1 edits 1"], "the window that closed is not opened");
}

#[test]
fn a_quit_after_a_canceled_sign_out_leaves_no_window_to_open() {
    let mut test = TestApp::new(app());
    click(&mut test, "Edit");
    let told = test.sign_out();
    test.cancel_sign_out(&told);
    let mut test = test.restarted(Ending::Quit, app());
    assert_eq!(shown(&mut test), ["Doc 1 edits 0"]);
}

#[test]
fn a_forced_sign_out_saves_every_window_and_closes_none() {
    let mut test = TestApp::new(app());
    click(&mut test, "Edit");
    let told = test.sign_out_forced();
    assert_eq!((told.unsaved.len(), told.done), (0, true));
    assert_eq!(shown(&mut test), ["Doc 1 edits 1"], "asked nothing");
    let mut test = test.restarted(Ending::Crash, app());
    assert_eq!(shown(&mut test), ["Doc 1 edits 1"]);
}

#[test]
fn a_second_sign_out_keeps_what_the_first_saved_and_is_answered_by_its_own_serial() {
    let mut test = TestApp::new(app());
    click(&mut test, "Open");
    test.window(0);
    click(&mut test, "Edit");
    let first = test.sign_out();
    let second = test.sign_out();
    assert_ne!(first, second);
    assert_eq!((second.unsaved.len(), second.done), (1, true));
    let mut test = test.restarted(Ending::Crash, app());
    assert_eq!(test.windows(), 2);
}

#[test]
fn a_write_that_is_done_in_time_shows_no_window() {
    let gate = gate();
    let mut test = TestApp::new(app());
    click(&mut test, "Save Plans");
    click(&mut test, "Close Document");
    assert_eq!(test.windows(), 0);
    test.advance(Duration::from_secs(2));
    assert_eq!(test.windows(), 0);
    gate.open.store(true, Ordering::Release);
    test.finish_writes();
    test.advance(Duration::from_secs(5));
    assert_eq!(test.windows(), 0);
}

/// An app whose only window closed while its write hangs, three seconds
/// ago.
fn waiting() -> (TestApp, Arc<Gate>) {
    let gate = gate();
    let mut test = TestApp::new(app());
    click(&mut test, "Save Plans");
    click(&mut test, "Close Document");
    test.advance(Duration::from_secs(3));
    assert_eq!(test.windows(), 1, "the window that names the write");
    (test, gate)
}

#[test]
fn a_write_still_waiting_is_named_in_a_window_that_keeps_waiting_for_thirty_seconds() {
    let (mut test, gate) = waiting();
    test.find(Role::Label, "org.example.docs is saving Save Plans.");
    test.check_accessibility();
    click(&mut test, "Keep Waiting");
    assert_eq!(test.windows(), 0);
    test.advance(Duration::from_secs(29));
    assert_eq!(test.windows(), 0);
    test.advance(Duration::from_secs(1));
    assert_eq!(test.windows(), 1);
    test.press("Escape");
    assert_eq!(test.windows(), 0, "Escape keeps waiting");
    test.advance(Duration::from_secs(30));
    gate.open.store(true, Ordering::Release);
    test.finish_writes();
    assert_eq!(test.windows(), 0, "the window goes by itself");
    assert!(!gate.canceled.load(Ordering::Acquire));
}

#[test]
fn closing_the_window_that_names_a_write_keeps_waiting() {
    let (mut test, gate) = waiting();
    test.press("Ctrl+W");
    assert_eq!(test.windows(), 0);
    test.advance(Duration::from_secs(30));
    assert_eq!(test.windows(), 1);
    gate.open.store(true, Ordering::Release);
    test.finish_writes();
}

#[test]
fn stop_ends_the_app_and_logs_each_write_lost() {
    let (mut test, gate) = waiting();
    drop(log::take());
    click(&mut test, "Stop");
    assert!(!test.is_running());
    assert!(!test.engine().host.is_leaving());
    let lines = log::take();
    let lost: Vec<&String> = lines.iter().filter(|line| line.starts_with("not saved: ")).collect();
    assert!(lost.iter().any(|line| line.contains("doc.save")), "{lines:?}");
    // The write is told and left behind.
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while !gate.canceled.load(Ordering::Acquire) {
        assert!(std::time::Instant::now() < until, "the write never heard that it was canceled");
        std::thread::yield_now();
    }
}

const UPDATED: &str = "org.example.docs was updated. Restart to use the new version.";

/// Whether each window shows the bar of the update.
fn expect_bars(app: &mut TestApp, windows: usize, shown: bool) {
    assert_eq!(app.windows(), windows);
    for n in 0..windows {
        app.window(n);
        if shown {
            app.expect(Role::Status, UPDATED);
        } else {
            app.expect_none(Role::Status, UPDATED);
        }
    }
}

#[test]
fn an_update_shows_a_bar_in_every_window_until_closed_for_that_version() {
    let mut test = TestApp::new(app());
    click(&mut test, "Open");
    expect_bars(&mut test, 2, false);
    test.set_installed_version("2.1.0");
    expect_bars(&mut test, 2, true);
    click(&mut test, "Close");
    expect_bars(&mut test, 2, false);
    test.set_installed_version("2.1.0");
    expect_bars(&mut test, 2, false);
    test.set_installed_version("2.2.0");
    expect_bars(&mut test, 2, true);
}

#[test]
fn restart_closes_the_windows_starts_the_app_again_and_brings_them_back() {
    let mut test = TestApp::new(app());
    click(&mut test, "Open");
    test.set_installed_version("2.1.0");
    click(&mut test, "Restart");
    test.finish_writes();
    assert!(!test.is_running());
    assert!(test.restarts());
    let mut test = test.restarted(Ending::Crash, app());
    assert_eq!(test.windows(), 2);
}

/// An app whose document 9, edited, asks what to do as the app restarts
/// for an update, with the other window closed for it.
fn asked_by_a_restart() -> TestApp {
    let mut test = TestApp::new(app_of(9));
    click(&mut test, "Open");
    test.window(0);
    click(&mut test, "Edit");
    test.set_installed_version("2.1.0");
    click(&mut test, "Restart");
    test.expect(Role::Heading, "Save the changes?");
    // The dialog may stand there for longer than the windows' next save.
    test.advance(Duration::from_mins(2));
    assert!(!test.restarts());
    test
}

#[test]
fn a_restart_goes_on_once_the_person_answered_and_brings_every_window_back() {
    let mut test = asked_by_a_restart();
    click(&mut test, "Don't Save");
    test.finish_writes();
    assert!(test.restarts());
    let mut test = test.restarted(Ending::Crash, app());
    assert_eq!(shown(&mut test), ["Doc 10 edits 0", "Doc 9 edits 1"]);
}

/// Clicks Restart on a screen that shows a frame an hour, so that the frame
/// that opens the document's dialog comes long after the last write is done.
fn restart_with_the_next_frame_held_back(test: &mut TestApp) {
    let at = test.middle_of(Role::Button, "Restart");
    let engine = test.engine_mut();
    let (window, hour) = (engine.window(), Duration::from_hours(1));
    let timing =
        FrameTiming { refresh: Some(hour), lead: Duration::ZERO, variable: false, screen: None };
    engine.host.platform_mut().push(Event::Timing { window, timing });
    let button = Button::Primary;
    for kind in [
        PointerKind::Move,
        PointerKind::Button { button, pressed: true },
        PointerKind::Button { button, pressed: false },
    ] {
        test.pointer(kind, at, Modifiers::NONE);
    }
    let until = Instant::now() + Duration::from_secs(10);
    test.turn();
    while test.engine().host.tasks_left() > 0 || test.engine().host.behind() {
        assert!(Instant::now() < until, "the windows' list was not written");
        test.engine_mut().host.wait(until).unwrap();
        test.turn();
    }
    let engine = test.engine();
    let due = engine.host.due().expect("the frame with the dialog is still to come");
    assert!(due > engine.now() + 60_000_000_000, "the frame was not held back");
}

#[test]
fn a_restart_waits_for_a_dialog_that_opens_after_the_last_write_is_done() {
    let mut test = TestApp::new(app_of(9));
    click(&mut test, "Edit");
    test.set_installed_version("2.1.0");
    restart_with_the_next_frame_held_back(&mut test);
    test.expect(Role::Heading, "Save the changes?");
    click(&mut test, "Don't Save");
    test.finish_writes();
    assert!(test.restarts());
}

/// An app whose document `number`, edited, is out of sight as the person
/// restarts it for an update from its other window, which closes.
fn restarted_with_one_hidden(number: u16) -> TestApp {
    let mut test = TestApp::new(app_of(number));
    click(&mut test, "Edit");
    click(&mut test, "Open");
    test.set_installed_version("2.1.0");
    test.window(0).hide();
    test.window(1);
    click(&mut test, "Restart");
    test.settle();
    assert_eq!(test.windows(), 1);
    test
}

#[test]
fn a_restart_waits_for_a_hidden_window_that_asks_once_it_shows() {
    let mut test = restarted_with_one_hidden(9);
    test.window(0).show();
    test.expect(Role::Heading, "Save the changes?");
    click(&mut test, "Don't Save");
    test.finish_writes();
    assert!(test.restarts());
}

#[test]
fn a_hidden_window_that_stays_open_and_asks_nothing_ends_the_restart() {
    drop(log::take());
    let mut test = restarted_with_one_hidden(1);
    let lines = log::take();
    assert!(lines.iter().any(|line| line.contains("was not restarted")), "{lines:?}");
    assert_eq!(shown(&mut test), ["Doc 1 edits 1"]);
}

#[test]
fn a_restart_that_waits_for_a_write_is_not_given_up_for_the_window_that_names_it() {
    let gate = gate();
    let mut test = TestApp::new(app());
    test.set_installed_version("2.1.0");
    click(&mut test, "Save Plans");
    drop(log::take());
    click(&mut test, "Restart");
    test.advance(Duration::from_secs(3));
    assert_eq!(test.windows(), 1, "the window that names the write");
    gate.open.store(true, Ordering::Release);
    test.finish_writes();
    assert!(test.restarts());
    let lines = log::take();
    assert!(!lines.iter().any(|line| line.contains("was not restarted")), "{lines:?}");
}

#[test]
fn a_restart_the_person_cancels_is_over_and_the_windows_left_are_saved() {
    let mut test = asked_by_a_restart();
    test.press("Escape");
    click(&mut test, "Close Document");
    click(&mut test, "Don't Save");
    test.finish_writes();
    assert!(!test.is_running());
    assert!(!test.restarts());
    let mut test = test.restarted(Ending::Crash, app());
    assert_eq!(shown(&mut test), ["Doc 1 edits 0"], "the app's first window alone");
}

#[test]
fn quit_asks_each_window_and_one_that_stays_keeps_the_app_running() {
    let mut test = TestApp::new(app_of(9));
    click(&mut test, "Open");
    test.window(0);
    click(&mut test, "Edit");
    test.press("Ctrl+Q");
    assert_eq!(test.windows(), 1);
    test.expect(Role::Heading, "Save the changes?");
    test.press("Escape");
    assert_eq!(shown(&mut test), ["Doc 9 edits 1"]);
    test.press("Ctrl+Q");
    click(&mut test, "Don't Save");
    assert!(!test.is_running());
}

#[test]
fn a_window_that_holds_the_restart_leaves_the_app_running() {
    let mut test = TestApp::new(app());
    click(&mut test, "Edit");
    test.set_installed_version("2.1.0");
    click(&mut test, "Restart");
    assert_eq!(shown(&mut test), ["Doc 1 edits 1 asking"]);
    assert!(!test.restarts());
    // A later quit of the person's is a plain quit.
    let mut test = test.restarted(Ending::Quit, app());
    assert_eq!(shown(&mut test), ["Doc 1 edits 0"]);
}

#[test]
fn the_restart_is_reached_by_the_keyboard_and_named_for_the_reader() {
    let mut test = TestApp::new(app());
    test.set_installed_version("2.1.0");
    test.find(Role::Button, "Restart");
    test.find(Role::Button, "Close");
    test.check_accessibility();
    for _ in 0..8 {
        if test.focused().is_some_and(|focused| focused.text() == "Restart") {
            break;
        }
        test.press("F6");
        test.press("Tab");
    }
    test.press("Enter");
    test.finish_writes();
    assert!(test.restarts());
}

#[test]
fn restart_is_a_standard_command_offered_only_once_an_update_is_installed() {
    let mut test = TestApp::new(app());
    assert!(!offers_restart(&mut test));
    test.set_installed_version("2.1.0");
    assert!(offers_restart(&mut test));
}

fn offers_restart(test: &mut TestApp) -> bool {
    test.show();
    let (window, common) = test.engine_mut().host.split();
    window.offers(common, Standard::Restart)
}
