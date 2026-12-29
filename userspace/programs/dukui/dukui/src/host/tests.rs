// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window host on the platform with no screen, around a counter whose
//! buttons are probes: a click and a shortcut run their commands, a
//! shortcut runs only while its command shows, a resize is laid out once,
//! a look re-themes the window, the pointer's shape and hover follow the
//! widgets under it, and frames are planned to the latch lead.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dukui_platform::{
    CursorShape, Event, FrameTiming, Headless, Key, KeyEvent, Look, Modifiers, Named, Platform,
    PointerEvent, PointerKind, Scheme, Size, WindowOptions, WindowState,
};
use dukui_tokens::{Resolved, Token};

use super::AppHost;
use super::clock::{ClockHeard, ClockWatch};
use crate::command::Route;
use crate::element::{Act, Element};
use crate::i18n::Catalog;
use crate::ids::Address;
use crate::render::Record;
use crate::runtime::Runtime;
use crate::widget::probe::Tracer;
use crate::widget::{Event as WidgetEvent, PointerPhase};
use crate::window_tree::env::Shared;
use crate::{
    Attributes, CommandState, Commands, Component, Cx, IntoElement as _, Origin, Text, col,
    text_field,
};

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
fn counter() -> (AppHost<Headless>, Tracer) {
    counter_of(Size::default())
}

/// The counter's window of `size` points, or the default size.
fn counter_of(size: Size) -> (AppHost<Headless>, Tracer) {
    let (mut host, add) = opened(size);
    host.turn().unwrap();
    (host, add)
}

/// The counter's window of `size` points, or the default size, opened:
/// what the platform said of it waits for the first turn.
fn opened(size: Size) -> (AppHost<Headless>, Tracer) {
    let options =
        WindowOptions { app_id: "org.example.counter".into(), size, ..WindowOptions::default() };
    opened_as(options, Shared::for_tests())
}

/// The counter's window opened with `options` and `shared`.
fn opened_as(options: WindowOptions, shared: Shared) -> (AppHost<Headless>, Tracer) {
    opened_on(Headless::default(), options, shared)
}

/// The same on `platform`.
fn opened_on(
    platform: Headless,
    options: WindowOptions,
    shared: Shared,
) -> (AppHost<Headless>, Tracer) {
    at(10);
    ran();
    let add = button(CountCommand::Add);
    let mut runtime = Runtime::for_test("2026-12-18T12:00:00Z");
    let root =
        runtime.open_root(Counter { count: 0, add: add.clone(), take: button(CountCommand::Take) });
    let host = AppHost::open_for_test(platform, runtime, root, options, shared, clock).unwrap();
    (host, add)
}

fn pointer(host: &AppHost<Headless>, kind: PointerKind, (x, y): (f64, f64)) -> Event {
    Event::Pointer(PointerEvent {
        window: host.windows[0].id,
        kind,
        x,
        y,
        modifiers: Modifiers::default(),
        time: Duration::from_nanos(clock()),
    })
}

fn click(host: &mut AppHost<Headless>, at: (f64, f64)) {
    let primary = dukui_platform::Button::Primary;
    for pressed in [true, false] {
        let event = pointer(host, PointerKind::Button { button: primary, pressed }, at);
        host.app.platform.push(event);
    }
}

fn ctrl(host: &AppHost<Headless>, named: Named) -> Event {
    Event::Key(KeyEvent {
        window: host.windows[0].id,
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
fn later(host: &mut AppHost<Headless>) {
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
    assert_eq!(host.windows[0].tree.node(&[0]).map(|column| column.children.len()), Some(1));
    click(&mut host, (10.0, 10.0));
    host.turn().unwrap();
    assert_eq!(ran(), ["count.add"]);
    assert_eq!(
        host.windows[0].tree.node(&[0]).map(|column| column.children.len()),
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
    host.app.platform.push(take.clone());
    host.turn().unwrap();
    assert!(ran().is_empty(), "nothing to take shows no take button");
    host.app.platform.push(ctrl(&host, Named::Up));
    host.turn().unwrap();
    assert_eq!(ran(), ["count.add"]);
    host.app.platform.push(take);
    host.turn().unwrap();
    assert_eq!(ran(), ["count.take"]);
}

#[test]
fn a_resize_is_laid_out_once_and_its_frame_answers_the_last_configure() {
    let (mut host, add) = counter();
    let id = host.windows[0].id;
    let laid_out = add.layouts.get();
    for (width, serial) in [(100, 7), (120, 8)] {
        host.app.platform.push(Event::Configure {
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
    assert!(soon(|| host.app.platform.shown(id).is_some_and(|shown| shown.width == 120)));
    assert_eq!(host.app.platform.acknowledged(id), [8]);
}

#[test]
fn no_frame_is_built_before_the_window_server_configures_the_window() {
    let (mut host, _) = opened(Size::default());
    let id = host.windows[0].id;
    let configure = host.app.platform.events();
    assert!(matches!(configure[..], [Event::Configure { .. }]), "{configure:?}");
    // The person's look comes first, and changes how the window looks.
    let look = Look { scheme: Scheme::Light, ..Look::default() };
    host.app.platform.push(Event::Look(look));
    host.turn().unwrap();
    later(&mut host);
    assert_eq!(host.windows[0].due, None);
    assert!(host.windows[0].resized, "no frame was built");
    for event in configure {
        host.app.platform.push(event);
    }
    host.turn().unwrap();
    assert!(!host.windows[0].resized, "the frame was built once configured");
    assert!(soon(|| host.app.platform.shown(id).is_some()));
}

#[test]
fn a_window_that_chooses_its_size_keeps_to_the_room_that_the_window_server_has() {
    let (mut host, _) = opened(Size::default());
    let window = host.windows[0].id;
    drop(host.app.platform.events());
    let size = |width, height| Size { width, height };
    // The default of 640 by 480, in large text.
    host.app.platform.push(Event::Look(Look { text_size: 150, ..Look::default() }));
    host.app.platform.push(Event::Room { window, size: size(1270, 680) });
    host.app.platform.push(Event::Configure {
        window,
        size: None,
        state: WindowState::default(),
        scale: 1.0,
        serial: None,
    });
    host.turn().unwrap();
    assert_eq!(host.windows[0].size, size(960, 680));
    // Once it is open, its size is the person's.
    host.app.platform.push(Event::Room { window, size: size(300, 200) });
    host.turn().unwrap();
    assert_eq!(host.windows[0].size, size(960, 680));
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
fn the_first_window_opens_in_the_look_that_was_told_by_then() {
    let mut platform = Headless::default();
    for scheme in [Scheme::HighContrast, Scheme::Light] {
        platform.push(Event::Look(Look { scheme, text_size: 150, ..Look::default() }));
    }
    let (host, _) = opened_on(platform, WindowOptions::default(), Shared::for_tests());
    let env = host.windows[0].tree.env();
    assert_eq!((env.scheme, env.text_size), (Scheme::Light, 1.5));
    // The app hears of it all the same, as the desktop does of its panels'.
    let told = host.app.platform.look().map(|look| look.scheme);
    assert_eq!(told, Some(Scheme::Light));
}

#[test]
fn a_look_re_themes_the_window() {
    let (mut host, _) = counter();
    let id = host.windows[0].id;
    let corner = |host: &AppHost<Headless>| {
        host.app.platform.shown(id).and_then(|shown| shown.pixels.last().copied())
    };
    let ground = |tokens: &Resolved| {
        let color = tokens.color(Token::Background);
        u32::from_be_bytes([color.alpha, color.red, color.green, color.blue])
    };
    assert!(soon(|| corner(&host) == Some(ground(Resolved::built_in()))));
    let look = Look { scheme: Scheme::Light, text_size: 100, ..Look::default() };
    host.app.platform.push(Event::Look(look));
    host.turn().unwrap();
    assert_eq!(host.windows[0].tree.env().scheme, Scheme::Light);
    later(&mut host);
    assert!(soon(|| corner(&host) == Some(ground(Resolved::built_in_light()))));
}

#[test]
fn the_title_is_the_app_s_name_in_the_person_s_languages_or_as_the_window_opened() {
    let mut catalog = Catalog::new();
    catalog.add("en-US", "app-name = Counter\n");
    catalog.add("de", "app-name = Zähler\n");
    let mut shared = Shared::for_tests();
    shared.catalog = Arc::new(catalog);
    let options = WindowOptions {
        title: "Counter".into(),
        app_id: "org.example.counter".into(),
        ..WindowOptions::default()
    };
    let (mut host, _) = opened_as(options, shared);
    let id = host.windows[0].id;
    host.turn().unwrap();
    assert_eq!(host.app.platform.title(id), Some("Counter"));
    let speaking = |languages: &[&str]| {
        Event::Look(Look {
            languages: languages.iter().map(|&language| language.to_owned()).collect(),
            ..Look::default()
        })
    };
    host.app.platform.push(speaking(&["de", "en-US"]));
    host.turn().unwrap();
    assert_eq!(host.app.platform.title(id), Some("Zähler"));
    assert_eq!(host.windows[0].title, "Zähler", "the screen reader hears the title shown");
    host.app.platform.push(speaking(&["fr"]));
    host.turn().unwrap();
    assert_eq!(host.app.platform.title(id), Some("Counter"));
    assert_eq!(host.windows[0].title, "Counter");
}

#[test]
fn the_pointer_shows_the_shape_its_widget_asks_for_and_a_widget_it_leaves_hears_so() {
    let (mut host, add) = counter();
    let id = host.windows[0].id;
    host.app.platform.push(pointer(&host, PointerKind::Move, (10.0, 10.0)));
    host.turn().unwrap();
    assert_eq!(host.app.platform.cursor(id), Some(CursorShape::Pointer));
    host.app.platform.push(pointer(&host, PointerKind::Move, (300.0, 300.0)));
    host.turn().unwrap();
    assert_eq!(host.app.platform.cursor(id), Some(CursorShape::Default));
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
        host.app.platform.push(pointer(&host, kind, place));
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
        host.app.platform.push(pointer(&host, kind, place));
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
    let id = host.windows[0].id;
    let timing = FrameTiming {
        refresh: Some(Duration::from_nanos(REFRESH)),
        lead: Duration::from_millis(2),
        variable: false,
        screen: None,
    };
    host.app.platform.push(Event::Timing { window: id, timing });
    at(20);
    host.turn().unwrap();
    assert_eq!(host.windows[0].due, None, "a frame's timing is no reason to draw");
    assert!(soon(|| host.app.render.timeline(id).len() == 1));
    // The first frame shows at 100 ms, which the frames after it count
    // from.
    host.app.platform.tick(Duration::from_millis(100));
    host.app.render.waker().wake();
    assert!(soon(|| host.app.render.timeline(id)[0].presented == Some(100 * MS)));

    at(105);
    click(&mut host, (10.0, 10.0));
    host.turn().unwrap();
    assert_eq!(host.windows[0].due, None, "drawn at once: no frame waited to show");
    assert!(soon(|| host.app.render.timeline(id).len() == 2));

    at(106);
    click(&mut host, (10.0, 30.0));
    host.turn().unwrap();
    // The waiting frame, built at 105 ms, shows at the refresh after
    // 100 ms if it is drawn by that refresh's latch, as long as the
    // first frame took, and else at the one after: a slow machine, as a
    // busy test runner, draws longer. This one shows a refresh after it,
    // and starts its lead, the longest drawing and the margin before it.
    let timeline = host.app.render.timeline(id);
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
    assert_eq!(host.windows[0].due, Some(start));
    at(start / MS + 1);
    host.turn().unwrap();
    assert_eq!(host.windows[0].due, None, "built once its start passed");
    assert!(soon(|| host.app.render.timeline(id).len() == 3));
    assert_eq!(ran(), ["count.add", "count.take"]);
}

#[test]
fn a_closed_window_ends_its_components_and_draws_no_more() {
    let (mut host, _) = counter();
    let (id, root) = (host.windows[0].id, host.windows[0].root);
    let up = ctrl(&host, Named::Up);
    host.app.platform.push(Event::Close(id));
    host.turn().unwrap();
    assert!(host.windows.is_empty(), "the app lets its closed window go");
    assert!(!host.app.runtime.is_alive(root));
    host.app.platform.push(up);
    host.turn().unwrap();
    assert!(ran().is_empty());
    assert!(host.app.platform.title(id).is_none(), "the platform's window closed");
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
        host.app.platform.push(pointer(&host, kind, place));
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

#[test]
fn the_loop_does_not_sleep_while_a_turn_left_work_that_no_event_brings() {
    let (mut host, _) = counter();
    later(&mut host);
    assert!(!host.behind());
    assert!(host.wake_in() > Duration::ZERO);
    host.app.asks.push(super::windows::AppAsk::Quit);
    assert!(host.behind());
    assert_eq!(host.wake_in(), Duration::ZERO);
}

#[test]
fn a_wait_that_the_time_zone_ends_leaves_nothing_of_it_for_the_next() {
    let (mut host, _) = counter();
    let folder = std::env::temp_dir().join(format!("dukui-wait-zone-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    host.clock = ClockWatch::new(&folder.join("localtime"));
    std::fs::write(folder.join("localtime"), "").unwrap();
    let long = Duration::from_secs(60);
    let started = Instant::now();
    host.wait(started + long).unwrap();
    assert!(started.elapsed() < long);
    assert_eq!(host.clock.heard(), ClockHeard::default());
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A field of text that shows once there is a text, as an editor's does when
/// its file is read.
struct Written(Option<String>);

#[derive(Commands)]
enum WrittenCommand {
    /// The text there is now.
    #[command(internal)]
    Is(String),
}

impl Component for Written {
    type Command = WrittenCommand;

    fn view(&self) -> Element<WrittenCommand> {
        let named = |text: &String| {
            text_field(text, WrittenCommand::Is).accessible_name(Text::data("Body"))
        };
        col![self.0.as_ref().map(named)]
    }

    fn run(&mut self, command: WrittenCommand, _cx: &mut Cx<Written>) {
        let WrittenCommand::Is(text) = command;
        self.0 = Some(text);
    }
}

/// Each frame of a long text costs all of its lines, so none is drawn that
/// differs by the ring around it alone.
#[test]
fn a_field_that_comes_into_view_is_drawn_once_with_the_keyboard_in_it() {
    at(10);
    let mut runtime = Runtime::for_test("2026-12-18T12:00:00Z");
    let root = runtime.open_root(Written(None));
    let options = WindowOptions { app_id: "org.example.written".into(), ..Default::default() };
    let platform = Headless::default();
    let mut host =
        AppHost::open_for_test(platform, runtime, root, options, Shared::for_tests(), clock)
            .unwrap();
    host.windows[0].keep_frames();
    later(&mut host);
    later(&mut host);
    assert_eq!(host.windows[0].kept_frames().len(), 1, "nothing to show yet");
    assert_eq!(host.windows[0].tree.focus(), None);
    let read = Box::new(WrittenCommand::Is("Dear lake".into()));
    host.app.runtime.send(Address::Instance(root), read, Origin::App);
    later(&mut host);
    later(&mut host);
    assert!(host.windows[0].tree.focus().is_some());
    assert_eq!(host.windows[0].kept_frames().len(), 1, "the text, with its ring and caret");
}
