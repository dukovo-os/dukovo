// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `game` mode: one whole DukUI app whose window is a game's, for the
//! `dukui-game-canvas` boot test, and what its loop says of what reaches it.
//!
//! The app (`org.dukovo.DukuiGame`, window title the same) opens full screen
//! with nothing but a game canvas in it, whose loop moves a square a step for
//! each 240th of a second while it plays. It holds the pointer while it
//! plays. Space plays on, and the way out of the hold is the person's. It
//! says on the standard output:
//!
//! - `game shown WIDTHxHEIGHT`: a frame was drawn in a view of another size
//!   than the last, in logical pixels;
//! - `game plays` and `game rests`: it plays, or is paused;
//! - `game held`, `game free` and `game refused`: what a frame said of the
//!   hold (`PointerLock`), at the first and when it changed;
//! - `game mouse REPORTS DX DY`, after the key S: how many moves the loop
//!   heard since it was last asked, and the sums of their raw counts;
//! - `game frames FRAMES LATE`, after the key S: how many frames it drew
//!   since then while it played, and how many of them came more than 25
//!   milliseconds after the one before, which is a refresh missed on a
//!   screen of 60 a second;
//! - `game began STEPS`: the app was started, and goes on from that step;
//! - `game left STEPS`: the loop's last word, at that step.
//!
//! The step is kept in the app's data, so a second start begins where the
//! first one left. The app reads no socket.

use std::time::Duration;

use dukui::gpu::*;
use dukui::prelude::*;

use crate::input::{Say, printing};

/// The app ID, which is also the window's title.
pub const ID: &str = "org.dukovo.DukuiGame";

/// A frame that comes later than this after the last one missed a refresh of
/// a screen of 60 a second.
const LATE: Duration = Duration::from_millis(25);

/// Runs the app until its window closes.
///
/// # Errors
///
/// Why the app could not start or go on.
pub fn run() -> Result<(), String> {
    app(printing).launch().map_err(|error| error.to_string())
}

fn app(say: impl Fn() -> Say + 'static) -> App {
    App::new(ID).stored::<Kept>().window(move || {
        let game = Game { kept: Shared::of_app(), playing: true, say: say() };
        (game.say)(&format!("game began {}", game.kept.get().steps));
        Window::new(game).kind(WindowKind::Game)
    })
}

/// How far the square came, kept from one start to the next.
#[derive(Stored, Clone, Default)]
#[stored(name = "game")]
struct Kept {
    steps: u64,
}

#[derive(Commands)]
#[commands(model = Kept, prefix = "game-kept")]
enum KeptCommand {
    #[command(internal)]
    Keep(u64),
}

impl Model for Kept {
    type Command = KeptCommand;

    fn run(&mut self, KeptCommand::Keep(steps): KeptCommand, _cx: &mut ModelCx<Kept>) {
        self.steps = steps;
    }
}

#[derive(Commands)]
#[commands(prefix = "game-window")]
enum GameCommand {
    /// The person plays on, or has their pointer back.
    #[command(internal)]
    SetPlaying(bool),
    /// The loop says a line.
    #[command(internal)]
    Said(String),
    /// The loop leaves at this step.
    #[command(internal)]
    Left(u64),
}

/// The window.
struct Game {
    kept: Shared<Kept>,
    playing: bool,
    say: Say,
}

impl Component for Game {
    type Command = GameCommand;

    fn view(&self) -> Element<GameCommand> {
        game_canvas::<Field>(Round { steps: self.kept.get().steps, playing: self.playing })
            .pointer_lock(self.playing, GameCommand::SetPlaying)
            .describe(Text::verbatim("A square that moves"))
            .initial_focus()
    }

    fn run(&mut self, command: GameCommand, cx: &mut Cx<Game>) {
        match command {
            GameCommand::SetPlaying(playing) => {
                self.playing = playing;
                (self.say)(if playing { "game plays" } else { "game rests" });
            }
            GameCommand::Said(line) => (self.say)(&line),
            GameCommand::Left(steps) => {
                (self.say)(&format!("game left {steps}"));
                cx.send(&self.kept, KeptCommand::Keep(steps));
            }
        }
    }
}

/// What the window gives the loop. Only the first step counts.
#[derive(Clone, PartialEq)]
struct Round {
    steps: u64,
    playing: bool,
}

/// What the loop heard and drew since it was last asked.
#[derive(Default)]
struct Tally {
    reports: u32,
    moved: Vector,
    frames: u32,
    late: u32,
}

/// The loop.
struct Field {
    playing: bool,
    clock: FixedStep,
    steps: u64,
    tally: Tally,
    /// The size of the view and the hold that were said.
    said: Option<(Size, PointerLock)>,
}

impl CanvasContent for Field {
    type Input = Round;
    type Command = GameCommand;

    fn new(round: &Round) -> Field {
        Field {
            playing: round.playing,
            clock: FixedStep::per_second(240),
            steps: round.steps,
            tally: Tally::default(),
            said: None,
        }
    }

    fn update(&mut self, round: &Round) -> Redraw {
        self.playing = round.playing;
        Redraw::Yes
    }

    fn render(&mut self, frame: &mut RenderFrame<GameCommand>, painter: &mut Painter) -> Next {
        self.tell(frame);
        for event in frame.input().events() {
            self.hear(event, frame);
        }
        if self.playing {
            self.tally.frames += 1;
            self.tally.late += u32::from(frame.since_last() > LATE);
            self.steps += self.clock.advance(frame).count() as u64;
        }
        self.draw(frame, painter);
        if self.playing { Next::Frame } else { Next::Idle }
    }
}

impl Field {
    /// Says the view's size and the hold when they are other than was said.
    fn tell(&mut self, frame: &mut RenderFrame<GameCommand>) {
        let (size, lock) = (frame.size(), frame.input().pointer_lock());
        let before = self.said.replace((size, lock));
        if before.is_none_or(|(before, _)| before != size) {
            let line = format!("game shown {}x{}", size.width, size.height);
            frame.send(GameCommand::Said(line));
        }
        if before.is_none_or(|(_, before)| before != lock) {
            let word = match lock {
                PointerLock::Held => "held",
                PointerLock::Refused => "refused",
                _ => "free",
            };
            frame.send(GameCommand::Said(format!("game {word}")));
        }
    }

    fn hear(&mut self, event: &InputEvent, frame: &mut RenderFrame<GameCommand>) {
        match event {
            InputEvent::Pointer(pointer) if pointer.phase() == PointerPhase::Move => {
                self.tally.reports += 1;
                self.tally.moved += pointer.raw_movement();
            }
            InputEvent::Key(key) if key.phase() == KeyPhase::Down => match key.code() {
                KeyCode::Space => frame.send(GameCommand::SetPlaying(true)),
                KeyCode::KeyS => {
                    let Tally { reports, moved, frames, late } = std::mem::take(&mut self.tally);
                    let line = format!("game mouse {reports} {} {}", moved.x, moved.y);
                    frame.send(GameCommand::Said(line));
                    frame.send(GameCommand::Said(format!("game frames {frames} {late}")));
                }
                _ => {}
            },
            InputEvent::Leaving => frame.send(GameCommand::Left(self.steps)),
            _ => {}
        }
    }

    /// The ground, and the square on its way from the left to the right.
    fn draw(&self, frame: &RenderFrame<GameCommand>, painter: &mut Painter) {
        let (theme, size) = (frame.theme(), frame.size());
        painter.backdrop(&theme, |painter| {
            painter.fill(&Rect::new(Point::default(), size), theme.color(Token::Background));
        });
        // Four seconds from side to side; a remainder is exact in an f64.
        let along = (self.steps % 960) as f64 / 960.0;
        let square = Rect::new(Point::new(along * size.width, 40.0), Size::new(60.0, 60.0));
        painter.part("square", |painter| painter.fill(&square, theme.color(Token::Accent)));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use dukui::testing::{Ending, TestApp};

    use super::*;

    type Lines = Rc<RefCell<Vec<String>>>;

    fn saying(lines: &Lines) -> App {
        let lines = Rc::clone(lines);
        app(move || {
            let lines = Rc::clone(&lines);
            Rc::new(move |line| lines.borrow_mut().push(line.to_owned()))
        })
    }

    /// The app after its first frames, and what it says.
    fn started() -> (TestApp, Lines) {
        let lines = Lines::default();
        let mut app = TestApp::new(saying(&lines));
        app.advance_frames(3);
        (app, lines)
    }

    fn said(lines: &Lines) -> Vec<String> {
        lines.borrow_mut().drain(..).collect()
    }

    #[test]
    fn each_report_of_the_mouse_is_counted_once_a_key_was_pressed() {
        let (mut app, lines) = started();
        let first = said(&lines);
        assert_eq!(first[0], "game began 0");
        assert!(first[1].starts_with("game shown "), "{first:?}");
        assert_eq!(first[2..], ["game free"]);
        app.press_code(KeyCode::KeyS);
        app.advance_frames(2);
        assert!(said(&lines).contains(&"game held".to_owned()));
        for _ in 0..500 {
            app.move_pointer_by(3.0, -2.0);
        }
        app.press_code(KeyCode::KeyS);
        app.advance_frames(1);
        let heard = said(&lines);
        assert_eq!(heard[0], "game mouse 500 1500 -1000", "{heard:?}");
        assert!(heard[1].starts_with("game frames "), "{heard:?}");
    }

    #[test]
    fn a_second_start_goes_on_from_the_step_the_first_left() {
        let (mut app, lines) = started();
        app.advance_frames(60);
        said(&lines);
        let mut app = app.restarted(Ending::Quit, saying(&lines));
        app.settle();
        let said = said(&lines);
        let steps = said[0].strip_prefix("game left ").expect("the loop's last word");
        assert!(steps.parse::<u64>().unwrap() >= 240, "{said:?}");
        assert_eq!(said[1], format!("game began {steps}"));
    }
}
