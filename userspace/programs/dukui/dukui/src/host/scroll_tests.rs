// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A scroll in the window host on the platform with no screen: the wheel
//! scrolls it by lines, fingers on a touchpad move it and a flick coasts,
//! and what the render thread reports of its scroll layer reaches it.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use dukui_platform::{
    Button, Event, Headless, Modifiers, PointerEvent, PointerKind, ScrollPhase, Size, WindowOptions,
};
use dukui_render::layer::{LayerId, Property};

use super::{AppHost, lock};
use crate::collection::list;
use crate::layout::ScrollPosition;
use crate::render::{Arrived, Report};
use crate::runtime::Runtime;
use crate::widget::probe::Tracer;
use crate::window_tree::env::Shared;
use crate::{Attributes, Commands, Component, Cx, Element, IntoElement, Text, layout};

const MS: u64 = 1_000_000;

thread_local! {
    /// The host's clock, which each test sets.
    static NOW: Cell<u64> = const { Cell::new(0) };
    /// What `.on_scroll` told the component, and when.
    static HEARD: RefCell<Vec<Heard>> = const { RefCell::new(Vec::new()) };
}

fn clock() -> u64 {
    NOW.get()
}

/// The layer the host's first scroll layer is told to the render thread as.
const LAYER: LayerId = LayerId(1);

/// The commands of a component that has none.
#[derive(Clone, Debug, PartialEq)]
enum Idle {}

impl Commands for Idle {
    fn id(&self) -> &'static str {
        match *self {}
    }

    fn attributes(&self) -> Attributes {
        match *self {}
    }

    fn message(&self) -> Option<Text> {
        match *self {}
    }
}

/// Forty rows of 60 by 100 in a scroll.
struct Rows;

impl Component for Rows {
    type Command = Idle;

    fn view(&self) -> Element<Idle> {
        let rows = (0..40).map(|_| Tracer::new(100.0, 60.0).element());
        layout::scroll(layout::arrange(layout::Arrangement::Col, rows)).into_element()
    }

    fn run(&mut self, command: Idle, _cx: &mut Cx<Rows>) {
        match command {}
    }
}

/// A window of 300 by 200 points around the rows, after its first turns.
fn rows() -> AppHost<Headless> {
    NOW.set(10 * MS);
    let options = WindowOptions {
        app_id: "org.example.rows".into(),
        size: Size { width: 300, height: 200 },
        ..WindowOptions::default()
    };
    let mut runtime = Runtime::for_test("2026-12-18T12:00:00Z");
    let root = runtime.open_root(Rows);
    let mut host = AppHost::open_for_test(
        Headless::default(),
        runtime,
        root,
        options,
        Shared::for_tests(),
        clock,
    )
    .unwrap();
    host.turn().unwrap();
    at(20, &mut host);
    host
}

/// Moves the clock to `milliseconds` and turns the host there.
fn at(milliseconds: u64, host: &mut AppHost<Headless>) {
    NOW.set(milliseconds * MS);
    host.turn().unwrap();
}

/// Tells the host the platform's scroll of `y` at the clock's time.
fn scroll(host: &mut AppHost<Headless>, y: f64, precise: bool, phase: ScrollPhase) {
    let kind = PointerKind::Scroll { x: 0.0, y, precise, phase };
    let time = Duration::from_nanos(clock());
    let (window, modifiers) = (host.windows[0].id, Modifiers::default());
    host.app.platform.push(Event::Pointer(PointerEvent {
        window,
        kind,
        x: 50.0,
        y: 50.0,
        modifiers,
        time,
    }));
    host.turn().unwrap();
}

/// Tells the host, as the render thread does, that the motion of
/// `property` of the scroll's layer arrived at `value` once the render
/// thread had taken the frame numbered `frame`.
fn arrived(host: &AppHost<Headless>, property: Property, value: f64, frame: u64) {
    let arrived = vec![Arrived { layer: LAYER, property, value }];
    lock(&host.app.reports).push(Report::Settled { window: host.windows[0].id, frame, arrived });
}

/// A press of the primary button in the scroll beside the rows, where no
/// row takes it, at the clock's time.
fn press(host: &mut AppHost<Headless>) {
    let kind = PointerKind::Button { button: Button::Primary, pressed: true };
    let time = Duration::from_nanos(clock());
    let (window, modifiers) = (host.windows[0].id, Modifiers::default());
    host.app.platform.push(Event::Pointer(PointerEvent {
        window,
        kind,
        x: 200.0,
        y: 50.0,
        modifiers,
        time,
    }));
    host.turn().unwrap();
}

/// Where the rows' column starts in the window.
fn top(host: &mut AppHost<Headless>) -> f64 {
    host.windows[0].lay_out(&mut host.app);
    host.windows[0].tree.node(&[0, 0]).expect("the scroll holds its content").place.top()
}

/// Fingers that move the rows 20 px every 10 ms from 100 ms, and lift at
/// 140 ms: 2,000 px a second.
fn flick(host: &mut AppHost<Headless>) {
    for (milliseconds, phase) in [
        (100, ScrollPhase::Begin),
        (110, ScrollPhase::Update),
        (120, ScrollPhase::Update),
        (130, ScrollPhase::Update),
    ] {
        at(milliseconds, host);
        scroll(host, 20.0, true, phase);
    }
    at(140, host);
    scroll(host, 0.0, true, ScrollPhase::End);
}

#[test]
fn a_wheel_notch_scrolls_the_window_s_scroll_by_three_lines_of_text() {
    let mut host = rows();
    scroll(&mut host, 1.0, false, ScrollPhase::Update);
    assert_eq!(top(&mut host), -57.0);
    scroll(&mut host, 0.5, false, ScrollPhase::Update);
    assert_eq!(top(&mut host), -85.5_f64.round(), "half a notch is a line and a half");
}

#[test]
fn fingers_move_the_scroll_with_them_and_a_flick_goes_on_as_the_render_thread_moves_it() {
    let mut host = rows();
    flick(&mut host);
    assert_eq!(top(&mut host), -80.0, "the coast starts where the fingers lifted");
    at(240, &mut host);
    let early = top(&mut host);
    assert!(early < -80.0 && early > -730.0, "a tenth of a second on: {early}");
    at(1_240, &mut host);
    let later = top(&mut host);
    assert!(later < early && later > -730.0, "a second on, still short of its stop: {later}");
}

#[test]
fn a_motion_the_render_thread_reports_arrived_leaves_the_scroll_where_it_stopped() {
    let mut host = rows();
    flick(&mut host);
    at(240, &mut host);
    arrived(&host, Property::Scroll, 726.0, host.windows[0].layering.frame());
    at(260, &mut host);
    assert_eq!(top(&mut host), -726.0);
    at(10_000, &mut host);
    assert_eq!(top(&mut host), -726.0, "it rests there");
}

#[test]
fn the_arrival_of_another_property_leaves_the_scroll_going() {
    let mut host = rows();
    flick(&mut host);
    at(240, &mut host);
    arrived(&host, Property::Y, 726.0, host.windows[0].layering.frame());
    at(260, &mut host);
    assert!(top(&mut host) > -726.0);
}

#[test]
fn a_motion_that_arrives_from_before_the_frame_that_told_the_coast_is_not_the_coast() {
    let mut host = rows();
    let before = host.windows[0].layering.frame();
    flick(&mut host);
    at(240, &mut host);
    let coasting = top(&mut host);
    arrived(&host, Property::Scroll, 90.0, before);
    at(250, &mut host);
    let on = top(&mut host);
    assert!(on < coasting && on > -730.0, "the coast goes on: {on}");
}

#[test]
fn a_press_that_stops_a_coast_leaves_the_scroll_where_the_render_thread_stopped_it() {
    let mut host = rows();
    flick(&mut host);
    at(240, &mut host);
    NOW.set(300 * MS);
    press(&mut host);
    let reckoned = top(&mut host);
    assert!(reckoned < -80.0 && reckoned > -730.0, "stopped short of its end: {reckoned}");
    at(310, &mut host);
    assert_eq!(top(&mut host), reckoned, "it moves no more");
    // The render thread started the coast at its first frame, after the
    // lift, so it has the content a little short of the UI thread's guess.
    let shown = -reckoned - 9.0;
    arrived(&host, Property::Scroll, shown, host.windows[0].layering.frame());
    at(320, &mut host);
    assert_eq!(top(&mut host), -shown, "where the screen shows it");
    scroll(&mut host, 1.0, false, ScrollPhase::Update);
    assert_eq!(top(&mut host), -(shown + 57.0), "a wheel goes on from there");
}

#[test]
fn a_scroll_that_nears_the_content_it_was_given_is_laid_out_where_it_coasts() {
    let mut host = rows();
    flick(&mut host);
    at(240, &mut host);
    let was = top(&mut host);
    NOW.set(340 * MS);
    host.windows[0].scroll_wants(&mut host.app, LAYER);
    assert!(host.windows[0].tree.needs_layout());
    assert!(top(&mut host) < was, "it follows the motion to the clock's time");
}

/// What `.on_scroll` tells the app: how far down the content is, whether
/// it moves, and, once heard, the clock's time in milliseconds.
#[derive(Clone, Debug, PartialEq)]
struct Heard {
    down: f64,
    moving: bool,
    at: u64,
}

impl Heard {
    fn of(position: ScrollPosition) -> Heard {
        Heard { down: position.offset().y, moving: position.moving(), at: 0 }
    }
}

impl Commands for Heard {
    fn id(&self) -> &'static str {
        "watched.scrolled"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

/// A scroll of forty rows, or a list of two hundred, that tells where it
/// scrolled.
struct Watched {
    list: bool,
}

impl Component for Watched {
    type Command = Heard;

    fn view(&self) -> Element<Heard> {
        if self.list {
            let items = |_: &Watched| (0..200_u32).collect::<Vec<_>>();
            let row = |_: &Watched, _: &u32| Tracer::new(100.0, 24.0).element();
            return list(items, row)
                .on_scroll(Heard::of)
                .accessible_name(Text::verbatim("Watched"))
                .into_element();
        }
        let rows = (0..40).map(|_| Tracer::new(100.0, 60.0).element());
        layout::scroll(layout::arrange(layout::Arrangement::Col, rows))
            .on_scroll(Heard::of)
            .into_element()
    }

    fn run(&mut self, command: Heard, _cx: &mut Cx<Watched>) {
        let at = clock() / MS;
        HEARD.with_borrow_mut(|heard| heard.push(Heard { at, ..command }));
    }
}

/// What a scroll, or a list, heard of fingers that move it 2 px every
/// 10 ms for a second and lift a fifth of a second later, with no flick.
fn heard_of_a_slow_drag(list: bool) -> Vec<Heard> {
    NOW.set(10 * MS);
    HEARD.with_borrow_mut(Vec::clear);
    let options = WindowOptions {
        app_id: "org.example.watched".into(),
        size: Size { width: 300, height: 200 },
        ..WindowOptions::default()
    };
    let mut runtime = Runtime::for_test("2026-12-18T12:00:00Z");
    let root = runtime.open_root(Watched { list });
    let mut host = AppHost::open_for_test(
        Headless::default(),
        runtime,
        root,
        options,
        Shared::for_tests(),
        clock,
    )
    .unwrap();
    host.turn().unwrap();
    // A list describes the rows beside its view in its first frames.
    for frame in 1..=8 {
        at(10 + frame * 10, &mut host);
    }
    HEARD.with_borrow_mut(Vec::clear);
    for step in 0..=100 {
        at(100 + step * 10, &mut host);
        let phase = if step == 0 { ScrollPhase::Begin } else { ScrollPhase::Update };
        scroll(&mut host, 2.0, true, phase);
    }
    at(1_300, &mut host);
    scroll(&mut host, 0.0, true, ScrollPhase::End);
    at(1_400, &mut host);
    HEARD.take()
}

/// Checks that what a scroll heard of a slow drag tells where it is four
/// times a second while it moves, and once more where it rests.
fn told_four_times_a_second(heard: &[Heard]) {
    let (moving, resting): (Vec<&Heard>, Vec<&Heard>) = heard.iter().partition(|h| h.moving);
    let times: Vec<u64> = moving.iter().map(|heard| heard.at).collect();
    assert_eq!(times, [100, 350, 600, 850, 1_100], "while the fingers move: {heard:?}");
    let downs: Vec<f64> = moving.iter().map(|heard| heard.down).collect();
    assert!(downs.is_sorted() && downs[0] < downs[4], "each tells where it is then: {downs:?}");
    let rest = resting.iter().map(|heard| (heard.down, heard.at)).collect::<Vec<_>>();
    assert!(matches!(rest[..], [(202.0, 1_300..)]), "once more as it rests: {rest:?}");
}

#[test]
fn a_scroll_tells_where_it_is_four_times_a_second_while_it_moves_and_once_at_rest() {
    told_four_times_a_second(&heard_of_a_slow_drag(false));
}

#[test]
fn a_list_tells_where_it_is_four_times_a_second_while_it_moves_and_once_at_rest() {
    told_four_times_a_second(&heard_of_a_slow_drag(true));
}

/// How many frames the host hands over in 20 refreshes of a still window
/// of the rows, while a composer that knows a screen `reach` pixels high
/// answers each as the render thread does.
fn frames_of_a_still_window(reach: u32) -> usize {
    use dukui_render::compose::Composer;

    NOW.set(10 * MS);
    let options = WindowOptions {
        app_id: "org.example.rows".into(),
        size: Size { width: 300, height: 200 },
        ..WindowOptions::default()
    };
    let mut runtime = Runtime::for_test("2026-12-18T12:00:00Z");
    let root = runtime.open_root(Rows);
    let mut host = AppHost::open_for_test(
        Headless::default(),
        runtime,
        root,
        options,
        Shared::for_tests(),
        clock,
    )
    .unwrap();
    host.windows[0].handed = Some(Vec::new());
    let mut composer: Option<Composer> = None;
    let mut frames = 0;
    for turn in 0..20_u64 {
        at(20 + turn * 17, &mut host);
        for (_, frame) in std::mem::take(host.windows[0].handed.as_mut().unwrap()) {
            frames += 1;
            if let Some((scene, damage)) = &frame.base {
                match &mut composer {
                    Some(composer) => {
                        composer.set_base(std::sync::Arc::clone(scene), damage.as_ref());
                    }
                    None => {
                        let scene = std::sync::Arc::clone(scene);
                        composer = Some(Composer::new(300, 200, scene, reach));
                    }
                }
            }
            let Some(composer) = &mut composer else { continue };
            for change in frame.changes {
                composer.apply(change, clock());
            }
            let wants = composer.sample(clock()).wants;
            if !wants.is_empty() {
                lock(&host.app.reports).push(Report::Wants(host.windows[0].id, wants));
            }
        }
    }
    frames
}

#[test]
fn a_still_scroll_on_a_screen_as_high_as_its_window_goes_idle() {
    let frames = frames_of_a_still_window(200);
    assert!(frames <= 3, "{frames} frames in 20 refreshes of a window where nothing moves");
}

#[test]
fn a_still_scroll_shorter_than_the_screen_goes_idle() {
    let frames = frames_of_a_still_window(1080);
    assert!(frames <= 3, "{frames} frames in 20 refreshes of a window where nothing moves");
}
