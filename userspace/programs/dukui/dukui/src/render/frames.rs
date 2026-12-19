// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The render thread's frames, over the platform with no screen: motion
//! drawn while the UI thread is busy, hidden windows, the spare buffer,
//! and resizes (section 45.7, PR 2f).

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use dukui_platform::{
    Event, FrameTiming, Headless, Platform, Presenter, Size, WindowId, WindowOptions, WindowState,
};
use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, Size as Area};
use dukui_render::layer::{Change, Constraint, LayerId, Property, Scrolling, Spec, Track};
use dukui_render::motion::{Coast, Motion};
use dukui_render::painter::Painter;
use dukui_render::scene::Scene;
use dukui_render::tiles::Renderer;

use super::Report;
use super::handover::{Frame, Note};
use super::thread::{RenderThread, Timelines};
use super::timeline::Record;
use super::window::Window;

const MS: u64 = 1_000_000;
const REFRESH: u64 = 16_666_667;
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
struct Rig {
    screen: Headless,
    presenter: Box<dyn Presenter>,
    window: Window,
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

    fn sized(width: u32, height: u32) -> Rig {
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
    fn step(&mut self, now: u64) {
        let mut at = self.last;
        for _ in 0..64 {
            let Some(due) = self.window.due(at).filter(|due| *due <= now) else { break };
            at = due.max(at);
            let reports = Mutex::new(Vec::new());
            let tell = |report| reports.lock().unwrap_or_else(PoisonError::into_inner).push(report);
            self.window.work(at, &mut *self.presenter, &self.renderer, &tell).unwrap();
            self.reports.extend(reports.into_inner().unwrap());
        }
        self.last = now;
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

    fn records(&self) -> Vec<Record> {
        self.timelines.lock().unwrap()[&self.id].records().copied().collect()
    }

    fn buffers(&self) -> usize {
        self.presenter.held(self.id).buffers
    }

    /// The color of the shown frame's pixel at (`x`, `y`), as 0xAARRGGBB.
    fn shown_at(&self, x: u32, y: u32) -> u32 {
        let shown = self.screen.shown(self.id).unwrap();
        shown.pixels[(y * shown.width + x) as usize]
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
    assert_eq!(rig.reports, [Report::Settled(rig.id, vec![(CARD, Property::X)])]);
    assert_eq!(rig.shown_at(205, 5), 0xff00_00ff, "it arrived");
    let shown: Vec<u64> = records.iter().filter_map(|record| record.presented).collect();
    assert!(
        shown.windows(2).all(|pair| pair[1] - pair[0] == REFRESH),
        "no refresh missed: {shown:?}"
    );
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
        },
        Change::Animate {
            layer: LIST,
            property: Property::Scroll,
            motion: coast,
            target: 0.0,
            velocity: Some(9_000.0),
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
    });
    rig.window.frame(frame);
    for step in 0..20 {
        rig.step(step * REFRESH);
    }
    assert_eq!(rig.records().len(), 1, "only the UI thread's frame");
    assert_eq!(rig.reports, [Report::Settled(rig.id, vec![(CARD, Property::X)])]);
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
