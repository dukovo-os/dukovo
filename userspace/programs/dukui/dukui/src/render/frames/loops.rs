// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game's loop on the render thread: when it is given a frame, what of the
//! window that draws, and what the UI thread hears of it.

use std::time::Instant;

use dukui_platform::{KeyEvent, Look};
use dukui_render::live::LiveScene;

use super::*;
use crate::command::Route;
use crate::game::link::Link;
use crate::gpu::{CanvasContent, GameTheme, InputEvent, KeyCode, Next, Redraw, RenderFrame};
use crate::{Commands, FrameTime};

#[cfg(feature = "preview")]
mod held;

/// Where the view is in the window, and how large.
const VIEW: Rect = Rect::new(Point::new(20.0, 10.0), Area::new(200.0, 100.0));
const SQUARE: Area = Area::new(10.0, 10.0);
/// How far the square goes in a second: a pixel a refresh.
const SPEED: f64 = 60.0;

/// What a frame was given: when it shows, after how long, and the keys that
/// went down.
#[derive(Clone, Debug, PartialEq)]
struct Given(u64, Duration, usize);

/// What the frames were given, for the test to read.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<Given>>>);

impl PartialEq for Log {
    fn eq(&self, other: &Log) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Whether the square moves, and where the frames are written down.
#[derive(Clone, PartialEq)]
struct Round {
    goes: bool,
    log: Log,
}

#[derive(Commands)]
enum Play {
    #[command(internal)]
    Pressed(u32),
    #[command(internal)]
    Rested,
    /// Where the square was in the loop's last frame.
    #[command(internal)]
    Left { x: u32 },
}

struct Mover {
    x: f64,
    pressed: u32,
    round: Round,
}

impl CanvasContent for Mover {
    type Input = Round;
    type Command = Play;

    fn new(round: &Round) -> Mover {
        Mover { x: 0.0, pressed: 0, round: round.clone() }
    }

    fn update(&mut self, round: &Round) -> Redraw {
        let redraw = if round.goes == self.round.goes { Redraw::No } else { Redraw::Yes };
        self.round = round.clone();
        redraw
    }

    fn render(&mut self, frame: &mut RenderFrame<Play>, painter: &mut Painter<'_>) -> Next {
        let input = frame.input();
        for event in input.events() {
            if matches!(event, InputEvent::Key(_)) {
                self.pressed += 1;
                frame.send(Play::Pressed(self.pressed));
            }
            if *event == InputEvent::Leaving {
                assert_eq!(frame.since_last(), Duration::ZERO);
                frame.send(Play::Left { x: self.x.round() as u32 });
                return Next::Idle;
            }
        }
        let shows = (frame.shown_at() - FrameTime::at(0)).as_nanos();
        self.round.log.0.lock().unwrap().push(Given(
            u64::try_from(shows).unwrap(),
            frame.since_last(),
            input.keys_down().iter().count(),
        ));
        painter.fill(&Rect::new(Point::new(self.x, 0.0), SQUARE), Color::rgb8(255, 0, 0));
        if self.round.goes {
            self.x += SPEED * frame.since_last().as_secs_f64();
            return Next::Frame;
        }
        frame.send(Play::Rested);
        Next::Idle
    }
}

/// A view as its widget keeps it.
pub(super) struct View {
    link: Arc<Link>,
    live: LiveScene,
    round: Round,
}

impl View {
    pub(super) fn new(goes: bool, rate: Option<u32>) -> View {
        let round = Round { goes, log: Log::default() };
        let theme = GameTheme::for_tests(&Look::default());
        let link = Arc::new(Link::new::<Mover>(round.clone(), rate, Route::Own, theme.clone()));
        link.shown_by(7, theme);
        link.focus(true);
        let live = LiveScene::drawn_by(1.0, Arc::<Link>::clone(&link));
        View { link, live, round }
    }

    /// The window's frame with the view in it, on gray.
    fn frame(&self) -> Frame {
        let mut scene = Scene::new(1.0);
        let all = Rect::new(Point::new(0.0, 0.0), Area::new(320.0, 200.0));
        let mut painter = Painter::new(&mut scene, all);
        painter.fill(&all, Color::rgb8(128, 128, 128));
        self.paint(&mut painter);
        let mut frame = Frame::new((320, 200), 1.0, (0, 0));
        frame.base = Some((Arc::new(scene), None));
        frame
    }

    /// It, where it lies in the window.
    pub(super) fn paint(&self, painter: &mut Painter<'_>) {
        painter.live(&self.live, VIEW);
    }

    fn given(&self) -> Vec<Given> {
        self.round.log.0.lock().unwrap().clone()
    }

    fn go(&self, goes: bool) {
        self.link.give(Box::new(Round { goes, ..self.round.clone() }));
    }

    fn press(&self) {
        let key = KeyEvent {
            window: WindowId(1),
            key: dukui_platform::Key::Character("w".into()),
            code: KeyCode::KeyW.evdev(),
            text: None,
            latin: Some('w'),
            pressed: true,
            repeat: false,
            modifiers: dukui_platform::Modifiers::default(),
            time: Duration::ZERO,
        };
        let key = crate::widget::KeyEvent::new(&key, crate::widget::KeySet::default());
        self.link.hear(InputEvent::Key(key));
    }

    fn sent(&self) -> Vec<Play> {
        sent_by(&self.link)
    }
}

/// What the loop at the other end of `link` sent since this was last asked.
fn sent_by(link: &Link) -> Vec<Play> {
    let sent = link.take_sent().into_iter();
    sent.map(|act| act.command.as_any().downcast_ref::<Play>().unwrap().clone()).collect()
}

const RED: u32 = 0xffff_0000;
const GRAY: u32 = 0xff80_8080;

#[test]
fn a_loop_draws_at_each_refresh_with_no_frame_of_the_ui_thread_s() {
    let mut rig = Rig::new();
    let view = View::new(true, None);
    rig.window.frame(view.frame());
    for step in 0..12 {
        rig.step(step * REFRESH);
    }
    let given = view.given();
    assert!(given.len() >= 11, "{given:?}");
    let refresh = Duration::from_nanos(REFRESH);
    assert!(given.iter().all(|given| given.1 == refresh), "the first too: {given:?}");
    assert!(given.windows(2).all(|pair| pair[1].0 - pair[0].0 == REFRESH), "{given:?}");
    let records = rig.records();
    assert_eq!(records.iter().filter(|record| record.build.is_some()).count(), 1);
    // In its place in the window, and only what moves of it is drawn.
    let x = 20 + u32::try_from(given.len()).unwrap() - 2;
    assert_eq!((rig.shown_at(x - 1, 12), rig.shown_at(x + 5, 12)), (GRAY, RED));
    let damage = records.last().unwrap().damage;
    assert!((1..=400).contains(&damage), "the square where it was and is: {damage} pixels");
    // With what it was told, it has the frame after.
    assert_eq!(rig.reports, []);
    view.press();
    rig.step(12 * REFRESH);
    rig.step(13 * REFRESH);
    assert_eq!(rig.reports, [Report::Sent(rig.id, vec![7])]);
    assert_eq!(view.sent(), [Play::Pressed(1)]);
    assert_eq!(view.given().last().unwrap().2, 1, "it is held until it is let go");
}

#[test]
fn a_loop_that_rests_costs_nothing_until_it_is_told_something() {
    let mut rig = Rig::new();
    let view = View::new(false, None);
    rig.window.frame(view.frame());
    rig.step(0);
    rig.step(REFRESH);
    let frames = rig.records().len();
    assert_eq!(view.given().len(), 1);
    assert_eq!(view.sent(), [Play::Rested]);
    rig.step(600 * REFRESH);
    assert!(rig.window.due(600 * REFRESH).is_none(), "nothing to do");
    // Pressed twice between two frames: one frame for both, in order, and no
    // time has gone by while it rested.
    view.press();
    view.press();
    rig.step(601 * REFRESH);
    rig.step(602 * REFRESH);
    assert_eq!(view.given().len(), 2);
    assert_eq!(view.given()[1].1, Duration::from_nanos(REFRESH));
    assert_eq!(view.sent(), [Play::Pressed(1), Play::Pressed(2), Play::Rested]);
    assert!(rig.records().len() <= frames + 1, "it drew the same, so at most one frame");
    // A value that looks no different draws nothing; one that does, does.
    view.go(false);
    rig.step(603 * REFRESH);
    rig.step(604 * REFRESH);
    assert_eq!(view.given().len(), 2);
    view.go(true);
    rig.step(605 * REFRESH);
    rig.step(606 * REFRESH);
    assert!(view.given().len() > 2);
}

#[test]
fn a_loop_keeps_its_own_rate_and_not_the_one_the_window_s_motions_have() {
    let gaps = |rate: Option<u32>| {
        let mut rig = Rig::new();
        // As on battery.
        rig.window.set_rate(Some(30));
        let view = View::new(true, rate);
        rig.window.frame(view.frame());
        for step in 0..24 {
            rig.step(step * REFRESH);
        }
        let given = view.given();
        let gaps: Vec<u64> =
            given.windows(2).map(|pair| (pair[1].0 - pair[0].0) / REFRESH).collect();
        assert!(gaps.len() >= 5, "{gaps:?}");
        gaps
    };
    assert!(gaps(None).iter().all(|gap| *gap == 1));
    assert!(gaps(Some(60)).iter().all(|gap| *gap == 1));
    assert!(gaps(Some(30)).iter().all(|gap| *gap == 2));
    assert!(gaps(Some(20)).iter().all(|gap| *gap == 3));
}

#[test]
fn a_frame_of_the_ui_thread_s_between_two_of_a_slower_loop_s_holds_up_neither() {
    let mut rig = Rig::new();
    let view = View::new(true, Some(30));
    rig.window.frame(view.frame());
    for step in 0..24 {
        if step % 4 == 1 {
            rig.window.frame(view.frame());
        }
        rig.step(step * REFRESH);
    }
    let given = view.given();
    let gaps: Vec<u64> = given.windows(2).map(|pair| (pair[1].0 - pair[0].0) / REFRESH).collect();
    assert!(gaps.len() >= 10 && gaps.iter().all(|gap| *gap == 2), "{gaps:?}");
}

#[test]
fn a_frame_of_the_ui_thread_s_gives_a_loop_no_second_frame_for_one_refresh() {
    let mut rig = Rig::new();
    let view = View::new(true, None);
    for step in 0..12 {
        rig.window.frame(view.frame());
        rig.step(step * REFRESH);
        rig.window.frame(view.frame());
        rig.step(step * REFRESH + REFRESH / 2);
    }
    let given = view.given();
    assert!(given.windows(2).all(|pair| pair[1].0 > pair[0].0), "{given:?}");
    let all: Duration = given.iter().skip(1).map(|given| given.1).sum();
    let way = given.last().unwrap().0 - given[0].0;
    assert_eq!(all, Duration::from_nanos(way), "every moment is stepped once");
}

#[test]
fn a_loop_waits_while_its_window_is_hidden_and_goes_on_from_where_it_was() {
    let mut rig = Rig::new();
    let view = View::new(true, None);
    rig.window.frame(view.frame());
    for step in 0..4 {
        rig.step(step * REFRESH);
    }
    rig.state(WindowState { suspended: true, ..WindowState::default() }, 4 * REFRESH);
    let before = view.given().len();
    view.press();
    rig.step(400 * REFRESH);
    assert_eq!(view.given().len(), before);
    rig.state(WindowState { active: true, ..WindowState::default() }, 400 * REFRESH);
    rig.step(401 * REFRESH);
    rig.step(402 * REFRESH);
    let given = view.given();
    assert!(given.len() > before);
    assert_eq!(given[before].1, Duration::from_nanos(REFRESH), "one frame's time");
}

#[test]
fn a_loop_in_a_layer_draws_there_and_one_no_scene_shows_waits() {
    let mut rig = Rig::new();
    let view = View::new(true, None);
    let mut scene = Scene::new(1.0);
    let place = Rect::new(Point::new(0.0, 0.0), VIEW.size);
    Painter::new(&mut scene, place).live(&view.live, place);
    let mut frame = based((320, 200));
    let layer = spec((200, 100), Arc::new(scene));
    frame.changes.push(Change::Set { layer: CARD, spec: layer, changed: None });
    frame.changes.push(Change::Jump { layer: CARD, property: Property::X, value: 100.0 });
    rig.window.frame(frame);
    for step in 0..6 {
        rig.step(step * REFRESH);
    }
    let frames = view.given().len();
    assert!(frames >= 5);
    let x = 100 + u32::try_from(frames).unwrap() - 2;
    assert_eq!((rig.shown_at(x - 1, 5), rig.shown_at(x + 5, 5)), (GRAY, RED));
    let mut gone = Frame::new((320, 200), 1.0, (0, 0));
    gone.changes.push(Change::Remove(CARD));
    rig.window.frame(gone);
    for step in 6..12 {
        rig.step(step * REFRESH);
    }
    assert!(view.given().len() <= frames + 1);
    assert_eq!(rig.shown_at(x + 5, 5), GRAY);
    assert!(rig.window.due(12 * REFRESH).is_none(), "nothing moves");
}

#[test]
fn a_loop_goes_with_its_view() {
    let mut rig = Rig::new();
    let view = View::new(true, None);
    let log = Arc::downgrade(&view.round.log.0);
    rig.window.frame(view.frame());
    rig.step(0);
    rig.step(REFRESH);
    // The widget is dropped, and the window's next frame is without it.
    let link = Arc::clone(&view.link);
    link.close();
    drop(view);
    rig.window.frame(based((320, 200)));
    rig.step(2 * REFRESH);
    rig.step(3 * REFRESH);
    assert!(rig.window.due(3 * REFRESH).is_none());
    assert_eq!(sent_by(&link), [Play::Left { x: 2 }]);
    drop(link);
    assert!(log.upgrade().is_none(), "nothing of the loop is left");
    assert_eq!(rig.reports, [Report::Sent(rig.id, vec![7])]);
}

/// A view that another's loop has go in its last frame.
#[derive(Clone)]
struct Other(Arc<Link>);

impl PartialEq for Other {
    fn eq(&self, other: &Other) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// The loop that has it go.
struct Closer(Other);

impl CanvasContent for Closer {
    type Input = Other;
    type Command = Play;

    fn new(other: &Other) -> Closer {
        Closer(other.clone())
    }

    fn update(&mut self, _: &Other) -> Redraw {
        Redraw::No
    }

    fn render(&mut self, frame: &mut RenderFrame<Play>, _: &mut Painter<'_>) -> Next {
        if frame.input().events().contains(&InputEvent::Leaving) {
            self.0.0.close();
        }
        Next::Idle
    }
}

#[test]
fn a_view_that_goes_while_others_leave_has_its_last_frame_too() {
    let mut rig = Rig::new();
    let first = View::new(true, None);
    let theme = GameTheme::for_tests(&Look::default());
    let other = Other(Arc::clone(&first.link));
    let second = Arc::new(Link::new::<Closer>(other, None, Route::Own, theme));
    let live = LiveScene::drawn_by(1.0, Arc::<Link>::clone(&second));
    let mut scene = Scene::new(1.0);
    let mut painter = Painter::new(&mut scene, VIEW);
    first.paint(&mut painter);
    painter.live(&live, VIEW);
    let mut frame = based((320, 200));
    frame.base = Some((Arc::new(scene), None));
    rig.window.frame(frame);
    rig.step(0);
    // The first is past its turn to leave when its view goes.
    assert!(second.ask_to_leave());
    rig.step(REFRESH);
    assert!(matches!(first.sent()[..], [Play::Left { .. }]));
    assert!(!first.link.runs());
}

#[test]
fn what_a_loop_sent_is_told_though_its_frame_failed() {
    let mut rig = Rig::new();
    let view = View::new(false, None);
    rig.window.frame(view.frame());
    let mut faulty = Faulty { presenter: rig.presenter, fault: Fault::Commit };
    let told = Mutex::new(Vec::new());
    let tell = |report| told.lock().unwrap().push(report);
    assert!(rig.window.work(0, &mut faulty, &rig.renderer, &tell).is_err());
    assert_eq!(view.sent(), [Play::Rested]);
    assert_eq!(told.into_inner().unwrap(), [Report::Sent(rig.id, vec![7])]);
}

#[test]
fn a_game_goes_on_a_second_after_a_frame_of_its_failed() {
    let mut rig = Rig::new();
    let view = View::new(true, None);
    rig.window.frame(view.frame());
    rig.step(0);
    let mut faulty = Faulty { presenter: rig.presenter, fault: Fault::Canvas };
    rig.window.heed(REFRESH);
    assert!(rig.window.work(REFRESH, &mut faulty, &rig.renderer, &|_| {}).is_err());
    rig.presenter = faulty.presenter;
    let before = view.given().len();
    rig.step(30 * REFRESH);
    assert_eq!(view.given().len(), before, "not at once, as memory may be short");
    rig.step(65 * REFRESH);
    rig.step(66 * REFRESH);
    assert!(view.given().len() > before);
}

#[test]
fn a_loop_asked_to_leave_draws_one_last_frame_and_goes_on_if_its_view_stays() {
    let mut rig = Rig::new();
    let view = View::new(true, None);
    assert!(!view.link.ask_to_leave(), "no loop was made yet");
    rig.window.frame(view.frame());
    rig.step(0);
    rig.step(REFRESH);
    assert!(view.link.ask_to_leave());
    assert!(!view.link.wait_for_it_to_leave(Instant::now()));
    rig.step(REFRESH);
    assert!(view.link.wait_for_it_to_leave(Instant::now()));
    assert_eq!(view.sent(), [Play::Left { x: 2 }]);
    assert!(!view.link.ask_to_leave(), "nothing changed since");
    // The person called the sign-out off.
    rig.step(2 * REFRESH);
    assert_eq!(view.given().len(), 3);
    assert!(view.link.ask_to_leave());
    rig.step(2 * REFRESH);
    assert_eq!(view.sent(), [Play::Left { x: 3 }]);
}

#[test]
fn a_hidden_window_s_loop_leaves_too_and_another_thread_makes_it_anew() {
    let mut rig = Rig::new();
    let view = View::new(true, None);
    rig.window.frame(view.frame());
    rig.step(0);
    rig.state(WindowState { suspended: true, ..WindowState::default() }, 0);
    assert!(view.link.ask_to_leave());
    rig.step(REFRESH);
    assert_eq!(view.sent(), [Play::Left { x: 1 }]);
    // The window server went, and the render thread with it.
    drop(rig);
    assert!(!view.link.runs());
    let mut again = Rig::new();
    again.window.frame(view.frame());
    again.step(0);
    assert!(view.link.runs());
    assert_eq!(view.given().len(), 2);
}

#[test]
fn a_loop_that_rests_wakes_the_render_thread_for_what_it_is_told() {
    let mut screen = Headless::with_scale(1.0);
    let options =
        WindowOptions { size: Size { width: 320, height: 200 }, ..WindowOptions::default() };
    let window = screen.open(&options).unwrap();
    let reports = Arc::new(Mutex::new(Vec::new()));
    let tell = {
        let reports = Arc::clone(&reports);
        Box::new(move |report| reports.lock().unwrap().push(report))
    };
    let thread = RenderThread::start(screen.presenter().unwrap(), tell).unwrap();
    let view = View::new(false, None);
    thread.put(window, view.frame());
    let wait_for = |count: usize| {
        let began = std::time::Instant::now();
        while view.given().len() < count {
            assert!(began.elapsed() < Duration::from_secs(5), "{:?}", view.given());
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    wait_for(1);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(view.given().len(), 1);
    view.press();
    wait_for(2);
    drop(thread);
    // The thread's end is the loop's too.
    let sent = [Play::Rested, Play::Pressed(1), Play::Rested, Play::Left { x: 0 }];
    assert_eq!(view.sent(), sent);
    let reports = reports.lock().unwrap();
    assert_eq!(*reports, [7; 3].map(|view| Report::Sent(window, vec![view])));
}
