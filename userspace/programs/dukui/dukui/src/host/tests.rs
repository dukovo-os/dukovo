// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window host on the platform with no screen, around a counter whose
//! buttons are probes: a click and a shortcut run their commands, a
//! shortcut runs only while its command shows, a resize is laid out once,
//! a look re-themes the window, the pointer's shape and hover follow the
//! widgets under it, and frames are planned to the latch lead.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use dukui_platform::{
    CursorShape, Event, FrameTiming, Headless, Key, KeyEvent, Look, Modifiers, Named, Platform,
    PointerEvent, PointerKind, Scheme, Size, WindowOptions, WindowState,
};
use dukui_tokens::{Resolved, Token};

use super::WindowHost;
use crate::command::Route;
use crate::element::{Act, Element};
use crate::i18n::Catalog;
use crate::render::Record;
use crate::runtime::Runtime;
use crate::widget::probe::Tracer;
use crate::widget::{Event as WidgetEvent, PointerPhase};
use crate::window_tree::env::Shared;
use crate::{Attributes, CommandState, Commands, Component, Cx, col};

const MS: u64 = 1_000_000;
const REFRESH: u64 = 16_666_667;

thread_local! {
    /// The host's clock, which each test sets.
    static NOW: Cell<u64> = const { Cell::new(0) };
    /// The commands the counter ran, by ID.
    static RAN: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    /// How many times the counter was asked whether a command can run.
    static ASKED: Cell<usize> = const { Cell::new(0) };
}

fn clock() -> u64 {
    NOW.with(Cell::get)
}

fn at(ms: u64) {
    NOW.set(ms * MS);
}

fn ran() -> Vec<&'static str> {
    RAN.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Debug, PartialEq)]
enum CountCommand {
    Add,
    Take,
}

impl Commands for CountCommand {
    fn id(&self) -> &'static str {
        match self {
            CountCommand::Add => "count.add",
            CountCommand::Take => "count.take",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            CountCommand::Add => Attributes::new().shortcuts(&["Ctrl+Up"]),
            CountCommand::Take => Attributes::new().shortcuts(&["Ctrl+Down"]),
        }
    }
}

/// A count, with a button that adds one, and one that takes one away
/// that shows only while there is one to take.
struct Counter {
    count: i64,
    add: Tracer,
    take: Tracer,
}

impl Component for Counter {
    type Command = CountCommand;

    fn view(&self) -> Element<CountCommand> {
        if self.count > 0 {
            col![self.add.element(), self.take.element()]
        } else {
            col![self.add.element()]
        }
    }

    fn run(&mut self, command: CountCommand, _cx: &mut Cx<Counter>) {
        RAN.with_borrow_mut(|ran| ran.push(command.id()));
        match command {
            CountCommand::Add => self.count += 1,
            CountCommand::Take => self.count -= 1,
        }
    }

    fn command_state(&self, _command: &CountCommand) -> CommandState {
        ASKED.set(ASKED.get() + 1);
        CommandState::available()
    }
}

/// A button of 40 by 20 that sends `command`, and asks for a hand.
fn button(command: CountCommand) -> Tracer {
    Tracer {
        act: Some(Act::new(Rc::new(command), Route::Own)),
        cursor: Some(CursorShape::Pointer),
        ..Tracer::new(40.0, 20.0)
    }
}

/// The counter's window, after its first turn, with its add button.
fn counter() -> (WindowHost<Headless>, Tracer) {
    counter_of(Size::default())
}

/// The counter's window of `size` points, or the default size.
fn counter_of(size: Size) -> (WindowHost<Headless>, Tracer) {
    let (mut host, add) = opened(size);
    host.turn().unwrap();
    (host, add)
}

/// The counter's window of `size` points, or the default size, opened:
/// what the platform said of it waits for the first turn.
fn opened(size: Size) -> (WindowHost<Headless>, Tracer) {
    let options =
        WindowOptions { app_id: "org.example.counter".into(), size, ..WindowOptions::default() };
    opened_as(options, Shared::for_tests())
}

/// The counter's window opened with `options` and `shared`.
fn opened_as(options: WindowOptions, shared: Shared) -> (WindowHost<Headless>, Tracer) {
    at(10);
    ran();
    let add = button(CountCommand::Add);
    let mut runtime = Runtime::for_test("2026-12-18T12:00:00Z");
    let root =
        runtime.open_root(Counter { count: 0, add: add.clone(), take: button(CountCommand::Take) });
    let host =
        WindowHost::open(Headless::default(), runtime, root, options, shared, clock).unwrap();
    (host, add)
}

fn pointer(host: &WindowHost<Headless>, kind: PointerKind, (x, y): (f64, f64)) -> Event {
    Event::Pointer(PointerEvent {
        window: host.id,
        kind,
        x,
        y,
        modifiers: Modifiers::default(),
        time: Duration::from_nanos(clock()),
    })
}

fn click(host: &mut WindowHost<Headless>, at: (f64, f64)) {
    let primary = dukui_platform::Button::Primary;
    for pressed in [true, false] {
        let event = pointer(host, PointerKind::Button { button: primary, pressed }, at);
        host.platform.push(event);
    }
}

fn ctrl(host: &WindowHost<Headless>, named: Named) -> Event {
    Event::Key(KeyEvent {
        window: host.id,
        key: Key::Named(named),
        code: 0,
        text: None,
        latin: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers { control: true, ..Modifiers::default() },
        time: Duration::from_nanos(clock()),
    })
}

/// Turns the host a second later, when any frame it plans is due: a
/// frame can wait for the one before it to show.
fn later(host: &mut WindowHost<Headless>) {
    NOW.set(clock() + 1_000 * MS);
    host.turn().unwrap();
}

/// Whether `done` comes true within two seconds, as the render thread
/// draws.
fn soon(mut done: impl FnMut() -> bool) -> bool {
    (0..2_000).any(|_| {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(1));
        false
    })
}

#[test]
fn a_click_sends_the_button_s_command_and_its_effect_shows() {
    let (mut host, _) = counter();
    assert_eq!(host.tree.node(&[0]).map(|column| column.children.len()), Some(1));
    click(&mut host, (10.0, 10.0));
    host.turn().unwrap();
    assert_eq!(ran(), ["count.add"]);
    assert_eq!(
        host.tree.node(&[0]).map(|column| column.children.len()),
        Some(2),
        "the take button shows once there is one to take"
    );
    click(&mut host, (100.0, 100.0));
    host.turn().unwrap();
    assert!(ran().is_empty(), "a click on no button sends nothing");
}

#[test]
fn a_shortcut_runs_its_command_only_while_the_command_shows() {
    let (mut host, _) = counter();
    let take = ctrl(&host, Named::Down);
    host.platform.push(take.clone());
    host.turn().unwrap();
    assert!(ran().is_empty(), "nothing to take shows no take button");
    host.platform.push(ctrl(&host, Named::Up));
    host.turn().unwrap();
    assert_eq!(ran(), ["count.add"]);
    host.platform.push(take);
    host.turn().unwrap();
    assert_eq!(ran(), ["count.take"]);
}

#[test]
fn a_resize_is_laid_out_once_and_its_frame_answers_the_last_configure() {
    let (mut host, add) = counter();
    let id = host.id;
    let laid_out = add.layouts.get();
    for (width, serial) in [(100, 7), (120, 8)] {
        host.platform.push(Event::Configure {
            window: id,
            size: Some(Size { width, height: 90 }),
            state: WindowState { active: true, ..WindowState::default() },
            scale: 1.0,
            serial: Some(serial),
        });
    }
    host.turn().unwrap();
    later(&mut host);
    assert_eq!(add.layouts.get(), laid_out + 1);
    assert!(soon(|| host.platform.shown(id).is_some_and(|shown| shown.width == 120)));
    assert_eq!(host.platform.acknowledged(id), [8]);
}

#[test]
fn no_frame_is_built_before_the_window_server_configures_the_window() {
    let (mut host, _) = opened(Size::default());
    let id = host.id;
    let configure = host.platform.events();
    assert!(matches!(configure[..], [Event::Configure { .. }]), "{configure:?}");
    // The person's look comes first, and changes how the window looks.
    let look = Look { scheme: Scheme::Light, ..Look::default() };
    host.platform.push(Event::Look(look));
    host.turn().unwrap();
    later(&mut host);
    assert_eq!(host.due, None);
    assert!(host.resized, "no frame was built");
    for event in configure {
        host.platform.push(event);
    }
    host.turn().unwrap();
    assert!(!host.resized, "the frame was built once configured");
    assert!(soon(|| host.platform.shown(id).is_some()));
}

#[test]
fn the_commands_are_asked_whether_they_can_run_only_after_a_batch_ran_or_the_view_changed() {
    let (mut host, _) = counter();
    let asked = ASKED.get();
    for _ in 0..3 {
        later(&mut host);
    }
    assert_eq!(ASKED.get(), asked, "nothing ran and nothing was viewed");
    click(&mut host, (10.0, 10.0));
    host.turn().unwrap();
    assert!(ASKED.get() > asked, "the add ran");
}

#[test]
fn a_look_re_themes_the_window() {
    let (mut host, _) = counter();
    let id = host.id;
    let corner = |host: &WindowHost<Headless>| {
        host.platform.shown(id).and_then(|shown| shown.pixels.last().copied())
    };
    let ground = |tokens: &Resolved| {
        let color = tokens.color(Token::Background);
        u32::from_be_bytes([color.alpha, color.red, color.green, color.blue])
    };
    assert!(soon(|| corner(&host) == Some(ground(Resolved::built_in()))));
    let look = Look { scheme: Scheme::Light, text_size: 100, ..Look::default() };
    host.platform.push(Event::Look(look));
    host.turn().unwrap();
    assert_eq!(host.tree.env().scheme, Scheme::Light);
    later(&mut host);
    assert!(soon(|| corner(&host) == Some(ground(Resolved::built_in_light()))));
}

#[test]
fn the_title_is_the_app_s_name_in_the_person_s_languages_or_as_the_window_opened() {
    let mut catalog = Catalog::new();
    catalog.add("en-US", "app-name = Counter\n");
    catalog.add("de", "app-name = Zähler\n");
    let mut shared = Shared::for_tests();
    shared.catalog = Rc::new(catalog);
    let options = WindowOptions {
        title: "Counter".into(),
        app_id: "org.example.counter".into(),
        ..WindowOptions::default()
    };
    let (mut host, _) = opened_as(options, shared);
    let id = host.id;
    host.turn().unwrap();
    assert_eq!(host.platform.title(id), Some("Counter"));
    let speaking = |languages: &[&str]| {
        Event::Look(Look {
            languages: languages.iter().map(|&language| language.to_owned()).collect(),
            ..Look::default()
        })
    };
    host.platform.push(speaking(&["de", "en-US"]));
    host.turn().unwrap();
    assert_eq!(host.platform.title(id), Some("Zähler"));
    assert_eq!(host.title, "Zähler", "the screen reader hears the title shown");
    host.platform.push(speaking(&["fr"]));
    host.turn().unwrap();
    assert_eq!(host.platform.title(id), Some("Counter"));
    assert_eq!(host.title, "Counter");
}

#[test]
fn the_pointer_shows_the_shape_its_widget_asks_for_and_a_widget_it_leaves_hears_so() {
    let (mut host, add) = counter();
    let id = host.id;
    host.platform.push(pointer(&host, PointerKind::Move, (10.0, 10.0)));
    host.turn().unwrap();
    assert_eq!(host.platform.cursor(id), Some(CursorShape::Pointer));
    host.platform.push(pointer(&host, PointerKind::Move, (300.0, 300.0)));
    host.turn().unwrap();
    assert_eq!(host.platform.cursor(id), Some(CursorShape::Default));
    let phases: Vec<PointerPhase> = add
        .seen
        .borrow()
        .iter()
        .filter_map(|event| match event {
            WidgetEvent::Pointer(pointer) => Some(pointer.phase()),
            _ => None,
        })
        .collect();
    assert_eq!(phases, [PointerPhase::Move, PointerPhase::Leave]);
}

#[test]
fn a_press_keeps_its_widget_until_the_button_comes_up_elsewhere() {
    let (mut host, add) = counter();
    let primary = dukui_platform::Button::Primary;
    let down = PointerKind::Button { button: primary, pressed: true };
    let up = PointerKind::Button { button: primary, pressed: false };
    for (kind, place) in
        [(down, (10.0, 10.0)), (PointerKind::Move, (300.0, 300.0)), (up, (300.0, 300.0))]
    {
        host.platform.push(pointer(&host, kind, place));
    }
    host.turn().unwrap();
    let phases: Vec<PointerPhase> = add
        .seen
        .borrow()
        .iter()
        .filter_map(|event| match event {
            WidgetEvent::Pointer(pointer) => Some(pointer.phase()),
            _ => None,
        })
        .collect();
    assert_eq!(phases, [PointerPhase::Down, PointerPhase::Move, PointerPhase::Up]);
}

#[test]
fn a_press_the_window_loses_is_cancelled_and_the_next_press_goes_where_the_pointer_is() {
    let (mut host, add) = counter();
    let primary = dukui_platform::Button::Primary;
    let down = PointerKind::Button { button: primary, pressed: true };
    for (kind, place) in
        [(down, (10.0, 10.0)), (PointerKind::Leave, (10.0, 10.0)), (down, (300.0, 300.0))]
    {
        host.platform.push(pointer(&host, kind, place));
    }
    host.turn().unwrap();
    let phases: Vec<PointerPhase> = add
        .seen
        .borrow()
        .iter()
        .filter_map(|event| match event {
            WidgetEvent::Pointer(pointer) if pointer.phase() != PointerPhase::Leave => {
                Some(pointer.phase())
            }
            _ => None,
        })
        .collect();
    assert_eq!(phases, [PointerPhase::Down, PointerPhase::Cancel]);
}

#[test]
fn frames_come_at_once_after_input_when_idle_and_a_lead_before_the_latch_when_one_waits() {
    // A small window, whose frames draw in well under a refresh.
    let (mut host, _) = counter_of(Size { width: 64, height: 48 });
    let id = host.id;
    let timing = FrameTiming {
        refresh: Some(Duration::from_nanos(REFRESH)),
        lead: Duration::from_millis(2),
        variable: false,
        screen: None,
    };
    host.platform.push(Event::Timing { window: id, timing });
    at(20);
    host.turn().unwrap();
    assert_eq!(host.due, None, "a frame's timing is no reason to draw");
    assert!(soon(|| host.render.timeline(id).len() == 1));
    // The first frame shows at 100 ms, which the frames after it count
    // from.
    host.platform.tick(Duration::from_millis(100));
    host.render.waker().wake();
    assert!(soon(|| host.render.timeline(id)[0].presented == Some(100 * MS)));

    at(105);
    click(&mut host, (10.0, 10.0));
    host.turn().unwrap();
    assert_eq!(host.due, None, "drawn at once: no frame waited to show");
    assert!(soon(|| host.render.timeline(id).len() == 2));

    at(106);
    click(&mut host, (10.0, 30.0));
    host.turn().unwrap();
    // The waiting frame, built at 105 ms, shows at the refresh after
    // 100 ms if it is drawn by that refresh's latch, as long as the
    // first frame took, and else at the one after: a slow machine, as a
    // busy test runner, draws longer. This one shows a refresh after it,
    // and starts its lead, the longest drawing and the margin before it.
    let timeline = host.render.timeline(id);
    let took = |frame: &Record| frame.commit - frame.render;
    let drawing = timeline.iter().map(took).max().unwrap();
    let spare = 500_000 + 260_000;
    let latch = 100 * MS + REFRESH - 2 * MS;
    let waiting_shows = if 105 * MS + took(&timeline[0]) + spare <= latch {
        100 * MS + REFRESH
    } else {
        100 * MS + 2 * REFRESH
    };
    let start = waiting_shows + REFRESH - 2 * MS - drawing - spare;
    assert!(start > clock(), "drawing 64 by 48 pixels took {drawing} ns");
    assert_eq!(host.due, Some(start));
    at(start / MS + 1);
    host.turn().unwrap();
    assert_eq!(host.due, None, "built once its start passed");
    assert!(soon(|| host.render.timeline(id).len() == 3));
    assert_eq!(ran(), ["count.add", "count.take"]);
}

#[test]
fn a_closed_window_ends_its_components_and_draws_no_more() {
    let (mut host, _) = counter();
    let id = host.id;
    host.platform.push(Event::Close(id));
    host.turn().unwrap();
    assert!(!host.open);
    assert!(!host.runtime.is_alive(host.root));
    host.platform.push(ctrl(&host, Named::Up));
    host.turn().unwrap();
    assert!(ran().is_empty());
    assert_eq!(host.due, None);
}

#[test]
fn a_press_keeps_its_widget_until_the_last_button_comes_up_and_names_every_button_held() {
    let (mut host, add) = counter();
    let (primary, secondary) = (dukui_platform::Button::Primary, dukui_platform::Button::Secondary);
    let press = |button, pressed| PointerKind::Button { button, pressed };
    for (kind, place) in [
        (press(primary, true), (10.0, 10.0)),
        (press(secondary, true), (300.0, 300.0)),
        (press(primary, false), (300.0, 300.0)),
        (PointerKind::Move, (310.0, 300.0)),
        (press(secondary, false), (310.0, 300.0)),
    ] {
        host.platform.push(pointer(&host, kind, place));
    }
    host.turn().unwrap();
    let seen: Vec<(PointerPhase, usize)> = add
        .seen
        .borrow()
        .iter()
        .filter_map(|event| match event {
            WidgetEvent::Pointer(pointer) => {
                Some((pointer.phase(), pointer.buttons().iter().count()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        seen,
        [
            (PointerPhase::Down, 1),
            (PointerPhase::Down, 2),
            (PointerPhase::Up, 1),
            (PointerPhase::Move, 1),
            (PointerPhase::Up, 0),
        ]
    );
}

/// Counts its steps, each of which starts the next one apart.
struct Steps;

#[derive(Clone, Debug, PartialEq)]
struct Next(u32);

impl Commands for Next {
    fn id(&self) -> &'static str {
        "steps.next"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

thread_local! {
    static STEPS: Cell<u32> = const { Cell::new(0) };
}

impl Component for Steps {
    type Command = Next;

    fn view(&self) -> Element<Next> {
        Element::empty()
    }

    fn run(&mut self, command: Next, cx: &mut Cx<Steps>) {
        STEPS.set(command.0);
        if command.0 < 3 {
            cx.run_apart(Next(command.0 + 1));
        }
    }
}

#[test]
fn audit_r2_a_command_run_apart_does_not_wait_for_the_next_event() {
    use crate::Origin;
    use crate::ids::Address;
    at(10);
    let mut runtime = Runtime::for_test("2026-12-18T12:00:00Z");
    let root = runtime.open_root(Steps);
    let options = WindowOptions { app_id: "org.example.steps".into(), ..WindowOptions::default() };
    let mut host =
        WindowHost::open(Headless::default(), runtime, root, options, Shared::for_tests(), clock)
            .unwrap();
    // The window shows, and what opening it asked for is done.
    for _ in 0..5 {
        later(&mut host);
    }
    host.runtime.send(Address::Instance(root), Box::new(Next(1)), Origin::Person);
    host.turn().unwrap();
    host.turn().unwrap();
    let left = host.wake_in();
    assert!(
        STEPS.get() == 3 || left < Duration::from_secs(1),
        "step {} ran, and the loop sleeps {left:?} with the next one queued",
        STEPS.get()
    );
}
