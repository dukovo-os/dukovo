//! The loop: it plays the game by the person's keys and draws it, a frame at
//! a time, on the render thread.
//!
//! The window gives it a [`Table`]. From then on the loop has the game, and
//! tells the window how it stands when something happened in it, when it is
//! paused and in the loop's last frame. So a game that runs costs the window
//! nothing in between, and one that is paused costs nothing at all.

use std::time::Duration;

use dukui::gpu::*;
use dukui::prelude::*;
// The prelude has another `Transform`, for the elements of a view.
use dukui::render::Transform;
use dukui::time::FrameTime;

use crate::PlayCommand;
use crate::look::Look;
use crate::rules::{Comet, Event, GROUND, Game, HEIGHT, Input, LARGE, SHIP_Y, STEPS, WIDTH};

/// The sky in the units of the rules.
const SKY: Size = Size::new(WIDTH as f64, HEIGHT as f64);
/// How long the sparks of a broken comet show.
const BURST: Duration = Duration::from_millis(450);

/// What the window gives the loop.
#[derive(Clone, PartialEq)]
pub struct Table {
    /// The game as the window knows it. A loop that plays it already is ahead
    /// of that, and only takes another game from here.
    pub game: Game,
    pub playing: bool,
}

/// The loop.
pub struct World {
    table: Table,
    game: Game,
    steps: FixedStep,
    /// The comets that broke a moment ago, and when.
    bursts: Vec<(Comet, FrameTime)>,
    sprites: Option<Sprites>,
}

impl CanvasContent for World {
    type Input = Table;
    type Command = PlayCommand;

    fn new(table: &Table) -> World {
        World {
            table: table.clone(),
            game: table.game.clone(),
            steps: FixedStep::per_second(STEPS),
            bursts: Vec::new(),
            sprites: None,
        }
    }

    fn update(&mut self, table: &Table) -> Redraw {
        if table.game.seed != self.game.seed {
            *self = World::new(table);
        }
        self.table = table.clone();
        Redraw::Yes
    }

    fn render(&mut self, frame: &mut RenderFrame<PlayCommand>, painter: &mut Painter) -> Next {
        let playing = self.table.playing;
        if playing {
            self.play(frame);
        } else {
            self.steps.reset();
        }
        let leaving = frame.input().events().contains(&InputEvent::Leaving);
        if (leaving || !playing) && self.game != self.table.game {
            frame.send(PlayCommand::Stands(self.game.clone()));
        }
        let now = frame.shown_at();
        self.bursts.retain(|(_, since)| now - *since < BURST);
        self.draw(frame, painter);
        if playing || !self.bursts.is_empty() {
            Next::Frame
        } else {
            Next::Idle
        }
    }
}

impl World {
    fn play(&mut self, frame: &mut RenderFrame<PlayCommand>) {
        for step in self.steps.advance(frame) {
            let events = self.game.step(input(step.keys_down()));
            for event in &events {
                let (Event::Broke(comet) | Event::Lost(comet)) = *event;
                self.bursts.push((comet, frame.shown_at()));
            }
            if !events.is_empty() {
                frame.send(PlayCommand::Stands(self.game.clone()));
            }
        }
        // The person turned to something else.
        if frame.input().events().contains(&InputEvent::FocusLost) {
            frame.send(PlayCommand::Pause);
        }
    }

    fn draw(&mut self, frame: &RenderFrame<PlayCommand>, painter: &mut Painter) {
        let theme = frame.theme();
        let look = Look::of(theme.high_contrast(), |token| theme.color(token));
        let fit = FieldFit::inside(SKY, frame.size());
        let at = |x: i32, y: i32| fit.to_view(Point::new(x.into(), y.into()));
        // The sky never changes: it is drawn once for a size and a theme.
        painter.backdrop(&theme, |painter| {
            look.sky(painter, frame.size(), at(0, GROUND).y);
        });
        let drawn_for = (fit.unit(), frame.scale(), look);
        self.sprites.take_if(|kept| kept.drawn_for != drawn_for);
        let sprites = self.sprites.get_or_insert_with(|| Sprites::new(drawn_for));
        // A high window shows more than the sky of the rules. What comes into
        // that sky, or leaves it, is not there at once.
        let shine = |y: i32| (y as f32 / 500.0).clamp(0.0, 1.0);
        for shot in &self.game.shots {
            let pose = Pose::at(at(shot.x, shot.y)).faded(shine(shot.y));
            painter.sprite(&sprites.shot, pose);
        }
        for comet in &self.game.comets {
            let pose = Pose::at(at(comet.x, comet.y)).sized(size(comet));
            painter.sprite(&sprites.comet, pose.faded(shine(comet.y + comet.radius)));
        }
        if !self.game.is_over() {
            painter.sprite(&sprites.ship, Pose::at(at(self.game.ship_x, SHIP_Y)));
        }
        for (comet, since) in &self.bursts {
            let gone = (frame.shown_at() - *since).as_secs_f64() / BURST.as_secs_f64();
            // With less motion the sparks fade where they are.
            let spread = if theme.reduce_motion() {
                0.8
            } else {
                0.4 + gone
            };
            let pose = Pose::at(at(comet.x, comet.y)).sized(size(comet) * spread);
            painter.sprite(&sprites.burst, pose.faded(1.0 - gone as f32));
        }
    }
}

/// The sky behind the home page, where there is no loop and nothing moves.
pub fn still<C>() -> Element<C> {
    let sky = canvas(|painter, cx| {
        let look = Look::of(cx.high_contrast(), |token| cx.color(token));
        let units = FieldFit::inside(SKY, cx.size()).transform();
        let ground = units.apply(Point::new(0.0, GROUND.into())).y;
        look.sky(painter, cx.size(), ground);
        let ship = Vector::new(f64::from(WIDTH) / 2.0, SHIP_Y.into());
        let ship = Transform::translate(ship).then(&units);
        painter.transform(ship, |painter| look.ship(painter));
    });
    sky.width(Length::Fill).height(Length::Fill)
}

/// How large `comet` is beside the one that its sprite shows.
fn size(comet: &Comet) -> f64 {
    f64::from(comet.radius) / f64::from(LARGE)
}

/// The keys of the game, by their places on the keyboard.
pub const KEYS: [KeyCode; 5] = [
    KeyCode::ArrowLeft,
    KeyCode::KeyA,
    KeyCode::ArrowRight,
    KeyCode::KeyD,
    KeyCode::Space,
];

fn input(keys: &KeySet) -> Input {
    Input {
        left: keys.contains(KeyCode::ArrowLeft) || keys.contains(KeyCode::KeyA),
        right: keys.contains(KeyCode::ArrowRight) || keys.contains(KeyCode::KeyD),
        fire: keys.contains(KeyCode::Space),
    }
}

/// Everything that moves, drawn once and then only put in its place.
struct Sprites {
    /// The pixels of a unit, the display's scale and the look.
    drawn_for: (f64, f64, Look),
    ship: Sprite,
    shot: Sprite,
    comet: Sprite,
    burst: Sprite,
}

impl Sprites {
    fn new(drawn_for: (f64, f64, Look)) -> Sprites {
        let (unit, scale, look) = drawn_for;
        // Each is drawn in the units of the rules, from the middle of its box.
        let sprite = |width: f64, height: f64, draw: fn(&Look, &mut Painter)| {
            let size = Size::new(width * unit, height * unit);
            let middle = Vector::new(size.width / 2.0, size.height / 2.0);
            let units = Transform::scale(unit).then(&Transform::translate(middle));
            Sprite::draw(size, scale, |painter| {
                painter.transform(units, |painter| draw(&look, painter));
            })
        };
        Sprites {
            drawn_for,
            ship: sprite(700.0, 1100.0, Look::ship),
            shot: sprite(300.0, 400.0, Look::shot),
            comet: sprite(1000.0, 2500.0, Look::comet),
            burst: sprite(1600.0, 1600.0, Look::burst),
        }
    }
}
