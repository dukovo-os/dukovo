// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A paddle that the mouse moves, with the pointer held in the window.

use std::time::Duration;

use dukui::access::Role;
use dukui::gpu::*;
use dukui::prelude::*;
use dukui::testing::{TestApp, TestFrame};

struct Court {
    playing: bool,
}

#[derive(Commands)]
enum CourtCommand {
    #[command(internal)]
    SetPlaying(bool),
}

/// Where the paddle's middle is, across.
struct Paddle(f64);

impl CanvasContent for Paddle {
    type Input = ();
    type Command = CourtCommand;

    fn new((): &()) -> Paddle {
        Paddle(160.0)
    }

    fn update(&mut self, (): &()) -> Redraw {
        Redraw::No
    }

    fn render(&mut self, frame: &mut RenderFrame<CourtCommand>, painter: &mut Painter) -> Next {
        // ANCHOR: PointerLock
        let input = frame.input();
        for event in input.events() {
            let InputEvent::Pointer(pointer) = event else { continue };
            self.0 = match input.pointer_lock() {
                // The pointer stands still, and the mouse says how far it went.
                PointerLock::Held => self.0 + pointer.movement().x,
                _ => pointer.position().x,
            };
        }
        // ANCHOR_END: PointerLock
        let corner = Point::new(self.0 - 40.0, frame.size().height - 20.0);
        let paddle = Rect::new(corner, Size::new(80.0, 12.0));
        painter.fill(&paddle, frame.theme().color(Token::Accent));
        Next::Idle
    }
}

impl Component for Court {
    type Command = CourtCommand;

    fn view(&self) -> Element<CourtCommand> {
        game_canvas::<Paddle>(())
            // The person has the pointer back with Super, and the game pauses.
            .pointer_lock(self.playing, CourtCommand::SetPlaying)
            .describe(t!("court"))
            .initial_focus()
    }

    fn run(&mut self, command: CourtCommand, _cx: &mut Cx<Self>) {
        match command {
            CourtCommand::SetPlaying(playing) => self.playing = playing,
        }
    }
}

#[test]
fn the_paddle_goes_as_far_as_the_mouse_while_the_pointer_is_held() {
    let mut court = TestFrame::<Paddle>::new(&());
    court.set_pointer_lock(PointerLock::Held);
    let moved = InputEvent::pointer_moved_by(Vector::new(-30.0, 4.0));
    court.frame([moved], Duration::from_millis(16));
    assert_eq!(court.content().0, 130.0);
}

#[test]
fn the_paddle_goes_to_a_pointer_that_cannot_be_held() {
    let mut court = TestFrame::<Paddle>::new(&());
    court.set_pointer_lock(PointerLock::Refused);
    let moved = InputEvent::pointer_moved(Point::new(75.0, 40.0));
    court.frame([moved], Duration::from_millis(16));
    assert_eq!(court.content().0, 75.0);
}

#[test]
fn the_court_says_what_it_is() {
    let mut app = TestApp::showing(Court { playing: true });
    app.expect(Role::Image, "A paddle at the foot of a court");
}
