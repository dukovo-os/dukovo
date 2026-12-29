// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `TestApp` around a tally of real controls: it starts when first
//! needed, finds and reads what the screen reader reads, drives the
//! window with the platform's input and the reader's actions, holds
//! `run` to `command_state`, sets the clock and the look, takes golden
//! images, times frames and checks the window's accessibility.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use dukui_platform::CursorShape;
use dukui_render::golden::{self, Golden, Picture};
use dukui_render::kept::{Kept, Kind};
use dukui_render::sums;

use super::*;
use crate::access::{Action, Role};
use crate::command::Route;
use crate::element::{Act, Element, IntoElement};
use crate::image::{Alpha, Image};
use crate::layout::{Arrangement, Length, Space, Vector, arrange, scroll};
use crate::testing::{Modifiers, Variants};
use crate::widget::probe::Tracer;
use crate::widget::{Event as WidgetEvent, PointerButton, PointerPhase};
use crate::{Attributes, CommandState, Cx, Text, button, button_row, col, image, row, text};

#[derive(Clone, Debug, PartialEq)]
enum TallyCommand {
    Add,
    Take,
    Reset,
    Stamp,
    /// Sets the count to 100 once a task of 20 ms ends.
    Wait,
    /// Starts a task that never ends.
    Hang,
    /// Sets the count to 100.
    Done,
    /// Runs itself again, apart, without end.
    Again,
}

impl Commands for TallyCommand {
    fn id(&self) -> &'static str {
        match self {
            TallyCommand::Add => "tally.add",
            TallyCommand::Take => "tally.take",
            TallyCommand::Reset => "tally.reset",
            TallyCommand::Stamp => "tally.stamp",
            TallyCommand::Wait => "tally.wait",
            TallyCommand::Hang => "tally.hang",
            TallyCommand::Done => "tally.done",
            TallyCommand::Again => "tally.again",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            TallyCommand::Add => Attributes::new().shortcuts(&["Ctrl+Up"]),
            TallyCommand::Take => Attributes::new().shortcuts(&["Ctrl+Down"]),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            TallyCommand::Add => "Add",
            TallyCommand::Take => "Take",
            TallyCommand::Reset => "Reset",
            TallyCommand::Stamp => "Stamp",
            TallyCommand::Wait => "Wait",
            TallyCommand::Hang => "Hang",
            TallyCommand::Done => "Done",
            TallyCommand::Again => "Again",
        }))
    }
}

/// A count with buttons that add one and take one in a row named
/// "Edits", a reset button with the ID `"reset"`, and the time of the
/// last stamp.
#[derive(Default)]
struct Tally {
    count: i64,
    stamped: Option<DateTime>,
}

impl Component for Tally {
    type Command = TallyCommand;

    fn view(&self) -> Element<TallyCommand> {
        let stamped = self.stamped.map_or_else(|| "Never".to_owned(), |when| when.to_string());
        col![
            text(format!("Count: {}", self.count)).heading(),
            button_row![button(TallyCommand::Take), button(TallyCommand::Add)]
                .accessible_name(Text::verbatim("Edits")),
            button(TallyCommand::Reset).id("reset").description(Text::verbatim("Back to nothing")),
            text(format!("Stamped \u{2068}{stamped}\u{2069}")),
        ]
    }

    fn run(&mut self, command: TallyCommand, cx: &mut Cx<Tally>) {
        match command {
            TallyCommand::Add => self.count += 1,
            TallyCommand::Take => self.count -= 1,
            TallyCommand::Reset => self.count = 0,
            TallyCommand::Stamp => self.stamped = Some(cx.now()),
            TallyCommand::Wait => {
                let wait = || std::thread::sleep(Duration::from_millis(20));
                cx.spawn_blocking(wait, |()| TallyCommand::Done);
            }
            TallyCommand::Hang => {
                cx.spawn(std::future::pending::<()>(), |()| TallyCommand::Done);
            }
            TallyCommand::Done => self.count = 100,
            TallyCommand::Again => cx.run_apart(TallyCommand::Again),
        }
    }

    fn command_state(&self, command: &TallyCommand) -> CommandState {
        match command {
            TallyCommand::Take if self.count == 0 => {
                CommandState::unavailable(Text::verbatim("There is nothing to take."))
            }
            _ => CommandState::available(),
        }
    }
}

/// The message `work` panics with.
fn panic_of(work: impl FnOnce()) -> String {
    panic_or_none(work).expect("the work panics")
}

/// What `work` panics with, if it does.
fn panic_or_none(work: impl FnOnce()) -> Option<String> {
    let panic = catch_unwind(AssertUnwindSafe(work)).err()?;
    let words = panic.downcast_ref::<String>().cloned();
    let words = words.or_else(|| panic.downcast_ref::<&str>().map(|text| (*text).to_owned()));
    Some(words.unwrap_or_default())
}

/// The middle of the element of `role` named `name`, in logical pixels.
fn middle(app: &mut TestApp, role: Role, name: &str) -> (i32, i32) {
    let id = app.find(role, name).id();
    let [x, y, width, height] = app.tree().node(id).and_then(|node| node.at).expect("a place");
    (x + width / 2, y + height / 2)
}

#[test]
fn the_app_starts_at_the_first_call_that_needs_it() {
    let mut app = TestApp::showing(Tally::default());
    app.set_scheme(Scheme::Light);
    assert!(app.engine.is_none(), "setting the look starts nothing");
    assert!(app.is_running());
    app.expect(Role::Heading, "Count: 0");
    assert!(app.engine.is_some());
    let engine = app.engine();
    assert_eq!(
        engine.host.shown().tree().env().scheme,
        Scheme::Light,
        "a setting from before applies"
    );
}

#[test]
fn the_app_stops_when_its_window_closes() {
    let mut app = TestApp::showing(Tally::default());
    app.settle();
    let engine = app.engine_mut();
    let window = engine.window();
    engine.host.platform_mut().push(dukui_platform::Event::Close(window));
    app.settle();
    assert!(!app.is_running());
}

#[test]
fn an_app_with_no_window_says_so() {
    let mut app = TestApp::new(App::new("org.dukovo.empty"));
    let message = panic_of(|| app.settle());
    assert!(message.starts_with("org.dukovo.empty has no window to show"), "{message}");
}

#[test]
fn settle_runs_the_tasks_and_the_commands_they_send() {
    let mut app = TestApp::showing(Tally::default());
    app.run(TallyCommand::Wait);
    app.settle();
    app.expect(Role::Heading, "Count: 100");
}

#[test]
fn settle_gives_up_on_a_task_that_never_ends() {
    let mut app = TestApp::showing(Tally::default());
    app.settle_most = Duration::from_millis(50);
    app.run(TallyCommand::Hang);
    let message = panic_of(|| app.settle());
    assert_eq!(message, "the app did not settle: 1 of its tasks were still running after 50ms");
}

#[test]
fn settle_gives_up_on_commands_that_never_end() {
    let mut app = TestApp::showing(Tally::default());
    app.run(TallyCommand::Again);
    let message = panic_of(|| app.settle());
    assert!(
        message.starts_with("the app did not settle: its commands kept coming after 10000 batches"),
        "{message}"
    );
}

#[test]
fn the_buttons_and_the_shortcuts_count() {
    let mut app = TestApp::showing(Tally::default());
    app.click(Role::Button, "Add");
    app.double_click(Role::Button, "Add");
    app.expect(Role::Heading, "Count: 3");
    app.press("Ctrl+Down");
    app.press("Ctrl+Up");
    app.press("Ctrl+Up");
    app.expect(Role::Heading, "Count: 4");
    app.expect_none(Role::Heading, "Count: 0");
}

#[test]
#[should_panic(expected = "\"Ctrl+Plans\" names no key")]
fn a_chord_that_names_no_key_fails() {
    TestApp::showing(Tally::default()).press("Ctrl+Plans");
}

#[test]
fn the_pointers_buttons_and_keys_reach_the_widget_under_it() {
    let probe = Tracer { name: "Mark", ..Tracer::new(40.0, 30.0) };
    let seen = Rc::clone(&probe.seen);
    let mut app = TestApp::showing(Probed(probe));
    app.click_with(Role::Button, "Mark", Modifiers::CTRL | Modifiers::SHIFT);
    app.right_click(Role::Button, "Mark");
    let presses: Vec<_> = seen
        .borrow()
        .iter()
        .filter_map(|event| match event {
            WidgetEvent::Pointer(pointer) if pointer.phase() == PointerPhase::Down => {
                let modifiers = pointer.modifiers();
                Some((pointer.button(), modifiers.control, modifiers.shift))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        presses,
        [
            (Some(PointerButton::Primary), true, true),
            (Some(PointerButton::Secondary), false, false)
        ]
    );
}

#[test]
fn hovering_shows_the_pointer_the_widget_asks_for() {
    let probe =
        Tracer { name: "Mark", cursor: Some(CursorShape::Pointer), ..Tracer::new(40.0, 30.0) };
    let mut app = TestApp::showing(Probed(probe));
    app.hover(Role::Button, "Mark");
    let engine = app.engine();
    assert_eq!(engine.host.platform().cursor(engine.window()), Some(CursorShape::Pointer));
}

/// A window of one probe.
struct Probed(Tracer);

impl Component for Probed {
    type Command = TallyCommand;

    fn view(&self) -> Element<TallyCommand> {
        col![self.0.element()]
    }

    fn run(&mut self, _command: TallyCommand, _cx: &mut Cx<Probed>) {}
}

/// A scroll area of forty rows of text, 100 points tall.
struct Rows;

impl Component for Rows {
    type Command = TallyCommand;

    fn view(&self) -> Element<TallyCommand> {
        let rows = (1..=40).map(|row| text(format!("Row {row}")).into_element());
        scroll(arrange(Arrangement::Col, rows)).into_element().height(Length::Fixed(100.0))
    }

    fn run(&mut self, _command: TallyCommand, _cx: &mut Cx<Rows>) {}
}

#[test]
fn a_scroll_moves_the_area_around_the_element() {
    let mut app = TestApp::showing(Rows);
    let (_, before) = middle(&mut app, Role::Label, "Row 2");
    app.scroll(Role::Label, "Row 2", Vector::new(0.0, 30.0));
    let (_, after) = middle(&mut app, Role::Label, "Row 2");
    assert_eq!(before - after, 30, "the rows moved up by the scroll");
}

#[test]
fn run_sends_a_command_held_to_command_state() {
    let mut app = TestApp::showing(Tally::default());
    app.run(TallyCommand::Add);
    app.expect(Role::Heading, "Count: 1");
    app.run(TallyCommand::Reset);
    let message = panic_of(|| app.run(TallyCommand::Take));
    assert_eq!(
        message,
        "tally.take is refused by command_state, so it is not run: There is nothing to take."
    );
    app.expect(Role::Heading, "Count: 0");
}

#[test]
fn run_of_a_group_nothing_runs_fails() {
    #[derive(Clone, Debug, PartialEq)]
    struct Stray;

    impl Commands for Stray {
        fn id(&self) -> &'static str {
            "stray.go"
        }

        fn attributes(&self) -> Attributes {
            Attributes::new()
        }
    }

    let mut app = TestApp::showing(Tally::default());
    let message = panic_of(|| app.run(Stray));
    assert!(message.starts_with("stray.go has no owner here"), "{message}");
}

#[test]
fn perform_asks_as_the_screen_reader_does() {
    let mut app = TestApp::showing(Tally::default());
    app.find(Role::Button, "Add").perform(Action::Default);
    app.expect(Role::Heading, "Count: 1");
    // The window's first stop has the keyboard, and the reader moves it.
    assert_eq!(app.focused().map(|found| found.text()), Some("Add".to_owned()));
    app.find(Role::Button, "Reset").perform(Action::Focus);
    assert_eq!(app.focused().map(|found| found.text()), Some("Reset".to_owned()));
    let message = panic_of(|| app.find(Role::Button, "Add").perform(Action::Increment));
    assert!(message.starts_with("Role::Button named \"Add\" does not take Increment"), "{message}");
}

#[test]
fn a_search_that_finds_nothing_or_too_much_prints_the_tree() {
    let mut app = TestApp::showing(Tally::default());
    let nothing = panic_of(|| {
        app.find(Role::Button, "Multiply");
    });
    assert!(
        nothing.starts_with("no Role::Button named \"Multiply\" in the window; it holds:\n  "),
        "{nothing}"
    );
    assert!(nothing.contains("\n      Role::Button \"Add\""), "{nothing}");
    let many = panic_of(|| {
        app.find_containing(Role::Button, "e");
    });
    assert!(
        many.starts_with(
            "2 of Role::Button whose name holds \"e\" in the window, where one is wanted"
        ),
        "{many}"
    );
    let present = panic_of(|| app.expect_none(Role::Button, "Add"));
    assert!(present.starts_with("1 of Role::Button named \"Add\" in the window, where none"));
}

#[test]
fn within_searches_inside_an_element() {
    let mut app = TestApp::showing(Tally::default());
    let mut edits = app.within(Role::Group, "Edits");
    edits.expect(Role::Button, "Add");
    edits.expect_none(Role::Button, "Reset");
    assert_eq!(edits.find_containing(Role::Button, "ak").text(), "Take");
    assert!(edits.items().is_empty(), "a row of buttons has no items");
    let outside = panic_of(|| {
        app.within(Role::Group, "Edits").find(Role::Button, "Reset");
    });
    assert!(
        outside.starts_with("no Role::Button named \"Reset\" inside Role::Group named \"Edits\"")
    );
}

#[test]
fn reads_give_what_the_screen_reader_gets() {
    let mut app = TestApp::showing(Tally::default());
    let reset = app.find_id("reset");
    assert_eq!(reset.text(), "Reset");
    assert_eq!(reset.description(), "Back to nothing");
    assert!(reset.is_enabled());
    assert!(!reset.is_checked());
    assert_eq!(reset.value(), "");
    let stamped = app.find_containing(Role::Label, "Stamped");
    assert_eq!(stamped.text(), "Stamped Never");
    assert_eq!(stamped.raw_text(), "Stamped \u{2068}Never\u{2069}");
    let missing = panic_of(|| {
        app.find_id("nothing");
    });
    assert_eq!(missing, "no element of the window has the ID \"nothing\"");
}

#[test]
fn the_tests_clock_is_what_cx_now_gives() {
    let mut app = TestApp::showing(Tally::default());
    app.run(TallyCommand::Stamp);
    app.expect(Role::Label, "Stamped 2026-12-12T12:00:00Z");
    app.advance(Duration::from_secs(90));
    app.run(TallyCommand::Stamp);
    app.expect(Role::Label, "Stamped 2026-12-12T12:01:30Z");
    app.set_now("2027-01-01T00:00:00Z".parse().expect("an instant"));
    app.run(TallyCommand::Stamp);
    app.expect(Role::Label, "Stamped 2027-01-01T00:00:00Z");
}

#[test]
fn the_window_has_its_title_and_the_size_the_test_set() {
    let mut app = TestApp::showing(Tally::default());
    assert_eq!(app.window(0).title(), "org.dukovo.test");
    assert_eq!(app.window(0).size(), (640, 480));
    app.resize(800, 300);
    assert_eq!(app.window(0).size(), (800, 300));
    let message = panic_of(|| {
        app.window(1);
    });
    assert_eq!(message, "the app has 1 window open, so there is no window 1");
}

#[test]
fn the_look_the_test_sets_reaches_the_window() {
    let mut app = TestApp::showing(Tally::default());
    let (take, add) =
        (middle(&mut app, Role::Button, "Take"), middle(&mut app, Role::Button, "Add"));
    assert!(take.0 < add.0, "Take is first, left to right");
    app.set_direction(Direction::RightToLeft);
    let (take, add) =
        (middle(&mut app, Role::Button, "Take"), middle(&mut app, Role::Button, "Add"));
    assert!(take.0 > add.0, "Take is first, right to left");
    app.set_text_size(200);
    assert!((app.text_size() - 2.0).abs() < f64::EPSILON);
    let (dark, _) = app.scene();
    app.set_scheme(Scheme::HighContrast);
    let (contrast, _) = app.scene();
    assert!(!Arc::ptr_eq(&dark, &contrast), "the new scheme drew a new frame");
    assert_eq!(app.engine().host.shown().tree().env().scheme, Scheme::HighContrast);
}

/// A busy bar, whose sweep shows that work goes on, over a placeholder,
/// whose pulse only decorates the wait.
struct Waiting;

impl Component for Waiting {
    type Command = TallyCommand;

    fn view(&self) -> Element<TallyCommand> {
        col![
            crate::controls::progress::busy(),
            text(Text::verbatim("Three notes from Ana")).placeholder_while(true),
        ]
        .into_element()
    }

    fn run(&mut self, _command: TallyCommand, _cx: &mut Cx<Waiting>) {}
}

#[test]
fn reduce_motion_is_one_setting_for_an_app_s_motion_and_dukui_s() {
    let mut app = TestApp::showing(Waiting);
    app.settle();
    // The loops that run, and how many of them are decoration.
    let running = |app: &mut TestApp| {
        let loops = app.engine().host.shown().tree().loops();
        (loops.len(), loops.iter().filter(|motion| !motion.while_reduced).count())
    };
    let (all, decoration) = running(&mut app);
    assert!(all > decoration && decoration > 0, "{all} loops, {decoration} of them decoration");
    app.set_reduce_motion(true);
    // What an app's own drawing reads, what DukUI's widgets read, and
    // which loops run all follow the one setting the window was given.
    assert!(crate::system::accessibility().reduce_motion());
    assert!(app.engine().host.shown().tree().env().reduce_motion);
    assert_eq!(running(&mut app), (all - decoration, 0), "the busy bar sweeps on");
    app.set_reduce_motion(false);
    assert!(!crate::system::accessibility().reduce_motion());
    assert!(!app.engine().host.shown().tree().env().reduce_motion);
    assert_eq!(running(&mut app), (all, decoration));
}

#[test]
fn at_200_percent_text_the_reader_s_places_are_points_and_a_click_lands() {
    let mut app = TestApp::showing(Tally::default());
    let place = |app: &mut TestApp| {
        let id = app.find(Role::Button, "Add").id();
        app.tree().node(id).and_then(|node| node.at).expect("a place")
    };
    let [_, _, width, height] = place(&mut app);
    app.set_text_size(200);
    let [x, _, doubled_width, doubled_height] = place(&mut app);
    for (one, two) in [(width, doubled_width), (height, doubled_height)] {
        assert!((2 * one - two).abs() <= 1, "{two} points is twice {one}");
    }
    assert!(x + doubled_width <= 640, "inside the window's 640 points");
    app.click(Role::Button, "Add");
    app.expect(Role::Heading, "Count: 1");
}

#[test]
fn a_button_s_shortcut_is_said_after_its_role() {
    let mut app = TestApp::showing(Tally::default());
    let id = app.find(Role::Button, "Add").id();
    let node = app.tree().node(id).expect("the button is read").clone();
    let said = format!("{}, button, {}", crate::testing::found::as_read(&node.name), node.hint);
    assert_eq!(said, "Add, button, Control+Up");
    assert_eq!(node.role, reading::tree::Role::Button);
    assert!(node.description.is_empty(), "the shortcut is no description");
}

#[test]
fn the_cpu_pool_draws_the_same_window_at_any_size() {
    let picture = |workers: usize| {
        let mut app = TestApp::showing(Tally::default());
        app.set_workers(workers);
        app.click(Role::Button, "Add");
        let (scene, (width, height)) = app.scene();
        golden::draw(&scene, width, height, &golden::scalar_renderer(), &golden::Threads(1))
    };
    assert_eq!(picture(1), picture(4));
}

#[test]
fn the_built_against_version_and_the_machines_answers_are_the_tests() {
    let mut app = TestApp::showing(Tally::default());
    app.set_built_against("0.2");
    let version = crate::gates::BUILT_AGAINST.with(Cell::get);
    assert_eq!(version, Some("0.2".parse().expect("a version")));
    app.set_supports(Feature::Touch, true);
    assert!(crate::system::supports(Feature::Touch));
    app.set_supports(Feature::Touch, false);
    assert!(!crate::system::supports(Feature::Touch));
    let message = panic_of(|| app.set_built_against("two"));
    assert!(!message.is_empty());
}

/// The names of the pictures that the failure `message` says something of.
fn names_of(message: &str) -> Vec<&str> {
    let lines = message.lines().filter(|line| !line.starts_with(' '));
    lines.filter_map(|line| Some(line.split_once(": ")?.0)).collect()
}

#[test]
fn a_snapshot_matches_the_image_it_kept() {
    let folder = std::env::temp_dir().join(format!("dukui-test-app-{}", std::process::id()));
    let (first, second) = (folder.join("first"), folder.join("second"));
    let mut app = TestApp::showing(Tally::default());
    app.set_scheme(Scheme::Light);
    let mut golden = Golden::new(&first, &second);
    app.take(&mut golden, "tally", Variants::DEFAULT | Variants::SIZE_CLASSES, None);
    let message = panic_of(|| golden.finish());
    assert_eq!(
        names_of(&message),
        ["tally", "tally-compact", "tally-regular", "tally-expanded"],
        "{message}"
    );
    for name in ["tally", "tally-compact", "tally-regular", "tally-expanded"] {
        assert!(second.join(format!("{name}.png")).is_file(), "{name} was kept");
    }
    assert_eq!(app.look.scheme, Scheme::Light, "the test's own look is back");
    assert_eq!(app.window(0).size(), (640, 480), "the test's own size is back");
    let mut again = Golden::new(&second, folder.join("third"));
    app.take(&mut again, "tally", Variants::DEFAULT | Variants::SIZE_CLASSES, None);
    again.finish();
    let add = app.find(Role::Button, "Add").id();
    let mut element = Golden::new(&first, &second);
    app.take(&mut element, "add", Variants::DEFAULT, Some(add));
    let _ = catch_unwind(AssertUnwindSafe(|| element.finish()));
    let mut kept = Golden::new(&second, folder.join("third"));
    app.take(&mut kept, "add", Variants::DEFAULT, Some(add));
    kept.finish();
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_look_kept_as_a_checksum_is_compared_to_the_pixel() {
    let folder = std::env::temp_dir().join(format!("dukui-test-sums-{}", std::process::id()));
    let (images, kept) = (folder.join("images"), folder.join("kept"));
    let looks = Variants::SCHEMES.as_checksums();
    let mut app = TestApp::showing(Tally::default());
    let compared = |app: &mut TestApp| {
        let mut golden = Golden::new(&images, &kept);
        app.take(&mut golden, "tally", looks, None);
        panic_or_none(|| golden.finish())
    };
    let all = ["tally", "tally-light-100-ltr", "tally-high-contrast-100-ltr"];
    assert_eq!(names_of(&compared(&mut app).expect("there is none yet")), all);
    // Whoever takes them learns from what is left that no picture is kept.
    let sums = sums::at(&images, "tally");
    for name in all {
        let left = Kept::of(&kept, name);
        assert_eq!(left.checksum_in().unwrap().as_deref(), Some("tally"));
        sums::write(&sums, name, &Picture::read(&left.now).unwrap()).unwrap();
    }
    assert_eq!(compared(&mut app), None);
    assert_eq!(std::fs::read_dir(&images).unwrap().count(), 1, "one file for the three");
    app.click(Role::Button, "Add");
    let message = compared(&mut app).expect("another number shows");
    assert_eq!(names_of(&message), all, "{message}");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_window_is_taken_through_the_screens_color_filters() {
    let mut app = TestApp::showing(Tally::default());
    app.snapshot_in("tally", Variants::COLOR_FILTERS);
}

#[test]
fn variants_taken_together_take_what_each_takes_alone() {
    // After the size classes the color filters are taken at the test's
    // own size, as they are alone: only the size classes, which have no
    // images kept, fail.
    let folder = std::env::temp_dir().join(format!("dukui-test-union-{}", std::process::id()));
    let (images, kept) = (folder.join("images"), folder.join("kept"));
    std::fs::create_dir_all(&images).unwrap();
    for filter in ["grayscale", "red-green", "red-green-weak-red", "blue-yellow"] {
        let name = format!("tally-{filter}.png");
        std::fs::copy(super::super::pictures::folder(Kind::Golden).join(&name), images.join(&name))
            .unwrap();
    }
    let mut app = TestApp::showing(Tally::default());
    let mut golden = Golden::new(&images, &kept);
    app.take(&mut golden, "tally", Variants::SIZE_CLASSES | Variants::COLOR_FILTERS, None);
    let message = panic_of(|| golden.finish());
    let failed = ["tally-compact", "tally-regular", "tally-expanded"];
    assert_eq!(names_of(&message), failed, "{message}");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn headless_frame_times_count_the_frames_built() {
    let mut app = TestApp::showing(Tally::default());
    let times = app.frame_times(|app| {
        for _ in 0..5 {
            app.click(Role::Button, "Add");
        }
    });
    assert_eq!(times.count(), 5, "one frame for each click");
    assert!(times.build_p99() > Duration::ZERO);
    assert_eq!(times.draw_p99(), None);
    let idle = app.frame_times(|_| {});
    assert_eq!(idle.count(), 0);
}

#[test]
fn frames_on_a_screen_are_drawn_and_shown() {
    let mut app = TestApp::new(App::new("org.dukovo.frames").window(Tally::default)).frames();
    let times = app.frame_times(|app| {
        app.click(Role::Button, "Add");
        app.click(Role::Button, "Add");
    });
    app.expect(Role::Heading, "Count: 2");
    assert!(times.count() >= 1);
    assert!(times.draw_p99() > Some(Duration::ZERO), "the render thread drew the frames");
    let engine = app.engine();
    let last = engine.host.timeline().into_iter().rev().find(|record| record.build.is_some());
    assert!(last.is_some_and(|last| last.presented.is_some() || last.discarded));
}

#[test]
fn a_tally_passes_the_accessibility_rules() {
    TestApp::showing(Tally::default()).check_accessibility();
}

#[test]
fn an_unnamed_image_and_crowded_controls_fail_the_rules() {
    struct Bad([Tracer; 3]);

    impl Component for Bad {
        type Command = TallyCommand;

        fn view(&self) -> Element<TallyCommand> {
            let red = [255, 0, 0, 255].repeat(16);
            let picture = Image::new(4, 4, red, Alpha::Straight).expect("a picture of 4 by 4");
            let [close, open, save] = &self.0;
            col![
                row![close.element(), open.element(), save.element()].spacing(Space::Tight),
                image(picture, Text::verbatim("")).into_element().width(Length::Fixed(30.0))
            ]
        }

        fn run(&mut self, _command: TallyCommand, _cx: &mut Cx<Bad>) {}
    }

    let tiny = |name| Tracer {
        name,
        act: Some(Act::new(Rc::new(TallyCommand::Reset), Route::Own)),
        ..Tracer::new(16.0, 16.0)
    };
    let mut app = TestApp::showing(Bad(["Close", "Open", "Save"].map(tiny)));
    let message = panic_of(|| app.check_accessibility());
    assert!(message.starts_with("the window breaks 7 of the screen reader's rules:"), "{message}");
    assert!(message.contains(" leaves a finger 16 by 16 logical pixels between"), "{message}");
    assert!(
        message.contains("\n  Role::Image inside Role::Window \"org.dukovo.test\" at 0,"),
        "{message}"
    );
    assert!(message.contains(" has no description: describe it, or make it decorative"));
    assert!(
        message.contains(
            "\n  Role::Button \"Close\" at 0,0 cannot be reached by keyboard: it takes no focus \
             and has no shortcut"
        ),
        "{message}"
    );
}

#[test]
fn a_control_shows_what_its_command_state_answers_as_it_changes() {
    let mut app = TestApp::showing(Tally::default());
    let take = app.find(Role::Button, "Take");
    assert!(!take.is_enabled(), "nothing to take at 0");
    app.click(Role::Button, "Add");
    assert!(app.find(Role::Button, "Take").is_enabled(), "one to take after Add");
    app.click(Role::Button, "Take");
    assert!(!app.find(Role::Button, "Take").is_enabled(), "nothing again after Take");
    assert!(app.find(Role::Button, "Add").is_enabled());
}
