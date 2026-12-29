// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A loop driven by itself: its frames' times, the keys held through them,
//! and when each event happened.

use std::time::Duration;

use dukui_platform::{Key, Named};

use super::*;
use crate::gpu::*;
use crate::layout::{Point, Rect, Size};
use crate::render::Painter;
use crate::style::{Color, Scheme, Token};
use crate::widget::{PointerKind, PointerPhase};
use crate::{Commands, FrameTime, TextStyle};

#[derive(Commands)]
enum Told {
    #[command(internal)]
    Stepped { millis: u64, held: u64 },
    #[command(internal)]
    At { millis: u64 },
}

/// Tells of each frame and each event.
struct Teller {
    rests: bool,
}

impl CanvasContent for Teller {
    type Input = bool;
    type Command = Told;

    fn new(rests: &bool) -> Teller {
        Teller { rests: *rests }
    }

    fn update(&mut self, rests: &bool) -> Redraw {
        let was = std::mem::replace(&mut self.rests, *rests);
        if was == *rests { Redraw::No } else { Redraw::Yes }
    }

    fn render(&mut self, frame: &mut RenderFrame<Told>, _: &mut Painter<'_>) -> Next {
        let input = frame.input();
        for event in input.events() {
            if let Some(time) = event.time() {
                frame.send(Told::At { millis: millis(time - FrameTime::at(0)) });
            }
            if let InputEvent::Key(key) = event {
                assert_eq!(key.keys_down(), input.keys_down(), "one key a frame here");
            }
            if let InputEvent::Pointer(pointer) = event {
                assert_eq!(pointer.size(), frame.size(), "that of the view it is over");
            }
        }
        let held = input.keys_down().iter().count() as u64;
        frame.send(Told::Stepped { millis: millis(frame.since_last()), held });
        if self.rests { Next::Idle } else { Next::Frame }
    }
}

fn millis(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap()
}

#[test]
fn a_key_is_held_from_the_frame_it_went_down_in_to_the_one_it_came_up_in() {
    let mut game = TestFrame::<Teller>::new(&false);
    let step = Duration::from_millis(10);
    let frame = game.frame([InputEvent::key_down(KeyCode::KeyW)], step);
    assert_eq!(frame.sends(), [Told::At { millis: 0 }, Told::Stepped { millis: 10, held: 1 }]);
    assert_eq!(frame.next(), Next::Frame);
    let frames = game.frames(10, []);
    assert_eq!(frames.sends(), [const { Told::Stepped { millis: 16, held: 1 } }; 10]);
    let frame = game.frame([InputEvent::key_up(KeyCode::KeyW)], step);
    assert_eq!(frame.sends().last(), Some(&Told::Stepped { millis: 10, held: 0 }));
}

/// Draws a square that goes a pixel to the right in each frame, until it is
/// told to stand.
struct Square {
    stands: bool,
    right: f64,
}

impl CanvasContent for Square {
    type Input = bool;
    type Command = Told;

    fn new(stands: &bool) -> Square {
        Square { stands: *stands, right: 0.0 }
    }

    fn update(&mut self, stands: &bool) -> Redraw {
        self.stands = *stands;
        Redraw::Yes
    }

    fn render(&mut self, frame: &mut RenderFrame<Told>, painter: &mut Painter<'_>) -> Next {
        self.right += if self.stands { 0.0 } else { 1.0 };
        frame.send(Told::At { millis: millis(frame.late_for()) });
        let square = Rect::new(Point::new(self.right, 8.0), Size::new(20.0, 20.0));
        painter.fill(&square, Color::hex("#F2C14E"));
        if self.stands { Next::Idle } else { Next::Frame }
    }
}

#[test]
fn a_frame_costs_what_is_drawn_again_and_the_first_all_of_it() {
    let mut game = TestFrame::<Square>::new(&false);
    let report = game.frames(2, []);
    assert!(report.costs().is_empty(), "nothing was measured");
    game.resize(Size::new(200.0, 100.0));
    game.measure();
    let report = game.frames(9, []);
    let costs = report.costs();
    assert_eq!(costs.len(), 9);
    assert!((costs[0].redrawn() - 1.0).abs() < 1.0e-9, "{costs:?}");
    // The square's 400 pixels and those around it, of 20,000.
    assert!(costs[1..].iter().all(|cost| (0.02..0.06).contains(&cost.redrawn())), "{costs:?}");
    assert!(costs.iter().all(|cost| cost.window_time() > Duration::ZERO), "{costs:?}");
    game.update(&true);
    let costs: FrameCosts = game.frames(3, []).costs().iter().copied().collect();
    assert_eq!(costs.redrawn(1.0), 0.0, "it stands: {costs}");
    game.resize(Size::new(100.0, 100.0));
    let costs: FrameCosts = game.frames(1, []).costs().iter().copied().collect();
    assert!((costs.redrawn(0.0) - 1.0).abs() < 1.0e-9, "another size: {costs}");
}

#[test]
fn a_frame_is_drawn_and_measured_at_the_scale_a_test_says() {
    let mut game = TestFrame::<Square>::new(&true);
    game.resize(Size::new(40.0, 32.0));
    game.measure();
    assert_eq!(game.frames(2, []).costs()[1].redrawn(), 0.0, "it stands");
    game.set_scale(1.25);
    let report = game.frames(1, []);
    assert_eq!(report.costs()[0].redrawn(), 1.0, "all of it at another scale");
    report.snapshot("game-frame-scaled");
}

#[test]
fn the_costs_of_many_frames_are_asked_for_by_the_share_that_stays_within() {
    let costs = (1..=200).map(|number| FrameCost::of_a_test(number, f64::from(number) / 200.0));
    let costs: FrameCosts = costs.collect();
    assert_eq!(
        [0.0, 0.5, 0.99, 1.0].map(|share| costs.time(share).as_millis()),
        [1, 100, 198, 200]
    );
    assert_eq!(costs.redrawn(0.99), 0.99);
    assert_eq!(FrameCosts::default().time(1.0), Duration::ZERO);
}

#[test]
fn a_test_says_for_how_long_the_frames_came_late() {
    let mut game = TestFrame::<Square>::new(&false);
    assert_eq!(game.frame([], Duration::from_secs(4)).sends(), [Told::At { millis: 0 }]);
    game.set_late_for(Duration::from_secs(3));
    assert_eq!(game.frames(1, []).sends(), [Told::At { millis: 3000 }]);
}

#[test]
fn an_event_happens_at_its_time_between_two_frames() {
    let mut game = TestFrame::<Teller>::new(&true);
    let step = Duration::from_millis(20);
    let at = |millis| Duration::from_millis(millis);
    assert_eq!(game.frame([], at(100)).next(), Next::Idle);
    let place = Point::new(4.0, 5.0);
    let events = [
        InputEvent::pointer_down(place),
        InputEvent::pointer_moved(place).after(at(7)),
        InputEvent::pointer_up(place).after(at(90)),
        InputEvent::FocusLost,
    ];
    let frame = game.frame(events, step);
    let told: Vec<&Told> = frame.sends().iter().collect();
    let times = [100, 107, 120].map(|millis| Told::At { millis });
    assert_eq!(told[..3], times.iter().collect::<Vec<_>>(), "none after its frame");
}

#[test]
fn an_event_of_the_mouse_is_made_one_of_a_finger() {
    let place = Point::new(4.0, 5.0);
    let finger = |number, event: InputEvent| match event.by_finger(number) {
        InputEvent::Pointer(pointer) => pointer,
        other => panic!("{other:?} is of no pointer"),
    };
    let first = finger(1, InputEvent::pointer_down(place));
    assert_eq!((first.kind(), first.phase()), (PointerKind::Touch, PointerPhase::Down));
    assert_eq!((first.position(), first.button()), (place, None));
    let lifted = finger(1, InputEvent::pointer_up(place).after(Duration::from_millis(7)));
    assert_eq!(lifted.pointer(), first.pointer(), "one finger from its touch to its lift");
    assert_eq!(lifted.time(), 7_000, "in microseconds");
    assert_ne!(finger(2, InputEvent::pointer_down(place)).pointer(), first.pointer());
    let key = InputEvent::key_down(KeyCode::Space);
    assert_eq!(key.clone().by_finger(1), key);
}

#[test]
fn a_loop_is_given_another_value_and_another_size() {
    let mut game = TestFrame::<Teller>::new(&true);
    assert_eq!(game.update(&true), Redraw::No);
    assert_eq!(game.update(&false), Redraw::Yes);
    assert!(!game.content().rests);
    game.resize(Size::new(100.0, 50.0));
    assert_eq!(game.frames(2, []).next(), Next::Frame);
}

#[test]
fn a_key_by_its_place_means_what_the_layout_has_there() {
    let key = |code, layout| key_at(code, layout).key;
    assert_eq!(key(KeyCode::KeyW, KeyboardLayout::Us), Key::Character("w".into()));
    assert_eq!(key(KeyCode::KeyW, KeyboardLayout::French), Key::Character("z".into()));
    assert_eq!(key(KeyCode::Digit1, KeyboardLayout::French), Key::Character("1".into()));
    assert_eq!(key(KeyCode::ArrowLeft, KeyboardLayout::Us), Key::Named(Named::Left));
    assert_eq!(key(KeyCode::F12, KeyboardLayout::Us), Key::Named(Named::F(12)));
}

/// Draws a score at the end of its view, in the theme's color.
struct Score;

impl CanvasContent for Score {
    type Input = ();
    type Command = Told;

    fn new((): &()) -> Score {
        Score
    }

    fn update(&mut self, (): &()) -> Redraw {
        Redraw::No
    }

    fn render(&mut self, frame: &mut RenderFrame<Told>, painter: &mut Painter<'_>) -> Next {
        let score = frame.layout_text("1,250", &TextStyle::heading(), None);
        let at = Point::new(frame.size().width - score.width() - 8.0, 8.0);
        frame.draw_text(painter, &score, at, frame.theme().color(Token::Text));
        Next::Idle
    }
}

#[test]
fn a_loop_writes_in_the_app_s_fonts_and_the_theme_s_colors() {
    let mut game = TestFrame::<Score>::new(&());
    game.resize(Size::new(120.0, 40.0));
    game.frames(1, []).snapshot("game-score-dark");
    game.set_scheme(Scheme::Light);
    game.frames(1, []).snapshot("game-score-light");
}
