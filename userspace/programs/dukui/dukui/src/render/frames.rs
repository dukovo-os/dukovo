// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The render thread's frames, over the platform with no screen: motion
//! drawn while the UI thread is busy, hidden windows, the spare buffer,
//! resizes, and an element lifted into a layer of its own while it moves
//! (section 45.7, PRs 2f and 4b). Other tests hand the frames a real
//! window built to the [`Rig`] here, to see what the screen shows.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use dukui_platform::{
    Canvas, Commit, Event, FrameTiming, Headless, Held, Interest, Platform, PlatformError,
    Presenter, Size, Wait, WindowId, WindowOptions, WindowState,
};
use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, Size as Area};
use dukui_render::layer::{Change, Constraint, LayerId, Property, Scrolling, Spec, Track};
use dukui_render::motion::{Coast, Motion};
use dukui_render::painter::Painter;
use dukui_render::scene::Scene;
use dukui_render::tiles::Renderer;

use super::handover::{Frame, Note};
use super::thread::{RenderThread, Timelines};
use super::timeline::Record;
use super::window::Window;
use super::{Arrived, Report};

mod loops;
mod whole;

const MS: u64 = 1_000_000;
/// A refresh of a 60 Hz screen.
pub(crate) const REFRESH: u64 = 16_666_667;
const CARD: LayerId = LayerId(1);
const LIST: LayerId = LayerId(2);
const THUMB: LayerId = LayerId(3);

/// A scene filled with `color`, `size` pixels.
fn filled(color: Color, size: (u16, u16)) -> Arc<Scene> {
    let mut scene = Scene::new(1.0);
    let all = Rect::new(Point::new(0.0, 0.0), Area::new(f64::from(size.0), f64::from(size.1)));
    Painter::new(&mut scene, all).fill(&all, color);
    Arc::new(scene)
}

fn spec(size: (u16, u16), scene: Arc<Scene>) -> Spec {
    Spec { size, scene, parent: None, anchor: (0.0, 0.0), scrolling: None, constraint: None }
}

/// A frame of `size` whose base is gray all over.
fn based(size: (u16, u16)) -> Frame {
    let mut frame = Frame::new(size, 1.0, (0, 0));
    frame.base = Some((filled(Color::rgb8(128, 128, 128), size), None));
    frame
}

/// A window on the platform with no screen, as the render thread keeps it.
pub(crate) struct Rig {
    screen: Headless,
    presenter: Box<dyn Presenter>,
    pub(crate) window: Window,
    id: WindowId,
    timelines: Timelines,
    renderer: Renderer,
    reports: Vec<Report>,
    /// When the last step ended.
    last: u64,
}

impl Rig {
    fn new() -> Rig {
        Rig::sized(320, 200)
    }

    /// A window of `width` by `height` pixels that has the focus.
    pub(crate) fn sized(width: u32, height: u32) -> Rig {
        let mut screen = Headless::with_scale(1.0);
        let options = WindowOptions { size: Size { width, height }, ..WindowOptions::default() };
        let id = screen.open(&options).unwrap();
        let presenter = screen.presenter().unwrap();
        let timelines = Timelines::default();
        let mut rig = Rig {
            // Work takes no time on its clock, so that each step is the same on any machine.
            window: Window::new(id, Arc::clone(&timelines)).with_clock(|| 0),
            screen,
            presenter,
            id,
            timelines,
            renderer: Renderer::new(),
            reports: Vec::new(),
            last: 0,
        };
        rig.state(WindowState { active: true, ..WindowState::default() }, 0);
        rig
    }

    fn state(&mut self, state: WindowState, now: u64) {
        self.window.state(state, None, now, &mut *self.presenter).unwrap();
    }

    /// Does what falls due up to `now`, each at its time, as the render
    /// thread would; then the screen refreshes at `now` and the window
    /// hears of it.
    pub(crate) fn step(&mut self, now: u64) {
        self.draw(now);
        self.refresh(now);
    }

    /// Does what falls due up to `now`.
    fn draw(&mut self, now: u64) {
        let mut at = self.last;
        for _ in 0..64 {
            let reports = Mutex::new(Vec::new());
            let tell = |report| reports.lock().unwrap_or_else(PoisonError::into_inner).push(report);
            self.window.let_loops_go(false, &tell);
            self.window.heed(at);
            let Some(due) = self.window.due(at).filter(|due| *due <= now) else {
                self.reports.extend(reports.into_inner().unwrap());
                break;
            };
            at = due.max(at);
            self.window.work(at, &mut *self.presenter, &self.renderer, &tell).unwrap();
            self.reports.extend(reports.into_inner().unwrap());
        }
        self.last = now;
    }

    /// The screen refreshes at `now`, and the window hears of it.
    fn refresh(&mut self, now: u64) {
        self.screen.tick(Duration::from_nanos(now));
        for event in self.presenter.events() {
            match event {
                Event::Presented { frame, time, refresh, .. } => {
                    self.window.presented(frame, u64::try_from(time.as_nanos()).unwrap(), refresh);
                }
                Event::Free(_) => self.window.free(),
                _ => {}
            }
        }
    }

    fn about_to_show(&mut self, now: u64) {
        let reports = Mutex::new(Vec::new());
        let tell = |report| reports.lock().unwrap_or_else(PoisonError::into_inner).push(report);
        self.window.about_to_show(now, &mut *self.presenter, &self.renderer, &tell).unwrap();
        self.reports.extend(reports.into_inner().unwrap());
    }

    /// The frames it drew, oldest first.
    pub(crate) fn records(&self) -> Vec<Record> {
        self.timelines.lock().unwrap()[&self.id].records().copied().collect()
    }

    fn buffers(&self) -> usize {
        self.presenter.held(self.id).buffers
    }

    /// The color of the shown frame's pixel at (`x`, `y`), as 0xAARRGGBB.
    pub(crate) fn shown_at(&self, x: u32, y: u32) -> u32 {
        let shown = self.screen.shown(self.id).unwrap();
        shown.pixels[(y * shown.width + x) as usize]
    }

    /// The shown frame's pixels, row by row from the top.
    pub(crate) fn shown(&self) -> Vec<u32> {
        self.screen.shown(self.id).unwrap().pixels.clone()
    }

    /// Whether the frame on the screen said that it covers all under it.
    pub(crate) fn covers(&self) -> bool {
        self.screen.shown(self.id).unwrap().covers
    }
}

#[test]
fn a_frame_is_drawn_in_the_buffer_s_byte_order_and_answers_its_configure() {
    let mut rig = Rig::new();
    let mut frame = based((320, 200));
    frame.configure = Some(5);
    let card = filled(Color::rgb8(255, 0, 0), (40, 30));
    frame.changes.push(Change::Set { layer: CARD, spec: spec((40, 30), card), changed: None });
    frame.changes.push(Change::Jump { layer: CARD, property: Property::X, value: 100.0 });
    rig.window.frame(frame);
    rig.step(0);
    assert_eq!(rig.shown_at(110, 10), 0xffff_0000, "red, as the window server reads it");
    assert_eq!(rig.shown_at(10, 10), 0xff80_8080);
    assert_eq!(rig.screen.acknowledged(rig.id), [5]);
    assert_eq!(rig.records().len(), 1);
    assert!(rig.window.due(1).is_none(), "nothing more to do");
}

#[test]
fn a_frame_of_the_inspectors_marks_that_joins_one_of_the_apps_is_the_apps() {
    let marks = Frame { marks: true, ..Frame::new((8, 8), 1.0, (2, 3)) };
    let mut waits = based((8, 8));
    waits.join(marks.clone());
    assert!(!waits.marks);
    let mut waits = marks.clone();
    waits.join(marks);
    assert!(waits.marks);
}

#[test]
fn a_motion_is_drawn_by_the_render_thread_alone_at_each_refresh_until_it_settles() {
    let mut rig = Rig::new();
    let mut frame = based((320, 200));
    frame.changes.push(Change::Set {
        layer: CARD,
        spec: spec((40, 30), filled(Color::rgb8(0, 0, 255), (40, 30))),
        changed: None,
    });
    frame.changes.push(Change::Animate {
        layer: CARD,
        property: Property::X,
        motion: Motion::Medium,
        target: 200.0,
        velocity: None,
        delay: 0,
    });
    rig.window.frame(frame);
    let mut now = 0;
    for _ in 0..30 {
        rig.step(now);
        now += REFRESH;
    }
    let records = rig.records();
    let by_itself = records.iter().filter(|record| record.build.is_none()).count();
    assert!((9..=11).contains(&by_itself), "a frame each refresh for 160 ms: {by_itself}");
    let arrived = vec![Arrived { layer: CARD, property: Property::X, value: 200.0 }];
    assert_eq!(rig.reports, [Report::Settled { window: rig.id, frame: 0, arrived }]);
    assert_eq!(rig.shown_at(205, 5), 0xff00_00ff, "it arrived");
    let shown: Vec<u64> = records.iter().filter_map(|record| record.presented).collect();
    assert!(
        shown.windows(2).all(|pair| pair[1] - pair[0] == REFRESH),
        "no refresh missed: {shown:?}"
    );
}

#[test]
fn motions_show_at_most_the_rate_they_are_given_but_a_scroll_keeps_the_display_s() {
    let gaps = |most: Option<u32>, scroll: bool| {
        let mut rig = Rig::new();
        rig.window.set_rate(most);
        let mut frame = based((320, 200));
        let scrolling = scroll.then_some(Scrolling { length: 4_000, recorded: 0..4_000 });
        let size = (40, if scroll { 4_000 } else { 30 });
        let layer = Spec { scrolling, ..spec((40, 30), striped(size)) };
        frame.changes.push(Change::Set { layer: CARD, spec: layer, changed: None });
        frame.changes.push(Change::Animate {
            layer: CARD,
            property: if scroll { Property::Scroll } else { Property::X },
            motion: Motion::Medium,
            target: 200.0,
            velocity: None,
            delay: 0,
        });
        rig.window.frame(frame);
        for step in 0..30 {
            rig.step(step * REFRESH);
        }
        let shown: Vec<u64> = rig.records().iter().filter_map(|record| record.presented).collect();
        let gaps: Vec<u64> = shown.windows(2).map(|pair| (pair[1] - pair[0]) / REFRESH).collect();
        assert!(gaps.len() >= 4, "the motion runs: {gaps:?}");
        gaps
    };
    assert!(gaps(Some(60), false).iter().all(|gap| *gap == 1));
    assert!(gaps(Some(30), false).iter().all(|gap| *gap == 2));
    assert!(gaps(Some(30), true).iter().all(|gap| *gap == 1));
}

#[test]
fn a_hidden_window_draws_nothing_and_after_30_seconds_keeps_only_its_shown_buffer() {
    let mut rig = Rig::new();
    rig.window.frame(based((320, 200)));
    rig.step(0);
    rig.window.frame(based((320, 200)));
    rig.step(REFRESH);
    let hidden = WindowState { suspended: true, ..WindowState::default() };
    rig.window.state(hidden, Some(9), 2 * REFRESH, &mut *rig.presenter).unwrap();
    assert_eq!(rig.screen.acknowledged(rig.id), [9], "answered at once, with no frame");
    rig.window.frame(based((320, 200)));
    rig.step(3 * REFRESH);
    assert_eq!(rig.records().len(), 2, "views wait and nothing is committed");
    rig.step(29 * 1_000 * MS);
    assert!(rig.buffers() >= 2);
    rig.step(31 * 1_000 * MS);
    assert_eq!(rig.buffers(), 1, "the one the window server shows");
    rig.state(WindowState { active: true, ..WindowState::default() }, 32 * 1_000 * MS);
    rig.step(32 * 1_000 * MS);
    assert_eq!(rig.records().len(), 3, "the frame that waited shows");
}

#[test]
fn a_window_shown_again_with_nothing_changed_commits_nothing() {
    let mut rig = Rig::new();
    rig.window.frame(based((320, 200)));
    rig.step(0);
    rig.state(WindowState { suspended: true, ..WindowState::default() }, REFRESH);
    rig.step(2 * REFRESH);
    rig.state(WindowState { active: true, ..WindowState::default() }, 3 * REFRESH);
    rig.step(3 * REFRESH);
    assert_eq!(rig.records().len(), 1);
}

#[test]
fn a_frame_that_a_call_waits_for_is_told_of_once_drawn_even_when_no_pixel_changed() {
    let mut rig = Rig::new();
    let mut first = based((320, 200));
    first.serial = 1;
    rig.window.frame(first);
    rig.step(0);
    assert_eq!(rig.reports, [], "nothing waits for it");
    let mut waited_for = Frame::new((320, 200), 1.0, (5, 6));
    waited_for.serial = 2;
    waited_for.tells = true;
    rig.window.frame(waited_for);
    rig.step(REFRESH);
    rig.step(2 * REFRESH);
    assert_eq!(rig.reports, [Report::Drawn(rig.id, 2)]);
}

#[test]
fn a_built_frame_that_changes_no_pixel_is_recorded_as_one_that_never_shows() {
    let mut rig = Rig::new();
    rig.window.frame(based((320, 200)));
    rig.step(0);
    rig.window.frame(Frame::new((320, 200), 1.0, (5, 6)));
    rig.step(REFRESH);
    let records = rig.records();
    assert_eq!(records.len(), 2);
    let (first, unchanged) = (records[0], records[1]);
    assert_eq!(
        (unchanged.build, unchanged.discarded, unchanged.presented, unchanged.damage),
        (Some((5, 6)), true, None, 0)
    );
    assert!(unchanged.number > first.number, "a number of its own");
    // Nothing was committed for it: the screen shows the first frame.
    assert_eq!(rig.screen.shown(rig.id).unwrap().number, first.number);
}

#[test]
fn at_a_hint_the_spare_holds_the_shown_frame_and_goes_if_the_show_does_not_come() {
    let mut rig = Rig::new();
    let mut first = based((320, 200));
    first.changes.push(Change::Set {
        layer: CARD,
        spec: spec((40, 30), filled(Color::rgb8(0, 200, 0), (40, 30))),
        changed: None,
    });
    rig.window.frame(first);
    rig.step(0);
    rig.state(WindowState { suspended: true, ..WindowState::default() }, REFRESH);
    rig.step(REFRESH);
    let kept = rig.buffers();
    rig.about_to_show(2 * REFRESH);
    assert_eq!(rig.buffers(), kept + 1, "the spare");
    rig.step(2 * REFRESH + 1_999 * MS);
    assert_eq!(rig.buffers(), kept + 1);
    rig.step(2 * REFRESH + 2_000 * MS);
    assert_eq!(rig.buffers(), kept, "no show 2 seconds after the hint");
    assert_eq!(rig.reports, [Report::Spare(rig.id, true), Report::Spare(rig.id, false)]);
    let hint = 3_000 * MS;
    rig.about_to_show(hint);
    rig.window.show_canceled(&mut *rig.presenter, &|report| {
        assert_eq!(report, Report::Spare(rig.id, false));
    });
    assert_eq!(rig.buffers(), kept, "canceled");
    rig.about_to_show(hint);
    let mut moved = Frame::new((320, 200), 1.0, (0, 0));
    moved.changes.push(Change::Jump { layer: CARD, property: Property::Y, value: 100.0 });
    rig.window.frame(moved);
    rig.state(WindowState { active: true, ..WindowState::default() }, hint + MS);
    rig.step(hint + MS);
    let last = *rig.records().last().unwrap();
    assert_eq!(last.made, 0, "drawn into the spare");
    assert!(last.damage <= 2 * 40 * 30, "only what changed was drawn: {}", last.damage);
    assert_eq!(rig.shown_at(300, 190), 0xff80_8080, "the rest came from the shown frame");
    assert_eq!(rig.shown_at(10, 110), 0xff00_c800);
    assert_eq!(rig.shown_at(10, 10), 0xff80_8080);
}

#[test]
fn a_third_buffer_goes_five_seconds_after_the_last_frame_that_needed_it() {
    let mut rig = Rig::new();
    rig.window.frame(based((320, 200)));
    rig.step(0);
    // Two frames in one refresh, while the screen shows the first.
    for _ in 0..2 {
        rig.window.frame(based((320, 200)));
        rig.window.work(MS, &mut *rig.presenter, &rig.renderer, &|_| {}).unwrap();
    }
    assert_eq!(rig.buffers(), 3);
    // One that finds a buffer free does not need it.
    rig.step(1_000 * MS);
    rig.window.frame(based((320, 200)));
    rig.step(5_000 * MS);
    assert_eq!(rig.buffers(), 3);
    rig.step(5_001 * MS);
    assert_eq!((rig.buffers(), rig.window.due(5_001 * MS)), (2, None), "it rests");
    rig.window.frame(based((320, 200)));
    rig.step(5_100 * MS);
    assert_eq!((rig.buffers(), rig.records().last().unwrap().made), (2, 0));
}

#[test]
fn a_resize_makes_no_buffer_after_its_first_configure_and_no_layer_until_it_ends() {
    let mut rig = Rig::new();
    rig.window.timed(FrameTiming { screen: Some((1920, 1080)), ..FrameTiming::default() });
    let card = |frame: &mut Frame| {
        let spec = spec((40, 30), filled(Color::rgb8(0, 0, 255), (40, 30)));
        frame.changes.push(Change::Set { layer: CARD, spec, changed: None });
    };
    let mut first = based((320, 200));
    card(&mut first);
    rig.window.frame(first);
    let mut now = 0;
    rig.step(now);
    assert_eq!(rig.records()[0].layers, 1);
    rig.state(WindowState { active: true, resizing: true, ..WindowState::default() }, now);
    let sizes = [(400, 300), (520, 360), (450, 320), (300, 180), (700, 500)];
    for (n, size) in sizes.into_iter().enumerate() {
        now += REFRESH;
        let mut frame = based(size);
        frame.configure = Some(10 + u32::try_from(n).unwrap());
        rig.window.frame(frame);
        rig.step(now);
        let record = *rig.records().last().unwrap();
        assert_eq!(record.layers, 0, "drawn straight into the buffer at {size:?}");
        if n > 0 {
            assert_eq!(record.made, 0, "cut from memory the window has at {size:?}");
        }
    }
    rig.state(WindowState { active: true, ..WindowState::default() }, now);
    now += REFRESH;
    let mut ending = based((640, 480));
    ending.configure = Some(20);
    rig.window.frame(ending);
    rig.step(now);
    assert_eq!(rig.records().last().unwrap().layers, 0, "the configure that ends it is drawn flat");
    while rig.window.due(now).is_some_and(|due| due <= now) {
        rig.step(now);
    }
    let mut after = Frame::new((640, 480), 1.0, (0, 0));
    after.changes.push(Change::Jump { layer: CARD, property: Property::X, value: 5.0 });
    rig.window.frame(after);
    now += REFRESH;
    rig.step(now);
    assert_eq!(rig.records().last().unwrap().layers, 1, "made between frames once it ended");
    assert_eq!(rig.screen.acknowledged(rig.id), [10, 11, 12, 13, 14, 20]);
}

#[test]
fn a_spring_and_a_coast_keep_every_frame_while_the_ui_thread_is_held_300_ms() {
    let mut screen = Headless::with_scale(1.0);
    let options =
        WindowOptions { size: Size { width: 96, height: 64 }, ..WindowOptions::default() };
    let id = screen.open(&options).unwrap();
    let reports = Arc::new(Mutex::new(Vec::new()));
    let thread = {
        let reports = Arc::clone(&reports);
        let tell =
            move |report| reports.lock().unwrap_or_else(PoisonError::into_inner).push(report);
        RenderThread::start(screen.presenter().unwrap(), Box::new(tell)).unwrap()
    };
    thread.note(Note::State(id, WindowState { active: true, ..WindowState::default() }, None));
    let timing =
        FrameTiming { refresh: Some(Duration::from_nanos(REFRESH)), ..FrameTiming::default() };
    thread.note(Note::Timing(id, timing));
    // Small, so that an unoptimized test build draws a frame well inside a refresh.
    let mut frame = based((96, 64));
    let length = 20_000;
    let content = filled(Color::rgb8(250, 250, 250), (48, 20_000));
    let list = Spec {
        scrolling: Some(Scrolling { length, recorded: 0..length }),
        ..spec((48, 48), content)
    };
    let follows = Constraint::Thumb { scroll: LIST, track: Track { start: 0.0, length: 48.0 } };
    let thumb =
        Spec { constraint: Some(follows), ..spec((4, 8), filled(Color::rgb8(0, 0, 0), (4, 8))) };
    let card = spec((8, 8), filled(Color::rgb8(0, 0, 255), (8, 8)));
    let spring = Motion::spring(1.2, 0.9);
    let coast = Motion::Coast(Coast::new(0.6));
    frame.changes.extend([
        Change::Set { layer: LIST, spec: list, changed: None },
        Change::Set { layer: THUMB, spec: thumb, changed: None },
        Change::Jump { layer: THUMB, property: Property::X, value: 50.0 },
        Change::Set { layer: CARD, spec: card, changed: None },
        Change::Animate {
            layer: CARD,
            property: Property::Y,
            motion: spring,
            target: 50.0,
            velocity: None,
            delay: 0,
        },
        Change::Animate {
            layer: LIST,
            property: Property::Scroll,
            motion: coast,
            target: 0.0,
            velocity: Some(9_000.0),
            delay: 0,
        },
    ]);
    thread.put(id, frame);
    // The window server refreshes at 60 Hz while the UI thread sends nothing for 300 ms.
    let waker = thread.waker();
    let start = sysapi::time::monotonic_ns();
    let mut refreshes = 0;
    while sysapi::time::monotonic_ns() < start + 300 * MS {
        std::thread::sleep(Duration::from_nanos(REFRESH));
        screen.tick(Duration::from_nanos(sysapi::time::monotonic_ns()));
        waker.wake();
        refreshes += 1;
    }
    let records = thread.timeline(id);
    let shown = records.iter().filter(|record| record.presented.is_some()).count();
    // Every refresh gets its frame in the stepped test above. Here the render
    // thread runs on a real clock beside other tests, where an unoptimized
    // frame can take longer than a refresh to draw, so how many refreshes get
    // a frame depends on the machine's load. What must hold is that the
    // render thread starts each next frame within a few refreshes of
    // committing the last, all of them drawn without the UI thread.
    assert!(
        records.windows(2).all(|pair| pair[1].render < pair[0].commit + 3 * REFRESH),
        "a refresh with no frame begun: {records:?}"
    );
    assert!(shown * 3 >= refreshes, "a frame at {shown} of {refreshes} refreshes: {records:?}");
    assert!(
        records.iter().skip(1).all(|record| record.build.is_none()),
        "drawn by the render thread alone"
    );
    thread.note(Note::ShowCanceled(id));
    thread.note(Note::Closed(id));
    let closed = (0..1_000).any(|_| {
        std::thread::sleep(Duration::from_millis(1));
        thread.timeline(id).is_empty()
    });
    assert!(closed, "a closed window's frames are forgotten");
    drop(thread);
    let reports = reports.lock().unwrap();
    assert!(
        !reports.iter().any(|report| matches!(report, Report::Failed(..) | Report::Gone)),
        "{reports:?}"
    );
}

/// A card of `color` at `x`, made in the first frame.
fn card_at(frame: &mut Frame, layer: LayerId, color: Color, x: f64) {
    frame.changes.push(Change::Set {
        layer,
        spec: spec((32, 32), filled(color, (32, 32))),
        changed: None,
    });
    frame.changes.push(Change::Jump { layer, property: Property::X, value: x });
}

#[test]
fn a_buffer_two_frames_old_takes_changes_made_in_other_tiles_of_the_same_rows() {
    let mut rig = Rig::sized(800, 100);
    let mut frame = based((800, 100));
    card_at(&mut frame, CARD, Color::rgb8(255, 0, 0), 10.0);
    card_at(&mut frame, LIST, Color::rgb8(0, 255, 0), 700.0);
    rig.window.frame(frame);
    rig.step(0);
    // Two frames, each moving one card, far apart in the same rows: the
    // third draws into the buffer of the first.
    for (number, (layer, x)) in [(CARD, 50.0), (LIST, 600.0), (CARD, 90.0)].into_iter().enumerate()
    {
        let mut frame = Frame::new((800, 100), 1.0, (0, 0));
        frame.changes.push(Change::Jump { layer, property: Property::X, value: x });
        rig.window.frame(frame);
        rig.step((number as u64 + 1) * REFRESH);
    }
    assert_eq!(rig.shown_at(605, 5), 0xff00_ff00, "the green card where it moved");
    assert_eq!(rig.shown_at(705, 5), 0xff80_8080, "and not where it was");
    assert_eq!(rig.shown_at(95, 5), 0xffff_0000);
    assert_eq!(rig.shown_at(15, 5), 0xff80_8080);
}

#[test]
fn the_render_thread_s_own_frames_keep_the_ui_thread_s_scale() {
    let mut rig = Rig::new();
    let mut frame = Frame::new((320, 200), 2.0, (0, 0));
    frame.base = based((320, 200)).base;
    card_at(&mut frame, CARD, Color::rgb8(0, 0, 255), 0.0);
    frame.changes.push(Change::Animate {
        layer: CARD,
        property: Property::X,
        motion: Motion::Short,
        target: 100.0,
        velocity: None,
        delay: 0,
    });
    rig.window.frame(frame);
    let mut scales = Vec::new();
    for step in 0..6 {
        rig.step(step * REFRESH);
        scales.push(rig.screen.shown(rig.id).unwrap().scale);
    }
    assert!(rig.records().len() >= 5);
    assert!(scales.iter().all(|scale| *scale == Some(2.0)), "{scales:?}");
}

#[test]
fn a_window_hidden_again_after_a_show_gives_its_memory_back_again() {
    let mut rig = Rig::new();
    let mut frame = based((320, 200));
    card_at(&mut frame, CARD, Color::rgb8(0, 0, 255), 0.0);
    rig.window.frame(frame);
    rig.step(0);
    rig.window.frame(based((320, 200)));
    rig.step(REFRESH);
    let hidden = WindowState { suspended: true, ..WindowState::default() };
    let shown = WindowState { active: true, ..WindowState::default() };
    let mut now = 2 * REFRESH;
    for _ in 0..2 {
        rig.state(hidden, now);
        now += 31_000 * MS;
        rig.step(now);
        assert_eq!(rig.buffers(), 1, "trimmed");
        rig.state(shown, now);
        rig.window.frame(based((320, 200)));
        now += REFRESH;
        rig.step(now);
        assert_eq!(rig.shown_at(5, 5), 0xff00_00ff, "the show draws the card flat");
        rig.window.frame(based((320, 200)));
        now += REFRESH;
        rig.step(now);
        rig.window.frame(based((320, 200)));
        now += REFRESH;
        rig.step(now);
        assert!(rig.buffers() >= 2);
    }
}

#[test]
fn a_motion_that_changes_no_pixel_commits_nothing() {
    let mut rig = Rig::new();
    let mut frame = based((320, 200));
    card_at(&mut frame, CARD, Color::rgb8(0, 0, 255), 0.0);
    // Faded out, the card shows nowhere while it moves.
    frame.changes.push(Change::Jump { layer: CARD, property: Property::Opacity, value: 0.0 });
    frame.changes.push(Change::Animate {
        layer: CARD,
        property: Property::X,
        motion: Motion::Medium,
        target: 200.0,
        velocity: None,
        delay: 0,
    });
    rig.window.frame(frame);
    for step in 0..20 {
        rig.step(step * REFRESH);
    }
    assert_eq!(rig.records().len(), 1, "only the UI thread's frame");
    let arrived = vec![Arrived { layer: CARD, property: Property::X, value: 200.0 }];
    assert_eq!(rig.reports, [Report::Settled { window: rig.id, frame: 0, arrived }]);
}

#[test]
fn a_frame_the_window_cannot_take_fails_once_and_is_not_due_again() {
    let mut rig = Rig::new();
    let mut window = Window::new(WindowId(rig.id.0 + 9), Arc::clone(&rig.timelines));
    window.frame(based((320, 200)));
    let reports = Mutex::new(Vec::new());
    let tell = |report| reports.lock().unwrap_or_else(PoisonError::into_inner).push(report);
    assert!(window.work(0, &mut *rig.presenter, &rig.renderer, &tell).is_err());
    assert_eq!(window.due(0), None, "nothing is due until the next frame");
    rig.step(REFRESH);
}

/// What goes wrong in a presenter that is otherwise the one it holds.
enum Fault {
    /// The next commit fails.
    Commit,
    /// The next canvas cannot be had.
    Canvas,
    /// The next canvas panics.
    Panic,
    None,
}

/// A presenter where one thing goes wrong once.
struct Faulty {
    presenter: Box<dyn Presenter>,
    fault: Fault,
}

impl Presenter for Faulty {
    fn prepare(&mut self) -> Result<Interest, PlatformError> {
        self.presenter.prepare()
    }

    fn wait(&self) -> Wait<'_> {
        self.presenter.wait()
    }

    fn ready(&mut self, readable: bool, writable: bool) -> Result<(), PlatformError> {
        self.presenter.ready(readable, writable)
    }

    fn events(&mut self) -> Vec<Event> {
        self.presenter.events()
    }

    fn canvas(
        &mut self,
        window: WindowId,
        width: u32,
        height: u32,
    ) -> Result<Option<Canvas<'_>>, PlatformError> {
        match self.fault {
            Fault::Canvas => {
                self.fault = Fault::None;
                return Err(PlatformError::Io(std::io::ErrorKind::OutOfMemory.into()));
            }
            Fault::Panic => panic!("the canvas panics, as the test asks"),
            Fault::Commit | Fault::None => {}
        }
        self.presenter.canvas(window, width, height)
    }

    fn commit(&mut self, window: WindowId, commit: &Commit<'_>) -> Result<(), PlatformError> {
        if matches!(self.fault, Fault::Commit) {
            self.fault = Fault::None;
            return Err(PlatformError::Io(std::io::ErrorKind::StorageFull.into()));
        }
        self.presenter.commit(window, commit)
    }

    fn commit_color(
        &mut self,
        window: WindowId,
        argb: u32,
        size: (u32, u32),
        commit: &Commit<'_>,
    ) -> Result<bool, PlatformError> {
        self.presenter.commit_color(window, argb, size, commit)
    }

    fn configured(&mut self, window: WindowId, serial: u32) -> Result<(), PlatformError> {
        self.presenter.configured(window, serial)
    }

    fn spare(&mut self, window: WindowId) -> Result<Option<Canvas<'_>>, PlatformError> {
        self.presenter.spare(window)
    }

    fn caught_up(&mut self, window: WindowId) -> Result<(), PlatformError> {
        self.presenter.caught_up(window)
    }

    fn free_third(&mut self, window: WindowId) {
        self.presenter.free_third(window);
    }

    fn free_spare(&mut self, window: WindowId) {
        self.presenter.free_spare(window);
    }

    fn trim(&mut self, window: WindowId) {
        self.presenter.trim(window);
    }

    fn reserve(&mut self, window: WindowId, screen: Option<(u32, u32)>) {
        self.presenter.reserve(window, screen);
    }

    fn held(&self, window: WindowId) -> Held {
        self.presenter.held(window)
    }

    fn forget(&mut self, window: WindowId) {
        self.presenter.forget(window);
    }
}

#[test]
fn what_a_frame_that_failed_changed_shows_with_the_next_frame() {
    for fault in [Fault::Commit, Fault::Canvas] {
        let mut rig = Rig::new();
        rig.window.frame(based((320, 200)));
        rig.step(0);
        let mut frame = Frame::new((320, 200), 1.0, (0, 0));
        frame.configure = Some(7);
        card_at(&mut frame, CARD, Color::rgb8(255, 0, 0), 50.0);
        rig.window.frame(frame);
        let mut faulty = Faulty { presenter: rig.presenter, fault };
        let failed = rig.window.work(REFRESH, &mut faulty, &rig.renderer, &|_| {});
        assert!(failed.is_err());
        assert_eq!(rig.window.due(REFRESH), None, "nothing is due until the next frame");
        rig.presenter = faulty.presenter;
        rig.step(2 * REFRESH);
        assert_eq!(rig.shown_at(60, 10), 0xff80_8080, "the card has not shown");
        // The next frame changes nothing the failed one did not.
        rig.window.frame(Frame::new((320, 200), 1.0, (0, 0)));
        rig.step(3 * REFRESH);
        assert_eq!(rig.shown_at(60, 10), 0xffff_0000);
        assert_eq!(rig.screen.acknowledged(rig.id), [7]);
    }
}

#[test]
fn a_render_thread_that_panics_says_that_it_ended() {
    let mut screen = Headless::with_scale(1.0);
    let id = screen.open(&WindowOptions::default()).unwrap();
    let faulty = Faulty { presenter: screen.presenter().unwrap(), fault: Fault::Panic };
    let (sender, reports) = std::sync::mpsc::channel();
    let tell = move |report| drop(sender.send(report));
    let render = RenderThread::start(Box::new(faulty), Box::new(tell)).unwrap();
    render.note(Note::State(id, WindowState { active: true, ..WindowState::default() }, None));
    render.put(id, based((320, 200)));
    let report = reports.recv_timeout(Duration::from_secs(10)).expect("the thread says so");
    assert!(matches!(report, Report::Failed(None, _)), "{report:?}");
}

/// A list's rows striped every 20 rows, so a scroll shows as stripes that
/// move: dark from row 0 to 20, light from 20 to 40, and so on.
fn striped(size: (u16, u32)) -> Arc<Scene> {
    let mut scene = Scene::new(1.0);
    let all = Rect::new(Point::new(0.0, 0.0), Area::new(f64::from(size.0), f64::from(size.1)));
    let mut painter = Painter::new(&mut scene, all);
    for stripe in 0..size.1 / 20 {
        let gray = if stripe % 2 == 0 { 40 } else { 220 };
        let rect =
            Rect::new(Point::new(0.0, f64::from(stripe * 20)), Area::new(f64::from(size.0), 20.0));
        painter.fill(&rect, Color::rgb8(gray, gray, gray));
    }
    Arc::new(scene)
}

/// Where the thumb's top is down the window: the first row, from the top,
/// whose pixel at `x` is the thumb's black.
fn thumb_top(rig: &Rig, x: u32) -> Option<u32> {
    (0..200).find(|y| rig.shown_at(x, *y) == 0xff00_0000)
}

#[test]
fn a_list_s_pinned_header_and_thumb_follow_its_coast_while_the_ui_thread_sends_nothing() {
    use super::{Follower, Follows, Layering, ScrollLayer, Scrolled};

    let mut rig = Rig::new();
    let mut layering = Layering::default();
    let content = striped((300, 4_000));
    let header = Follower {
        scene: filled(Color::rgb8(255, 0, 0), (300, 20)),
        size: (300, 20),
        x: 0.0,
        follows: Follows::Pinned { start: 0.0, end: 4_000.0 },
    };
    let thumb = Follower {
        scene: filled(Color::rgb8(0, 0, 0), (10, 20)),
        size: (10, 20),
        x: 305.0,
        follows: Follows::Thumb(Track { start: 0.0, length: 200.0 }),
    };
    let list = |scroll: Scrolled| ScrollLayer {
        going: None,
        serial: 1,
        at: (0.0, 0.0),
        size: (300, 200),
        content: Arc::clone(&content),
        length: 4_000,
        recorded: 0..4_000,
        scroll,
        offset: 0.0,
        headers: vec![header.clone()],
        thumb: Some(thumb.clone()),
        marks: Vec::new(),
        index: None,
    };
    let mut frame = based((320, 200));
    frame.changes = layering.changes(vec![list(Scrolled::Kept)], Vec::new());
    rig.window.frame(frame);
    rig.step(0);
    assert_eq!(rig.shown_at(10, 5), 0xffff_0000, "the header holds the top");
    assert_eq!(thumb_top(&rig, 310), Some(0), "the thumb starts at the track's top");
    // The fingers lift at 3,000 px a second; the UI thread then sends no
    // frame while the coast runs.
    let coast = Motion::Coast(Coast::new(0.325));
    let released =
        Scrolled::Released { motion: coast, from: None, target: 975.0, velocity: 3_000.0 };
    let mut flick = Frame::new((320, 200), 1.0, (REFRESH, REFRESH));
    flick.changes = layering.changes(vec![list(released)], Vec::new());
    rig.window.frame(flick);
    let mut tops = Vec::new();
    let mut now = REFRESH;
    for _ in 0..12 {
        rig.step(now);
        assert_eq!(rig.shown_at(10, 5), 0xffff_0000, "the header stays pinned at {now}");
        tops.push(thumb_top(&rig, 310).expect("the thumb shows"));
        now += REFRESH;
    }
    assert!(tops.windows(2).all(|pair| pair[1] >= pair[0]), "the thumb runs down: {tops:?}");
    assert!(tops.last() > tops.first(), "the thumb moved with the coast: {tops:?}");
    let built = rig.records().iter().skip(2).filter(|record| record.build.is_some()).count();
    assert_eq!(built, 0, "the render thread drew the coast alone");
    // The rows under the header moved: a stripe's edge is no longer where
    // it was.
    let rows_moved = (25..200).any(|y| rig.shown_at(10, y) != striped_at(y));
    assert!(rows_moved, "the rows scrolled under the pinned header");
}

#[test]
fn a_stopped_coast_reports_where_the_screen_shows_it_and_the_frame_that_stopped_it() {
    let mut rig = Rig::new();
    let scrolling = Scrolling { length: 4_000, recorded: 0..4_000 };
    let list = Spec { scrolling: Some(scrolling), ..spec((300, 200), striped((300, 4_000))) };
    let mut frame = based((320, 200));
    frame.serial = 1;
    frame.changes.push(Change::Set { layer: LIST, spec: list, changed: None });
    frame.changes.push(Change::Animate {
        layer: LIST,
        property: Property::Scroll,
        motion: Motion::Coast(Coast::new(0.325)),
        target: 975.0,
        velocity: Some(3_000.0),
        delay: 0,
    });
    rig.window.frame(frame);
    for step in 0..4 {
        rig.step(step * REFRESH);
    }
    assert!(rig.reports.is_empty(), "the coast runs");
    let mut stop = Frame::new((320, 200), 1.0, (0, 0));
    stop.serial = 2;
    stop.changes.push(Change::Animate {
        layer: LIST,
        property: Property::Scroll,
        motion: Motion::Coast(Coast::new(1.0)),
        target: 0.0,
        velocity: Some(0.0),
        delay: 0,
    });
    rig.window.frame(stop);
    rig.step(4 * REFRESH);
    let [Report::Settled { window, frame: 2, arrived }] = rig.reports.as_slice() else {
        panic!("the stop arrives at once, after the second frame: {:?}", rig.reports);
    };
    assert_eq!(*window, rig.id);
    let [Arrived { layer: LIST, property: Property::Scroll, value }] = arrived.as_slice() else {
        panic!("the list's scroll arrived: {arrived:?}");
    };
    assert!(*value > 100.0 && *value < 975.0, "short of the coast's end: {value}");
    let row = value.round() as u32;
    assert!(
        (0..200).all(|y| rig.shown_at(10, y) == striped_at(y + row)),
        "the screen shows the rows from {row}"
    );
}

/// The color of row `y` of the striped rows at rest.
fn striped_at(y: u32) -> u32 {
    if (y / 20).is_multiple_of(2) { 0xff28_2828 } else { 0xffdc_dcdc }
}

/// A window's tree and its layers, built into frames as the UI thread
/// builds them for the rig's window, which is 100 by 100 pixels.
struct Ui {
    tree: crate::window_tree::WindowTree,
    layering: super::Layering,
}

impl Ui {
    /// A window that lifts elements moving at its top level, as a window on
    /// a screen does.
    fn new() -> Ui {
        let mut tree =
            crate::window_tree::WindowTree::new(crate::window_tree::env::Env::for_tests());
        tree.set_layered(true);
        tree.set_lifting(true);
        Ui { tree, layering: super::Layering::default() }
    }

    /// The frame the UI thread builds at `now`, after showing `view` if one.
    fn frame(&mut self, view: Option<&crate::Element<()>>, now: u64) -> Frame {
        self.tree.set_motion_time(now);
        if let Some(view) = view {
            self.tree.show(&view.node);
        }
        self.tree.layout(crate::layout::Size::new(100.0, 100.0));
        let scene = Arc::new(self.tree.paint());
        self.tree.take_damage();
        let mut frame = Frame::new((100, 100), 1.0, (now, now));
        frame.base = Some((scene, None));
        let (scrolls, elements) = (self.tree.take_scroll_layers(), self.tree.take_element_layers());
        frame.changes = self.layering.changes(scrolls, elements);
        frame.serial = self.layering.frame();
        frame
    }

    /// Hears the render thread's reports, as the UI thread does: an
    /// element whose layer arrived is painted flat again. Returns whether
    /// one did.
    fn hear(&mut self, reports: &[Report]) -> bool {
        let mut landed = false;
        for report in reports {
            let Report::Settled { frame, arrived, .. } = report else { continue };
            for arrived in arrived {
                let serial = self.layering.element_arrived(arrived.layer, arrived.property, *frame);
                if let Some(serial) = serial {
                    self.tree.element_arrived(serial);
                    landed = true;
                }
            }
        }
        landed
    }
}

/// A card 20 by 10 at the top left, moved `x` across with `Motion::Medium`.
fn moved_card(x: f64) -> crate::Element<()> {
    use crate::element::IntoElement;
    let card = crate::widget::probe::probe::<()>(20.0, 10.0).offset_x(x);
    crate::col![card.animate(crate::motion::Motion::Medium)]
}

/// A frame in which nothing but the hand moved, `by` from where it took what
/// it holds: it has no scene.
fn hand_frame(ui: &mut Ui, by: f64, now: u64) -> Frame {
    ui.tree.hold(crate::layout::Vector::new(by, 0.0));
    let moves = ui.tree.take_hand_moves().expect("nothing but the hand moved");
    let mut frame = Frame::new((100, 100), 1.0, (now, now));
    frame.changes = ui.layering.hold(&moves);
    frame.serial = ui.layering.frame();
    frame
}

/// A card at the top left under a neighbor that is drawn over it, in the
/// hand or not, and clipped to its place.
fn held_card(lifted: bool) -> crate::Element<()> {
    use crate::element::IntoElement;
    use crate::style::Outline;
    let card = crate::widget::probe::probe::<()>(20.0, 10.0).lifted(lifted);
    let below = crate::widget::probe::probe::<()>(100.0, 40.0);
    crate::col![crate::row![card].clip(Outline::Rect), below]
}

#[test]
fn a_held_element_follows_the_hand_with_no_scene_and_flies_home_from_there_at_its_speed() {
    let mut rig = Rig::sized(100, 100);
    let mut ui = Ui::new();
    rig.window.frame(ui.frame(Some(&held_card(false)), 0));
    rig.step(0);
    let color = rig.shown_at(10, 5);
    let left = |rig: &Rig| (0..100).find(|x| rig.shown_at(*x, 5) == color);
    ui.tree.hold(crate::layout::Vector::new(0.0, 0.0));
    rig.window.frame(ui.frame(Some(&held_card(true)), REFRESH));
    rig.step(REFRESH);
    assert_eq!(left(&rig), Some(0));
    for (nth, by) in [(2, 13.0), (3, 40.0)] {
        let frame = hand_frame(&mut ui, by, nth * REFRESH);
        assert_eq!((frame.base.is_none(), frame.changes.len()), (true, 1), "its X alone");
        rig.window.frame(frame);
        rig.step(nth * REFRESH);
        assert_eq!(left(&rig), Some(by as u32), "past the clip around it");
    }
    ui.tree.let_go(crate::layout::Vector::new(900.0, 0.0));
    let mut now = 4 * REFRESH;
    rig.window.frame(ui.frame(Some(&held_card(false)), now));
    let mut lefts = Vec::new();
    loop {
        rig.step(now);
        lefts.push(left(&rig).expect("the card shows"));
        ui.tree.set_motion_time(now);
        if ui.hear(&std::mem::take(&mut rig.reports)) {
            break;
        }
        now += REFRESH;
        assert!(now < 100 * REFRESH, "it never arrives: {lefts:?}");
    }
    assert!(lefts[1] > 40, "it goes on as the hand moved: {lefts:?}");
    assert_eq!(lefts.last(), Some(&0), "{lefts:?}");
    let back = ui.frame(None, now + REFRESH);
    assert!(back.changes.iter().any(|change| matches!(change, Change::Remove(_))), "flat again");
}

/// Where the card's left edge shows on the rig's screen.
fn card_left(rig: &Rig) -> Option<u32> {
    let ground = rig.shown_at(95, 95);
    (0..100).find(|x| rig.shown_at(*x, 5) != ground)
}

#[test]
fn an_element_s_layer_is_set_animated_settled_and_removed_with_no_frame_of_the_ui_thread_between() {
    let mut rig = Rig::sized(100, 100);
    let mut ui = Ui::new();
    rig.window.frame(ui.frame(Some(&moved_card(0.0)), 0));
    rig.step(0);
    assert_eq!(card_left(&rig), Some(0));
    let moved = ui.frame(Some(&moved_card(40.0)), REFRESH);
    assert!(moved.changes.iter().any(|change| matches!(change, Change::Set { .. })), "made");
    assert!(
        moved.changes.iter().any(|change| matches!(
            change,
            Change::Animate { property: Property::X, motion: Motion::Medium, .. }
        )),
        "{:?}",
        moved.changes
    );
    rig.window.frame(moved);
    let mut lefts = Vec::new();
    let mut now = REFRESH;
    let mut landed_at = None;
    for _ in 0..20 {
        rig.step(now);
        lefts.push(card_left(&rig).expect("the card shows"));
        ui.tree.set_motion_time(now);
        assert!(!ui.tree.moving() && !ui.tree.needs_paint(), "no frame of the UI thread's");
        let reports = std::mem::take(&mut rig.reports);
        if ui.hear(&reports) {
            landed_at = Some(now);
            break;
        }
        now += REFRESH;
    }
    let landed_at = landed_at.expect("the layer arrived");
    assert!(lefts.windows(2).all(|pair| pair[0] <= pair[1]), "it runs right: {lefts:?}");
    assert_eq!(lefts.last(), Some(&40), "{lefts:?}");
    assert!(ui.tree.needs_paint(), "the element is painted flat again");
    let back = ui.frame(None, landed_at + REFRESH);
    assert!(back.changes.iter().any(|change| matches!(change, Change::Remove(_))), "removed");
    rig.window.frame(back);
    rig.step(landed_at + REFRESH);
    assert_eq!(card_left(&rig), Some(40), "the same pixels, from the window's scene");
    assert_eq!(rig.records().last().map(|record| record.layers), Some(0), "no layer left");
}

#[test]
fn an_element_s_layer_retargeted_mid_flight_moves_on_from_what_the_screen_shows() {
    let mut rig = Rig::sized(100, 100);
    let mut ui = Ui::new();
    rig.window.frame(ui.frame(Some(&moved_card(0.0)), 0));
    rig.step(0);
    rig.window.frame(ui.frame(Some(&moved_card(60.0)), REFRESH));
    let mut lefts = Vec::new();
    let mut now = REFRESH;
    for _ in 0..4 {
        rig.step(now);
        lefts.push(card_left(&rig).expect("the card shows"));
        now += REFRESH;
    }
    let before = *lefts.last().unwrap();
    assert!(before > 0 && before < 60, "part-way: {lefts:?}");
    rig.window.frame(ui.frame(Some(&moved_card(0.0)), now));
    let mut back = Vec::new();
    for _ in 0..20 {
        rig.step(now);
        back.push(card_left(&rig).expect("the card shows"));
        now += REFRESH;
    }
    let most = lefts.windows(2).map(|pair| pair[1] - pair[0]).max().unwrap();
    let first = back[0];
    assert!(
        first.abs_diff(before) <= most,
        "no jump at the new target: {before} then {first}, at most {most} a frame"
    );
    assert!(back.windows(2).all(|pair| pair[0] >= pair[1]), "it runs back: {back:?}");
    assert_eq!(back.last(), Some(&0), "{back:?}");
}

#[test]
fn an_instant_change_handed_over_with_the_motion_it_ends_lands_the_element() {
    use crate::element::IntoElement;
    let mut rig = Rig::sized(100, 100);
    let mut ui = Ui::new();
    rig.window.frame(ui.frame(Some(&moved_card(0.0)), 0));
    rig.step(0);
    // The render thread takes the motion and the instant change that ends
    // it in one hand-over.
    rig.window.frame(ui.frame(Some(&moved_card(40.0)), REFRESH));
    let at_once = crate::widget::probe::probe::<()>(20.0, 10.0).offset_x(60.0);
    let at_once = crate::col![at_once.animate(crate::motion::Motion::None)];
    rig.window.frame(ui.frame(Some(&at_once), 2 * REFRESH));
    let mut now = 2 * REFRESH;
    let mut landed = false;
    for _ in 0..3 {
        rig.step(now);
        let reports = std::mem::take(&mut rig.reports);
        if ui.hear(&reports) {
            landed = true;
            break;
        }
        now += REFRESH;
    }
    assert!(landed, "the render thread told the instant change's arrival");
    rig.window.frame(ui.frame(None, now + REFRESH));
    rig.step(now + REFRESH);
    assert_eq!(card_left(&rig), Some(60), "painted flat where it rests");
    assert_eq!(rig.records().last().map(|record| record.layers), Some(0), "no layer left");
}
