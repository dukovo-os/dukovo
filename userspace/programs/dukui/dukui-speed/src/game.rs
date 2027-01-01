// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game at its busiest: 26 drones that sway and turn, 40 shots, a bolt of
//! light that leaps between six of them, and glows that add their light, over
//! a sky with stars. Everything moves in each frame, by the frame's number
//! and by nothing else, so that a frame costs the same wherever it is
//! measured. The rows of games measure it (`rows/game.rs`), in a window and
//! over the whole screen.
//!
//! By the clock it never rests. A counted row has it draw as many frames as
//! the row asks for: how many a machine draws in a second falls to half once
//! a frame takes longer than a refresh, and the count of a second with it.

use dukui::gpu::*;
use dukui::prelude::*;
use dukui::render::{StrokeStyle, Transform};
use dukui::style::Gradient;

/// The size of the window that isn't full screen, for which the game is laid
/// out.
const SIZE: Size = Size::new(944.0, 640.0);

/// The part of the window across which things move, in its middle.
const ACROSS: f64 = 480.0;

const DRONES: u32 = 26;
const SHOTS: u32 = 40;

/// The drones that the bolt leaps to.
const STRUCK: [usize; 6] = [0, 3, 9, 12, 19, 23];

/// What the view says of itself, which a row looks for.
pub const FIELD: &str = "A game at its busiest";

/// How many frames a game that draws in rounds draws for each press of
/// [`ROUND_KEYS`].
pub const ROUND: u32 = 10;

/// The keys that have it draw a round.
pub const ROUND_KEYS: &str = "Space";

/// The app, with the ID `id`, in a window or over the whole screen. It draws
/// frame after frame, or `in_rounds`.
pub fn app(id: &str, full_screen: bool, in_rounds: bool) -> App {
    App::new(id).window(move || {
        Window::new(Busy { in_rounds })
            .kind(WindowKind::Game)
            .size(SIZE.width, SIZE.height)
            .full_screen_when(full_screen)
    })
}

/// The window, which has the game alone.
struct Busy {
    in_rounds: bool,
}

/// The game tells its window nothing.
#[derive(Commands)]
enum BusyCommand {}

impl Component for Busy {
    type Command = BusyCommand;

    fn view(&self) -> Element<BusyCommand> {
        game_canvas::<Battle>(self.in_rounds).describe(t!("busy-field")).initial_focus()
    }

    fn run(&mut self, command: BusyCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

/// The loop.
struct Battle {
    in_rounds: bool,
    /// The frames left of the round.
    left: u32,
    /// The frames drawn.
    frames: u32,
    kit: Option<((FieldFit, f64), Kit)>,
}

impl CanvasContent for Battle {
    type Input = bool;
    type Command = BusyCommand;

    fn new(&in_rounds: &bool) -> Battle {
        Battle { in_rounds, left: 0, frames: 0, kit: None }
    }

    fn update(&mut self, &in_rounds: &bool) -> Redraw {
        self.in_rounds = in_rounds;
        Redraw::No
    }

    fn render(&mut self, frame: &mut RenderFrame<BusyCommand>, painter: &mut Painter) -> Next {
        let fit = FieldFit::inside(SIZE, frame.size());
        let drawn_at = (fit, frame.scale());
        if self.kit.as_ref().is_none_or(|(drawn_for, _)| *drawn_for != drawn_at) {
            self.kit = Some((drawn_at, Kit::new(fit.unit(), frame.scale())));
        }
        if frame.input().events().iter().any(is_space) {
            self.left += ROUND;
        }
        self.left = self.left.saturating_sub(1);
        self.frames += 1;
        let seconds = f64::from(self.frames) / 60.0;
        let size = frame.size();
        painter.backdrop((), |painter| sky(painter, size));
        if let Some((_, kit)) = &self.kit {
            kit.draw(painter, fit, seconds);
        }
        if self.in_rounds && self.left == 0 { Next::Idle } else { Next::Frame }
    }
}

/// Whether `event` is the press of [`ROUND_KEYS`].
fn is_space(event: &InputEvent) -> bool {
    let InputEvent::Key(key) = event else { return false };
    key.phase() == KeyPhase::Down && key.code() == KeyCode::Space
}

/// Numbers by chance, the same each time.
fn chance(seed: u64) -> impl FnMut() -> f64 {
    let mut random = Random::from_seed(seed);
    move || f64::from(random.below(1 << 20)) / f64::from(1_u32 << 20)
}

fn faint(hex: &str, alpha: f32) -> Color {
    Color::hex(hex).with_alpha(alpha)
}

/// The sky over all of the view: sixteen clouds and the stars.
fn sky(painter: &mut Painter<'_>, size: Size) {
    let Size { width, height } = size;
    let night = Gradient::linear(
        Point::default(),
        Point::new(0.0, height),
        [(0.0, Color::hex("#070417")), (1.0, Color::hex("#1B1048"))],
    );
    painter.fill(&Rect::new(Point::default(), size), night);
    let mut chance = chance(21);
    for cloud in 0..16 {
        let along = f64::from(cloud) / 15.0;
        let middle = Point::new(width * (0.05 + along * 0.9), height * (0.78 - along * 0.6));
        let radius = width * (0.12 + chance() * 0.22);
        painter.fill(&Circle::new(middle, radius), fading(middle, radius, "#5A2F9E", 0.2));
    }
    // A star for each 1,500 square pixels.
    let mut room = size.width * size.height;
    while room > 0.0 {
        let middle = Point::new(chance() * width, chance() * height);
        painter.fill(&Circle::new(middle, 0.4 + chance()), faint("#E2EAFF", 0.5));
        room -= 1500.0;
    }
}

/// A light of `color` that fades from `alpha` in the middle to nothing.
fn fading(middle: Point, radius: f64, color: &str, alpha: f32) -> Gradient {
    let stops = [(0.0, faint(color, alpha)), (1.0, faint(color, 0.0))];
    Gradient::radial(middle, radius, stops)
}

/// The things that move, each drawn once for a size of the view.
struct Kit {
    drones: [Sprite; 3],
    shot: Sprite,
    ray: Sprite,
    glow: Sprite,
}

impl Kit {
    /// For a view with `unit` logical pixels in a unit of the field.
    fn new(unit: f64, scale: f64) -> Kit {
        // Draws in units from the middle of a square of `side` units.
        let sprite = |side: f64, draw: &dyn Fn(&mut Painter<'_>)| {
            let middle = Vector::new(side / 2.0, side / 2.0) * unit;
            Sprite::draw(Size::new(side, side) * unit, scale, |painter| {
                let to_middle = Transform::scale(unit).then(&Transform::translate(middle));
                painter.transform(to_middle, |painter| draw(painter));
            })
        };
        let hues = [
            ["#FFC2AE", "#F0563F", "#7E1D1C"],
            ["#FFF0BD", "#F2B03A", "#8A5208"],
            ["#F1E4FF", "#8E5FE0", "#5B31A8"],
        ];
        let corners = [4_u16, 6, 8];
        Kit {
            drones: std::array::from_fn(|kind| {
                sprite(40.0, &|painter| drone(painter, corners[kind], hues[kind]))
            }),
            shot: sprite(24.0, &|painter| {
                light(painter, 12.0, "#FF9A5C", 0.6);
                painter.fill(&Circle::new(Point::default(), 4.5), Color::hex("#FFF3DC"));
            }),
            ray: sprite(28.0, &|painter| {
                for (width, color) in [(12.0, faint("#8FE0FF", 0.25)), (4.0, Color::hex("#FFFFFF"))]
                {
                    let ray = Rect::new(Point::new(-width / 2.0, -12.0), Size::new(width, 24.0));
                    painter.fill(&RoundedRect::new(ray, width / 2.0), color);
                }
            }),
            glow: sprite(68.0, &|painter| light(painter, 34.0, "#FFFFFF", 0.7)),
        }
    }

    /// Draws the frame that is `seconds` after the first.
    fn draw(&self, painter: &mut Painter<'_>, fit: FieldFit, seconds: f64) {
        let left = (SIZE.width - ACROSS) / 2.0;
        let at = |across: f64, down: f64| Point::new(left + across * ACROSS, down * SIZE.height);
        let drones: Vec<Point> = (0..DRONES)
            .map(|number| {
                let (column, row) = (f64::from(number % 7), f64::from(number / 7));
                let sway = Vector::new(
                    14.0 * (seconds * 1.3 + column).sin(),
                    9.0 * (seconds * 1.9 + row).sin(),
                );
                at(0.1 + column * 0.13, 0.08 + row * 0.12) + sway
            })
            .collect();
        for (number, (middle, drone)) in drones.iter().zip(self.drones.iter().cycle()).enumerate() {
            let turn = 0.25 * (seconds * 2.0 + number as f64).sin();
            painter.sprite(drone, Pose::at(fit.to_view(*middle)).turned(turn));
        }
        let mut chance = chance(5);
        for number in 0..SHOTS {
            let (shot, speed) =
                if number % 3 == 0 { (&self.ray, -600.0) } else { (&self.shot, 260.0) };
            let across = chance();
            let down = (chance() * SIZE.height + speed * seconds).rem_euclid(SIZE.height);
            painter.sprite(shot, Pose::at(fit.to_view(at(across, down / SIZE.height))));
        }
        let ship = at(0.5 + 0.2 * seconds.sin(), 0.88);
        painter.sprite(&self.drones[1], Pose::at(fit.to_view(ship)).sized(1.8));
        let blue = Color::hex("#8FE0FF");
        painter.sprite(&self.glow, Pose::at(fit.to_view(ship)).tinted(blue).as_light());

        let struck = STRUCK.map(|number| drones[number]);
        bolt(painter, fit, ship, &struck, chance);
        for middle in struck {
            let beat = 0.7 + 0.3 * (seconds * 9.0).sin();
            let glow = Pose::at(fit.to_view(middle)).sized(beat).tinted(blue).as_light();
            painter.sprite(&self.glow, glow);
        }
    }
}

/// A light around the middle.
fn light(painter: &mut Painter<'_>, radius: f64, color: &str, alpha: f32) {
    let middle = Point::default();
    painter.fill(&Circle::new(middle, radius), fading(middle, radius, color, alpha));
}

/// A drone with `corners` corners, in its light, its edge drawn round it.
fn drone(painter: &mut Painter<'_>, corners: u16, hues: [&'static str; 3]) {
    light(painter, 20.0, hues[1], 0.45);
    let mut path = Path::new();
    for corner in 0..corners {
        let (down, across) =
            (std::f64::consts::TAU * f64::from(corner) / f64::from(corners)).sin_cos();
        let corner_at = Point::new(across * 14.0, down * 14.0);
        if corner == 0 { path.move_to(corner_at) } else { path.line_to(corner_at) }
    }
    path.close();
    let [bright, middle, dark] = hues.map(Color::hex);
    let (top, foot) = (Point::new(0.0, -14.0), Point::new(0.0, 14.0));
    painter.fill(&path, Gradient::linear(top, foot, [(0.0, bright), (0.5, middle), (1.0, dark)]));
    painter.stroke(&path, Color::hex("#0C0720"), &StrokeStyle::new(1.2));
    painter.fill(&Circle::new(Point::new(0.0, -3.0), 2.5), Color::hex("#FFFFFF"));
}

/// The bolt that leaps from `from` to each of `struck` in turn, in four
/// strokes to each, which three lines draw from the widest to the thinnest.
fn bolt(
    painter: &mut Painter<'_>,
    fit: FieldFit,
    mut from: Point,
    struck: &[Point],
    mut chance: impl FnMut() -> f64,
) {
    let mut path = Path::new();
    path.move_to(from);
    for &to in struck {
        for part in 1..4 {
            let aside = Vector::new(chance() - 0.5, chance() - 0.5) * 22.0;
            path.line_to(from + (to - from) * (f64::from(part) / 4.0) + aside);
        }
        path.line_to(to);
        from = to;
    }
    painter.transform(fit.transform(), |painter| {
        for (width, color, alpha) in
            [(16.0, "#6FC8FF", 0.18), (7.0, "#8FE0FF", 0.45), (2.2, "#FFFFFF", 0.95)]
        {
            painter.stroke(&path, faint(color, alpha), &StrokeStyle::new(width));
        }
    });
}

#[cfg(test)]
mod tests {
    use dukui::access::Role;
    use dukui::testing::{TestApp, TestFrame};

    use super::*;

    const ID: &str = "org.dukovo.speed.game";

    #[test]
    fn it_fills_the_screen_or_has_a_window_and_is_found_by_its_name() {
        for full_screen in [false, true] {
            let mut app = TestApp::new(app(ID, full_screen, false));
            app.expect(Role::Image, FIELD);
            assert_eq!(app.window(0).is_full_screen(), full_screen);
        }
    }

    #[test]
    fn it_looks_like_a_game_at_its_busiest_and_never_rests() {
        let mut game = TestFrame::<Battle>::new(&false);
        // Half the window's size, for a small picture.
        game.resize(SIZE * 0.5);
        let frame = game.frames(30, []);
        assert_eq!(frame.next(), Next::Frame);
        frame.snapshot("game");
    }

    #[test]
    fn in_rounds_it_draws_as_many_frames_as_it_is_asked_for() {
        const REFRESH: Duration = Duration::from_nanos(16_666_667);
        let mut game = TestFrame::<Battle>::new(&true);
        game.resize(SIZE * 0.1);
        assert_eq!(game.frame([], REFRESH).next(), Next::Idle, "the first waits for the keys");
        for _ in 0..2 {
            let keys = [InputEvent::key_down(KeyCode::Space), InputEvent::key_up(KeyCode::Space)];
            let mut drawn = 1;
            let mut next = game.frame(keys, REFRESH).next();
            while next == Next::Frame {
                next = game.frame([], REFRESH).next();
                drawn += 1;
            }
            assert_eq!(drawn, ROUND);
        }
    }
}
