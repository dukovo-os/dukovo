// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game's loop, by a firefly that the arrow keys steer over a meadow.

use std::time::Duration;

use dukui::access::Role;
use dukui::gpu::*;
use dukui::prelude::*;
use dukui::testing::{FrameCost, FrameReport, TestApp, TestFrame};
use dukui::{FirstClick, WindowKind};

struct MeadowWindow {
    playing: bool,
}

#[derive(Commands)]
enum MeadowCommand {
    /// Pauses the game, and goes on with it.
    #[command(shortcut = "P")]
    SetPlaying(bool),
}

// ANCHOR: CanvasContent
/// The loop: it has the firefly, moves it by the keys and draws it.
struct Meadow {
    playing: bool,
    /// How far along it is, in logical pixels.
    x: i32,
    steps: FixedStep,
    firefly: Option<Sprite>,
}

impl CanvasContent for Meadow {
    /// What the window tells the loop: whether the game is played.
    type Input = bool;
    type Command = MeadowCommand;

    fn new(playing: &bool) -> Meadow {
        Meadow { playing: *playing, x: 60, steps: FixedStep::per_second(60), firefly: None }
    }

    fn update(&mut self, playing: &bool) -> Redraw {
        self.playing = *playing;
        Redraw::Yes
    }

    fn render(&mut self, frame: &mut RenderFrame<MeadowCommand>, painter: &mut Painter) -> Next {
        if !self.playing {
            // The time that passes now is not the game's.
            self.steps.reset();
            self.draw(frame, painter);
            return Next::Idle;
        }
        self.fly(frame);
        self.draw(frame, painter);
        Next::Frame
    }
}
// ANCHOR_END: CanvasContent

impl Meadow {
    // ANCHOR: RenderFrame
    fn fly(&mut self, frame: &mut RenderFrame<MeadowCommand>) {
        // ANCHOR: FixedStep
        let steps: Steps = self.steps.advance(frame);
        for step in steps {
            self.step(&step);
        }
        // ANCHOR_END: FixedStep
        // ANCHOR: FrameInput
        let input: FrameInput = frame.input();
        // ANCHOR: InputEvent
        // The person turned to something else.
        if input.events().contains(&InputEvent::FocusLost) {
            frame.send(MeadowCommand::SetPlaying(false));
        }
        // ANCHOR_END: InputEvent
        // ANCHOR_END: FrameInput
    }
    // ANCHOR_END: RenderFrame

    // ANCHOR: gpu-Step
    /// A sixtieth of a second of the game, on every display.
    fn step(&mut self, step: &Step) {
        let keys = step.keys_down();
        let right = i32::from(keys.contains(KeyCode::ArrowRight));
        let left = i32::from(keys.contains(KeyCode::ArrowLeft));
        self.x = (self.x + 4 * (right - left)).clamp(20, 300);
    }
    // ANCHOR_END: gpu-Step

    fn draw(&mut self, frame: &RenderFrame<MeadowCommand>, painter: &mut Painter) {
        // ANCHOR: GameTheme
        let theme: GameTheme = frame.theme();
        let grass = Rect::new(Point::new(0.0, 0.0), frame.size());
        // It is drawn once for a size and a theme, and then only shown.
        painter.backdrop(&theme, |painter| painter.fill(&grass, theme.color(Token::Page)));
        // ANCHOR_END: GameTheme
        // ANCHOR: Sprite
        let scale = frame.scale();
        self.firefly.take_if(|drawn| drawn.scale() != scale);
        let firefly = self.firefly.get_or_insert_with(|| {
            Sprite::draw(Size::new(40.0, 40.0), scale, |painter| {
                let middle = Point::new(20.0, 20.0);
                painter.fill(&Circle::new(middle, 18.0), Color::hex("#F2C14E").with_alpha(0.3));
                painter.fill(&Circle::new(middle, 5.0), Color::hex("#F2C14E"));
            })
        });
        // ANCHOR: Pose
        let at = Pose::at(Point::new(self.x.into(), 60.0));
        painter.sprite(firefly, if self.playing { at } else { at.faded(0.5) });
        // ANCHOR_END: Pose
        // ANCHOR_END: Sprite
    }
}

impl Component for MeadowWindow {
    type Command = MeadowCommand;

    fn view(&self) -> Element<MeadowCommand> {
        // ANCHOR: game_canvas
        let meadow = game_canvas::<Meadow>(self.playing)
            .describe(t!("meadow"))
            // ANCHOR: KeyCapture
            // P stays the app's shortcut.
            .keys(KeyCapture::codes([KeyCode::ArrowLeft, KeyCode::ArrowRight]))
            // ANCHOR_END: KeyCapture
            .initial_focus()
            .height(Length::Fixed(120.0));
        // ANCHOR_END: game_canvas
        // ANCHOR: is_full_screen
        // Full screen, the meadow has all of it.
        let below =
            (!system::is_full_screen()).then(|| toggle(self.playing, MeadowCommand::SetPlaying));
        // ANCHOR_END: is_full_screen
        col![meadow, below].padding(Space::Margin)
    }

    fn run(&mut self, command: MeadowCommand, _cx: &mut Cx<Self>) {
        match command {
            MeadowCommand::SetPlaying(playing) => self.playing = playing,
        }
    }
}

// ANCHOR: FirstClick
fn window() -> Window<MeadowWindow> {
    Window::new(MeadowWindow { playing: true })
        .size(360.0, 200.0)
        .kind(WindowKind::Game)
        // A click that only comes back to the game does nothing in it.
        .first_click(FirstClick::Ignored)
}
// ANCHOR_END: FirstClick

#[dukui::preview]
fn game_canvas_picture() -> App {
    App::new("org.example.meadow").window(window)
}

#[dukui::preview]
fn canvas_content_picture() -> App {
    game_canvas_picture()
}

#[dukui::preview]
fn sprite_picture() -> App {
    game_canvas_picture()
}

// ANCHOR: TestFrame
#[test]
fn the_firefly_flies_where_the_keys_say() {
    let mut meadow = TestFrame::<Meadow>::new(&true);
    let right = InputEvent::key_down(KeyCode::ArrowRight);
    meadow.frame([right], Duration::from_millis(100));
    assert_eq!(meadow.content().x, 60 + 6 * 4);
}
// ANCHOR_END: TestFrame

// ANCHOR: FrameReport
#[test]
fn the_game_waits_once_the_person_turns_to_something_else() {
    let mut meadow = TestFrame::<Meadow>::new(&true);
    let report: FrameReport<_> = meadow.frame([InputEvent::FocusLost], Duration::from_millis(16));
    assert_eq!(report.sends(), [MeadowCommand::SetPlaying(false)]);
    assert_eq!(report.next(), Next::Frame);
}
// ANCHOR_END: FrameReport

// ANCHOR: Next
// ANCHOR: Redraw
#[test]
fn a_game_that_waits_costs_nothing() {
    let mut meadow = TestFrame::<Meadow>::new(&true);
    assert_eq!(meadow.update(&false), Redraw::Yes);
    let report = meadow.frame([], Duration::from_millis(16));
    assert_eq!(report.next(), Next::Idle);
}
// ANCHOR_END: Redraw
// ANCHOR_END: Next

// ANCHOR: FrameCost
#[test]
fn a_frame_draws_little_more_than_the_firefly() {
    let mut meadow = TestFrame::<Meadow>::new(&true);
    meadow.measure();
    let right = InputEvent::key_down(KeyCode::ArrowRight);
    let report = meadow.frames(30, [right]);
    // The first frame draws the whole view.
    let most = report.costs()[1..].iter().map(FrameCost::redrawn).fold(0.0, f64::max);
    assert!(most < 0.1, "{most} of the view is drawn again");
}
// ANCHOR_END: FrameCost

#[test]
fn the_meadow_is_played_and_paused() {
    let mut app = TestApp::new(App::new("org.example.meadow").window(window));
    assert!(app.find(Role::CheckBox, "Playing").is_checked());
    app.press("P");
    assert!(!app.find(Role::CheckBox, "Playing").is_checked());
}
