// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game under the bar of `dukovo preview`: held, gone back in, slowed and
//! begun again, as the render thread runs it.

use dukui_host::game::{Game, Plays};

use super::*;
use crate::game::bar::Bar;

/// The time of a frame.
const FRAME: Duration = Duration::from_nanos(REFRESH);

/// All that the bar's window was told, in its order.
type Heard = Arc<Mutex<Vec<Option<Box<Game>>>>>;

/// A window with a game at a bar, and what the bar's window is told.
struct Bench {
    rig: Rig,
    view: View,
    bar: Arc<Bar>,
    heard: Heard,
    /// The refreshes that went by.
    steps: u64,
}

/// A frame of the window, on gray, with each game's view in its place.
fn with_views(views: &[(&View, Rect)]) -> Frame {
    let mut scene = Scene::new(1.0);
    let all = Rect::new(Point::new(0.0, 0.0), Area::new(320.0, 200.0));
    let mut painter = Painter::new(&mut scene, all);
    painter.fill(&all, Color::rgb8(128, 128, 128));
    for (view, place) in views {
        painter.live(&view.live, *place);
    }
    let mut frame = Frame::new((320, 200), 1.0, (0, 0));
    frame.base = Some((Arc::new(scene), None));
    frame
}

impl Bench {
    /// One whose game moves a square by a pixel a refresh, and has drawn
    /// `frames` frames.
    fn new(frames: usize) -> Bench {
        let heard = Heard::default();
        let says = Arc::clone(&heard);
        let bar = Arc::new(Bar::new(move |game| says.lock().unwrap().push(game)));
        let mut rig = Rig::new();
        let window = Window::new(rig.id, Arc::clone(&rig.timelines)).with_clock(|| 0);
        rig.window = window.at_bar(Arc::clone(&bar));
        rig.state(WindowState { active: true, ..WindowState::default() }, 0);
        let view = View::new(true, None);
        rig.window.frame(view.frame());
        let mut bench = Bench { rig, view, bar, heard, steps: 0 };
        while bench.drawn() < frames {
            bench.step(1);
        }
        bench
    }

    fn step(&mut self, refreshes: u64) {
        for _ in 0..refreshes {
            self.rig.step(self.steps * REFRESH);
            self.steps += 1;
        }
    }

    /// How many frames the loop drew.
    fn drawn(&self) -> usize {
        self.view.given().len()
    }

    /// The bar's window tells `plays`, and three refreshes go by.
    fn does(&mut self, plays: Plays) -> Game {
        self.bar.tell(plays);
        self.step(3);
        self.game().expect("there is a game")
    }

    /// What was said of the game last.
    fn game(&self) -> Option<Game> {
        self.heard.lock().unwrap().last().cloned().flatten().map(|game| *game)
    }

    /// How far to the right in the view the square is that shows.
    fn square(&self) -> u32 {
        (20..220).find(|x| self.rig.shown_at(*x, 12) == RED).expect("it shows") - 20
    }
}

#[test]
fn a_game_that_is_held_stands_until_it_is_asked_for_a_frame_or_goes_on() {
    let mut bench = Bench::new(10);
    assert!(bench.game().unwrap().plays);
    let held = bench.does(Plays::On(false));
    let (drawn, square) = (bench.drawn(), bench.square());
    assert_eq!((held.plays, held.frame, held.last), (false, drawn as u64, drawn as u64));
    assert_eq!(square as usize, drawn - 1);
    bench.step(100);
    assert_eq!((bench.drawn(), bench.square()), (drawn, square));
    assert!(bench.rig.window.due(bench.steps * REFRESH).is_none(), "it costs nothing");
    // A frame further, whose time is a frame's however long it stood.
    let next = bench.does(Plays::Next);
    assert_eq!((next.plays, next.frame, bench.square()), (false, held.frame + 1, square + 1));
    // What the person does while it is held comes with the next frame.
    bench.view.press();
    bench.step(5);
    assert_eq!(bench.view.sent(), []);
    bench.does(Plays::On(true));
    assert_eq!(bench.view.sent(), [Play::Pressed(1)]);
    let given = bench.view.given();
    assert!(given.len() > drawn + 2);
    assert!(given.windows(2).all(|pair| pair[1].0 - pair[0].0 == REFRESH), "{given:?}");
    assert!(given.iter().all(|given| given.1 == FRAME), "{given:?}");
}

#[test]
fn going_back_shows_what_was_drawn_and_runs_nothing_until_the_last_frame_shows_again() {
    let mut bench = Bench::new(30);
    bench.does(Plays::On(false));
    let (drawn, square) = (bench.drawn(), bench.square());
    let last = drawn as u64;
    assert_eq!((bench.does(Plays::Before).frame, bench.square()), (last - 1, square - 1));
    assert_eq!((bench.does(Plays::At(8)).frame, bench.square()), (8, 7));
    let before = bench.does(Plays::At(0));
    assert_eq!((before.frame, before.first, before.last, bench.square()), (1, 1, last, 0));
    let next = bench.does(Plays::Next);
    assert_eq!((next.plays, next.frame, bench.square()), (false, 2, 1));
    assert_eq!(bench.drawn(), drawn);
    // It goes through what was, and on from there.
    bench.does(Plays::On(true));
    assert!((2..8).contains(&bench.square()), "at {}", bench.square());
    assert_eq!(bench.drawn(), drawn);
    bench.step(last + 10);
    let given = bench.view.given();
    assert!(given.len() > drawn, "it went on");
    assert!(given.windows(2).all(|pair| pair[1].0 - pair[0].0 == REFRESH), "{given:?}");
    assert_eq!(bench.square() as usize, given.len() - 1);
    assert_eq!(bench.game().unwrap().last, given.len() as u64);
}

#[test]
fn a_slow_game_has_the_same_steps_in_more_time() {
    let mut bench = Bench::new(5);
    let game = bench.does(Plays::Speed(25));
    assert_eq!((game.speed, game.plays), (25, true));
    let (from, square) = (bench.drawn(), bench.square());
    bench.step(40);
    let given = &bench.view.given()[from..];
    assert!(given.len() >= 39, "it draws at each refresh all the same");
    assert!(given.iter().all(|given| given.1 == FRAME / 4), "{given:?}");
    assert!((9..=11).contains(&(bench.square() - square)), "a quarter of the way");
    // The past goes at that speed too.
    bench.does(Plays::At(2));
    let shown = bench.square();
    bench.does(Plays::On(true));
    bench.step(17);
    let way = bench.square() - shown;
    assert!((3..=6).contains(&way), "it went {way}");
}

#[test]
fn a_game_begins_again_from_its_view_s_input_held_or_not() {
    let mut bench = Bench::new(20);
    bench.does(Plays::On(false));
    let again = bench.does(Plays::Again);
    assert_eq!((again.frame, again.first, again.last, again.plays), (1, 1, 1, false));
    assert_eq!(bench.square(), 0);
    bench.does(Plays::On(true));
    bench.does(Plays::Again);
    bench.step(2);
    assert!(bench.game().unwrap().plays && bench.square() < 6);
}

#[test]
fn the_window_hears_what_was_drawn_again_for_the_frame_that_shows() {
    let mut bench = Bench::new(12);
    let held = bench.does(Plays::On(false));
    assert_eq!((held.window, held.parts.len()), (bench.rig.id, 1));
    let part = held.parts[0];
    let square = bench.square() + 20;
    assert!(part.x < square && square + 10 <= part.x + part.width, "{part:?} at {square}");
    let area = f64::from(part.width * part.height);
    assert!((held.share - area / f64::from(320 * 200)).abs() < 1e-9);
    // Of a frame gone back to it is what that one drew, and not the way there.
    let back = bench.does(Plays::At(5));
    assert!(back.parts[0].x < part.x && back.parts[0].width == part.width, "{back:?}");
    // Its loop went, and there is no game.
    bench.rig.window.let_loops_go(true, &|_| {});
    assert_eq!(bench.game(), None);
}

#[test]
fn a_held_game_is_drawn_for_another_size_with_no_time_gone_by() {
    let mut bench = Bench::new(9);
    bench.does(Plays::At(4));
    let drawn = bench.drawn();
    let smaller = Rect::new(VIEW.origin, Area::new(150.0, 90.0));
    bench.rig.window.frame(with_views(&[(&bench.view, smaller)]));
    bench.step(5);
    let given = bench.view.given();
    assert_eq!(given.len(), drawn + 1);
    assert_eq!((given[drawn].0, given[drawn].1), (given[drawn - 1].0, Duration::ZERO));
    let game = bench.game().unwrap();
    assert_eq!((game.plays, game.frame, game.first), (false, game.last, game.last));
}

#[test]
fn the_bar_is_the_newest_game_s_and_the_one_before_goes_on() {
    let mut bench = Bench::new(9);
    bench.does(Plays::On(false));
    let drawn = bench.drawn();
    let newer = View::new(true, None);
    let below = Rect::new(Point::new(20.0, 120.0), Area::new(200.0, 70.0));
    bench.rig.window.frame(with_views(&[(&bench.view, VIEW), (&newer, below)]));
    bench.step(4);
    assert!(bench.drawn() > drawn, "nothing holds it any more");
    let game = bench.does(Plays::On(false));
    let drawn = newer.given().len();
    assert_eq!(game.last, drawn as u64);
    // The newer one goes, and the bar is for the one there is.
    newer.link.close();
    bench.step(4);
    assert_eq!(newer.given().len(), drawn);
    let game = bench.game().unwrap();
    assert!(game.plays && game.last < bench.drawn() as u64);
}
