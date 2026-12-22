// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A list with sections coasting while the UI thread is held (section
//! 45.7): the window host builds the frames of a real list as fingers
//! flick it, and a render thread of the test's own draws them, and goes on
//! drawing the coast with no frame from the UI thread. Each frame shows
//! the header of the section at the view's top pinned there, across the
//! sections the coast passes, and the scroll bar's thumb moving down.

use std::cell::Cell;
use std::time::Duration;

use dukui_platform::{
    Event, Headless, Modifiers, PointerEvent, PointerKind, ScrollPhase, Size, WindowOptions,
};

use super::AppHost;
use crate::collection::list;
use crate::layout::{Arrangement, arrange};
use crate::render::frames::{REFRESH, Rig};
use crate::runtime::Runtime;
use crate::widget::probe::probe;
use crate::window_tree::env::Shared;
use crate::{Attributes, Commands, Component, Cx, Element, IntoElement, Text};

const MS: u64 = 1_000_000;

/// The window's size in pixels, one to a point.
const WIDTH: u32 = 300;
const HEIGHT: u32 = 200;

/// The sections, of three items each.
const SECTIONS: u8 = 8;

thread_local! {
    /// The host's clock, which each test sets.
    static NOW: Cell<u64> = const { Cell::new(0) };
}

fn clock() -> u64 {
    NOW.get()
}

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

/// Items numbered from 0 in sections of three. A header is a bar as wide
/// as `header_width` says, and an item one as wide as `item_width`, so a
/// row on the screen tells which section it belongs to.
struct Groups;

/// The items of the groups, numbered from 0.
fn group_items(_: &Groups) -> Vec<u32> {
    (0..u32::from(SECTIONS) * 3).collect()
}

/// The groups' sections, of three items each.
fn group_sections(_: &Groups) -> Vec<(u8, usize)> {
    (0..SECTIONS).map(|section| (section, 3)).collect()
}

/// The width of section `section`'s header's bar.
fn header_width(section: u8) -> u32 {
    200 + 5 * u32::from(section)
}

/// The width of an item's bar in section `section`.
fn item_width(section: u8) -> u32 {
    20 + 7 * u32::from(section)
}

impl Component for Groups {
    type Command = Idle;

    fn view(&self) -> Element<Idle> {
        let item = |_: &Groups, item: &u32| {
            let section = u8::try_from(item / 3).unwrap_or(u8::MAX);
            arrange(Arrangement::Row, [probe(f64::from(item_width(section)), 24.0)])
        };
        let header = |_: &Groups, section: &u8| {
            arrange(Arrangement::Row, [probe(f64::from(header_width(*section)), 20.0)])
        };
        list(group_items, item)
            .sections(group_sections, header)
            .accessible_name(Text::verbatim("Groups"))
            .into_element()
    }

    fn run(&mut self, command: Idle, _cx: &mut Cx<Groups>) {
        match command {}
    }
}

/// The window around the list, after its first turns, keeping the frames
/// it hands over.
fn groups() -> AppHost<Headless> {
    NOW.set(10 * MS);
    let options = WindowOptions {
        app_id: "org.example.groups".into(),
        size: Size { width: WIDTH, height: HEIGHT },
        ..WindowOptions::default()
    };
    let mut runtime = Runtime::for_test("2026-12-18T12:00:00Z");
    let root = runtime.open_root(Groups);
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
    host.turn().unwrap();
    at(20, &mut host);
    host
}

/// Moves the clock to `milliseconds` and turns the host there.
fn at(milliseconds: u64, host: &mut AppHost<Headless>) {
    NOW.set(milliseconds * MS);
    host.turn().unwrap();
}

/// Tells the host the fingers' scroll of `y` at the clock's time.
fn fingers(host: &mut AppHost<Headless>, y: f64, phase: ScrollPhase) {
    let kind = PointerKind::Scroll { x: 0.0, y, precise: true, phase };
    host.app.platform.push(Event::Pointer(PointerEvent {
        window: host.windows[0].id,
        kind,
        x: 100.0,
        y: 100.0,
        modifiers: Modifiers::default(),
        time: Duration::from_nanos(clock()),
    }));
    host.turn().unwrap();
}

/// What a row of the screen shows: the bar of a section's header or of
/// one of its items, as wide as the colored run across it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Header(u8),
    Item(u8),
    Other(u32),
}

/// What row `y` of the rig's screen shows, the bars being `bar` colored.
fn line(rig: &Rig, y: u32, bar: u32) -> Line {
    let run = (0..WIDTH).filter(|x| rig.shown_at(*x, y) == bar).count();
    let run = u32::try_from(run).unwrap_or(u32::MAX);
    let section = (0..SECTIONS).find(|section| header_width(*section) == run);
    if let Some(section) = section {
        return Line::Header(section);
    }
    match (0..SECTIONS).find(|section| item_width(*section) == run) {
        Some(section) => Line::Item(section),
        None => Line::Other(run),
    }
}

/// Where the thumb's top is down the screen: the first row whose pixel at
/// `x`, right of every bar, is not `ground`.
fn thumb_top(rig: &Rig, x: u32, ground: u32) -> Option<u32> {
    (0..HEIGHT).find(|y| rig.shown_at(x, *y) != ground)
}

#[test]
fn a_list_coasting_across_sections_while_the_ui_thread_is_held_keeps_each_header_pinned() {
    let mut host = groups();
    // Fingers move the list 5 px every 10 ms and lift: a coast of about
    // 160 px, across the 92 px of the first section and into the second.
    for (milliseconds, phase) in [
        (100, ScrollPhase::Begin),
        (110, ScrollPhase::Update),
        (120, ScrollPhase::Update),
        (130, ScrollPhase::Update),
    ] {
        at(milliseconds, &mut host);
        fingers(&mut host, 5.0, phase);
    }
    at(140, &mut host);
    fingers(&mut host, 0.0, ScrollPhase::End);
    // The UI thread builds the lift's frame when it falls due, and from
    // then on sends nothing: it is held.
    let due = host.windows[0].due().expect("the lift's frame is due");
    NOW.set(due.max(clock()));
    host.turn().unwrap();
    let handed = host.windows[0].handed.take().expect("the host kept its frames");
    let mut rig = Rig::sized(WIDTH, HEIGHT);
    let mut now = 0;
    for (_, frame) in handed {
        rig.window.frame(frame);
        rig.step(now);
        now += REFRESH;
    }
    let built = rig.records().len();
    // The bars' color: the first section's header holds the top.
    let bar = rig.shown_at(1, 1);
    let ground = rig.shown_at(WIDTH - 40, HEIGHT / 2);
    assert_eq!(line(&rig, 1, bar), Line::Header(0), "the first header at the top");
    let thumb_x = (WIDTH - 12..WIDTH)
        .find(|x| (0..HEIGHT).any(|y| rig.shown_at(*x, y) != ground))
        .expect("the thumb shows at the end edge");
    let mut tops = Vec::new();
    let mut pinned = Vec::new();
    for _ in 0..45 {
        rig.step(now);
        now += REFRESH;
        let top = line(&rig, 0, bar);
        let Line::Header(section) = top else {
            panic!("a header holds the view's top at every frame, not {top:?}, at {now}");
        };
        // Below the pinned header come its section's items, or the next
        // section's header pushing it away, past any ground between rows.
        let below = (1..HEIGHT)
            .map(|y| line(&rig, y, bar))
            .find(|shown| *shown != top && *shown != Line::Other(0));
        assert!(
            matches!(below, Some(Line::Item(of)) if of == section)
                || below == Some(Line::Header(section + 1)),
            "under section {section}'s header comes {below:?}, at {now}"
        );
        pinned.push(section);
        tops.push(thumb_top(&rig, thumb_x, ground).expect("the thumb shows"));
    }
    let records = rig.records();
    assert!(records.len() - built > 30, "the render thread drew the coast: {}", records.len());
    assert!(records[built..].iter().all(|record| record.build.is_none()), "drawn by itself");
    assert!(pinned.contains(&0) && pinned.contains(&1), "the coast crossed a section: {pinned:?}");
    assert!(pinned.windows(2).all(|pair| pair[1] >= pair[0]), "{pinned:?}");
    assert!(tops.windows(2).all(|pair| pair[1] >= pair[0]), "the thumb runs down: {tops:?}");
    assert!(tops.last() > tops.first(), "the thumb moved with the coast: {tops:?}");
}
