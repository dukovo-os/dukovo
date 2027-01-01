// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pointer held for a game: when the view gets it, what the loop hears
//! of the mouse then, and that the person can always take it back.

use dukui_platform::CursorShape as Shape;

use crate::access::Role;
use crate::gpu::*;
use crate::prelude::*;
use crate::system::Feature;
use crate::testing::{FrameReport, Modifiers, TestApp, TestFrame};
use crate::{Attributes, CursorShape};

#[derive(Clone, Debug, PartialEq)]
enum Play {
    SetPlaying(bool),
    Resume,
    Pause,
    /// What the loop heard: whether it has the pointer, and how far and where
    /// the mouse went.
    Heard(PointerLock, (f64, f64), Point),
    Fired,
}

impl Commands for Play {
    fn id(&self) -> &'static str {
        match self {
            Play::SetPlaying(_) => "play.set-playing",
            Play::Resume => "play.resume",
            Play::Pause => "play.pause",
            Play::Heard(..) => "play.heard",
            Play::Fired => "play.fired",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Play::Resume | Play::Pause => Attributes::new(),
            _ => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(self.id().trim_start_matches("play.")))
    }
}

/// A loop that says what it hears of the mouse.
struct Paddle;

impl CanvasContent for Paddle {
    type Input = ();
    type Command = Play;

    fn new((): &()) -> Paddle {
        Paddle
    }

    fn update(&mut self, (): &()) -> Redraw {
        Redraw::No
    }

    fn render(&mut self, frame: &mut RenderFrame<Play>, _: &mut Painter) -> Next {
        let input = frame.input();
        for event in input.events() {
            let InputEvent::Pointer(pointer) = event else { continue };
            match pointer.phase() {
                PointerPhase::Move => {
                    assert_eq!(pointer.coalesced().last().unwrap().movement(), pointer.movement());
                    let by = (pointer.movement().x, pointer.movement().y);
                    frame.send(Play::Heard(input.pointer_lock(), by, pointer.position()));
                }
                PointerPhase::Down => frame.send(Play::Fired),
                _ => {}
            }
        }
        Next::Idle
    }
}

/// A game that is played, or paused with a button to go on.
struct Court {
    playing: bool,
    /// Whether it stops when the person takes the pointer back.
    heeds: bool,
}

impl Component for Court {
    type Command = Play;

    fn view(&self) -> Element<Play> {
        let field = game_canvas::<Paddle>(())
            .pointer_lock(self.playing, Play::SetPlaying)
            .cursor(CursorShape::Crosshair)
            .describe(Text::verbatim("The court"))
            .initial_focus();
        if self.playing {
            col![button(Play::Pause), field]
        } else {
            col![button(Play::Resume), field]
        }
    }

    fn run(&mut self, command: Play, _: &mut Cx<Court>) {
        match command {
            Play::SetPlaying(playing) => {
                assert!(!playing, "only the person goes on");
                self.playing &= !self.heeds;
            }
            Play::Resume => self.playing = true,
            Play::Pause => self.playing = false,
            Play::Heard(..) | Play::Fired => {}
        }
    }
}

fn court(heeds: bool) -> TestApp {
    let window = move || Window::new(Court { playing: true, heeds });
    TestApp::new(App::new("org.example.court").window(window))
}

/// Whether the pointer is held, and what the app shows of whether it is
/// played.
fn is_held(app: &mut TestApp) -> bool {
    app.window(0).pointer_locked()
}

fn plays(app: &mut TestApp) -> bool {
    app.has(Role::Button, "pause")
}

/// The shape the pointer shows over the window.
fn shape(app: &mut TestApp) -> Shape {
    let engine = app.engine();
    engine.host.platform().cursor(engine.window()).unwrap()
}

#[test]
fn a_view_has_the_pointer_once_the_person_pressed_something() {
    let mut app = court(true);
    app.advance_frames(3);
    app.move_pointer_by(10.0, 0.0);
    assert!(!is_held(&mut app));
    let heard = app.frame_sends::<Play>();
    assert!(matches!(heard[..], [Play::Heard(PointerLock::Free, ..)]), "{heard:?}");
    assert_eq!(shape(&mut app), Shape::Crosshair);
    app.press_code(KeyCode::KeyA);
    assert!(is_held(&mut app));
    assert_eq!(shape(&mut app), Shape::Hidden);
    // The mouse is heard as motion, from wherever the pointer stood.
    app.move_pointer_by(30.0, -4.0);
    app.move_pointer_by(2_000.0, 0.0);
    let heard = app.frame_sends::<Play>();
    let [
        Play::Heard(PointerLock::Held, (30.0, -4.0), stood),
        Play::Heard(PointerLock::Held, (2_000.0, 0.0), stands),
    ] = heard[..]
    else {
        panic!("{heard:?}");
    };
    assert_eq!(stood, stands);
}

#[test]
fn a_press_is_the_game_s_wherever_the_pointer_was_when_it_was_held() {
    let mut app = court(true);
    app.click(Role::Button, "pause");
    assert!(!plays(&mut app));
    // The button that goes on takes the focus: the game plays once it has it.
    app.click(Role::Button, "resume");
    assert!(plays(&mut app) && !is_held(&mut app));
    app.press("Tab");
    assert!(is_held(&mut app));
    let place = app.engine().host.shown().pointer_place();
    app.pointer(
        dukui_platform::PointerKind::Button {
            button: dukui_platform::Button::Primary,
            pressed: true,
        },
        place,
        Modifiers::NONE,
    );
    app.settle();
    assert!(plays(&mut app), "the button under the hidden pointer was pressed");
    assert_eq!(app.frame_sends::<Play>().last(), Some(&Play::Fired));
}

#[test]
fn the_person_takes_the_pointer_back_and_the_game_pauses() {
    let mut app = court(true);
    app.move_pointer_by(1.0, 1.0);
    app.press_code(KeyCode::KeyA);
    assert!(is_held(&mut app));
    app.window(0).set_focused(false);
    assert!(!is_held(&mut app) && !plays(&mut app));
    assert_eq!(shape(&mut app), Shape::Crosshair);
    app.window(0).set_focused(true);
    assert!(!is_held(&mut app));
}

#[test]
fn an_app_that_does_not_heed_it_has_the_pointer_only_after_another_press() {
    let mut app = court(false);
    app.press_code(KeyCode::KeyA);
    app.window(0).set_focused(false);
    app.window(0).set_focused(true);
    app.advance_frames(10);
    assert!(plays(&mut app) && !is_held(&mut app));
    app.move_pointer_by(1.0, 1.0);
    assert!(!is_held(&mut app));
    app.press_code(KeyCode::KeyA);
    assert!(is_held(&mut app));
}

#[test]
fn a_game_that_pauses_lets_the_pointer_go_and_hears_nothing_of_it() {
    let mut app = court(true);
    app.press_code(KeyCode::KeyA);
    // As a game does on Escape or P.
    app.run(Play::Pause);
    assert!(!is_held(&mut app) && !plays(&mut app));
    app.run(Play::Resume);
    assert!(is_held(&mut app), "the person never left");
}

#[test]
fn a_game_is_told_where_the_pointer_can_not_be_held_and_goes_by_its_place() {
    let mut app = court(true);
    app.set_supports(Feature::PointerLock, false);
    app.press_code(KeyCode::KeyA);
    assert!(!is_held(&mut app) && plays(&mut app));
    app.move_pointer_by(1.0, 1.0);
    app.frame_sends::<Play>();
    app.move_pointer_by(5.0, 0.0);
    let heard = app.frame_sends::<Play>();
    assert!(matches!(heard[..], [Play::Heard(PointerLock::Refused, (5.0, 0.0), _)]), "{heard:?}");
    assert_ne!(shape(&mut app), Shape::Hidden);
}

#[test]
fn a_pointer_put_at_places_is_held_once_a_mouse_moves_it() {
    let mut app = court(true);
    app.settle();
    app.engine_mut().host.platform_mut().refuse_pointer_holds(true);
    app.press_code(KeyCode::KeyA);
    app.move_pointer_by(5.0, 0.0);
    let heard = app.frame_sends::<Play>();
    assert!(matches!(heard[..], [Play::Heard(PointerLock::Refused, ..)]), "{heard:?}");
}

#[test]
fn a_loop_by_itself_is_told_how_far_the_mouse_went() {
    let mut game = TestFrame::<Paddle>::new(&());
    let refresh = Duration::from_millis(16);
    let place = Point::new(8.0, 9.0);
    let sends = |report: FrameReport<Play>| report.sends().to_vec();
    let heard = sends(game.frame([InputEvent::pointer_moved(place)], refresh));
    assert_eq!(heard, [Play::Heard(PointerLock::Free, (0.0, 0.0), place)]);
    game.set_pointer_lock(PointerLock::Held);
    let by = Vector::new(-3.0, 2.0);
    let heard = sends(game.frame([InputEvent::pointer_moved_by(by)], refresh));
    assert!(matches!(heard[..], [Play::Heard(PointerLock::Held, (-3.0, 2.0), _)]), "{heard:?}");
}
