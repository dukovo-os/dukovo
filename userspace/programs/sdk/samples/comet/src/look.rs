//! What the game looks like: its colors, and the shapes drawn in them.
//!
//! All the colors are in [`NIGHT`], and a test holds them to enough contrast.
//! Whoever asks for high contrast gets plain shapes in the computer's own.

use std::f64::consts::TAU;
use std::ops::Range;

use dukui::prelude::*;
use dukui::render::StrokeStyle;

use crate::rules::LARGE;

#[derive(Clone, Copy, PartialEq)]
pub struct Look {
    /// The sky at its top and at its foot, and the mist in it.
    pub sky: [Color; 2],
    pub mist: Color,
    /// The planet's edge, and its ground where the light falls on it.
    pub planet: [Color; 2],
    pub star: Color,
    pub hull: Color,
    pub wing: Color,
    /// A shot, and the ship's flame.
    pub shot: Color,
    pub comet: Color,
    pub tail: Color,
    /// Whether there are shapes alone, with no light round them.
    pub plain: bool,
}

/// The colors in the dark and in the light scheme: a night is dark in both.
pub const NIGHT: Look = Look {
    sky: [Color::hex("#03101A"), Color::hex("#0F3350")],
    mist: Color::hex("#2A8F9C"),
    planet: [Color::hex("#C4DCFF"), Color::hex("#4A6FA8")],
    star: Color::hex("#CFE0FF"),
    hull: Color::hex("#EEF2FB"),
    wing: Color::hex("#9FB4D6"),
    shot: Color::hex("#8FE0FF"),
    comet: Color::hex("#FFF3DC"),
    tail: Color::hex("#FFB04A"),
    plain: false,
};

impl Look {
    /// The night, or in high contrast what `color` has for the tokens.
    pub fn of(high_contrast: bool, color: impl Fn(Token) -> Color) -> Look {
        if !high_contrast {
            return NIGHT;
        }
        let (ground, ink) = (color(Token::Background), color(Token::Text));
        Look {
            sky: [ground; 2],
            planet: [ink, ground],
            hull: ink,
            wing: ink,
            shot: color(Token::Accent),
            comet: ink,
            tail: ink,
            plain: true,
            ..NIGHT
        }
    }

    /// The sky over all of `view`, and the planet, whose ground begins at
    /// `ground` in the middle.
    pub fn sky(&self, painter: &mut Painter, view: Size, ground: f64) {
        let [top, bottom] = self.sky;
        let all = Rect::new(Point::default(), view);
        painter.fill(&all, down(0.0, view.height, top, bottom));
        if !self.plain {
            self.stars(painter, view);
        }
        let [edge, land] = self.planet;
        let radius = view.width * 2.2;
        let planet = Circle::new(Point::new(view.width / 2.0, ground + radius), radius);
        painter.fill(&planet, down(ground, ground + 90.0, land, top));
        painter.stroke(&planet, edge, &StrokeStyle::new(2.0));
    }

    fn stars(&self, painter: &mut Painter, view: Size) {
        // The mist goes up from the left to the right.
        for at in 0..7 {
            let along = f64::from(at) / 6.0;
            let middle = Point::new(view.width * along, view.height * (0.8 - 0.65 * along));
            let radius = view.width * if at % 2 == 0 { 0.2 } else { 0.3 };
            self.glow(painter, middle, radius, self.mist.with_alpha(0.2));
        }
        // This chance is not the game's, so the stars never change a game.
        let mut random = Random::from_seed(7);
        let mut up_to = |most: f64| f64::from(random.below(1000)) / 1000.0 * most;
        for star in 0..220 {
            let at = Point::new(up_to(view.width), up_to(view.height));
            let shine = self.star.with_alpha(0.3 + up_to(0.6) as f32);
            painter.fill(&Circle::new(at, 0.4 + up_to(0.7)), shine);
            if star % 30 == 0 {
                self.glow(painter, at, 11.0, self.star.with_alpha(0.3));
                rays(painter, at, 4, 0.0..5.0, self.star);
            }
        }
    }

    /// Light at `middle` that thins out to nothing at `radius`.
    fn glow(&self, painter: &mut Painter, middle: Point, radius: f64, color: Color) {
        if !self.plain {
            let light = [(0.0, color), (1.0, color.with_alpha(0.0))];
            let light = Gradient::radial(middle, radius, light);
            painter.fill(&Circle::new(middle, radius), light);
        }
    }

    pub fn ship(&self, painter: &mut Painter) {
        self.glow(painter, Point::new(0.0, 270.0), 230.0, self.shot);
        for side in [-1.0, 1.0] {
            let wing = [(50.0, 0.0), (235.0, 130.0), (240.0, 200.0), (50.0, 170.0)];
            painter.fill(&shape(wing.map(|(x, y)| (x * side, y))), self.wing);
            let flame = [(25.0, 170.0), (90.0, 170.0), (57.0, 340.0)];
            painter.fill(&shape(flame.map(|(x, y)| (x * side, y))), self.shot);
        }
        let mut hull = Path::new();
        hull.move_to(Point::new(0.0, -260.0));
        hull.quad_to(Point::new(90.0, -110.0), Point::new(80.0, 180.0));
        hull.line_to(Point::new(-80.0, 180.0));
        hull.quad_to(Point::new(-90.0, -110.0), Point::new(0.0, -260.0));
        painter.fill(&hull, self.hull);
        painter.fill(&bar(32.0, -110.0, 20.0), self.sky[1]);
    }

    pub fn shot(&self, painter: &mut Painter) {
        self.glow(painter, Point::default(), 150.0, self.shot);
        painter.fill(&bar(22.0, -110.0, 110.0), self.shot);
    }

    /// A large comet, with its tail above it.
    pub fn comet(&self, painter: &mut Painter) {
        let radius = f64::from(LARGE);
        if !self.plain {
            let (none, light) = (self.tail.with_alpha(0.0), self.tail.with_alpha(0.6));
            for (width, long) in [(radius, 1200.0), (radius * 0.5, 800.0)] {
                let tail = shape([(-width, 0.0), (0.0, -long), (width, 0.0)]);
                painter.fill(&tail, down(-long, 0.0, none, light));
            }
        }
        let middle = Point::default();
        self.glow(painter, middle, radius * 1.7, self.tail);
        let head = Gradient::radial(middle, radius, [(0.5, self.comet), (1.0, self.tail)]);
        painter.fill(&Circle::new(middle, radius), head);
    }

    /// What is left of a large comet, for a moment.
    pub fn burst(&self, painter: &mut Painter) {
        let middle = Point::default();
        self.glow(painter, middle, 780.0, self.tail);
        rays(painter, middle, 11, 260.0..620.0, self.comet);
        rays(painter, middle, 7, 300.0..780.0, self.tail);
        painter.fill(&Circle::new(middle, 130.0), self.comet);
    }
}

/// From `top` at the height `from` to `bottom` at the height `to`.
fn down(from: f64, to: f64, top: Color, bottom: Color) -> Gradient {
    let (from, to) = (Point::new(0.0, from), Point::new(0.0, to));
    Gradient::linear(from, to, [(0.0, top), (1.0, bottom)])
}

/// Thin lines round `middle`, `count` of them, that each cover `length`.
fn rays(painter: &mut Painter, middle: Point, count: u32, length: Range<f64>, color: Color) {
    let pen = StrokeStyle::new(length.end / 25.0);
    for ray in 0..count {
        let angle = f64::from(ray) / f64::from(count) * TAU;
        let [from, to] = [length.start, length.end]
            .map(|far| middle + Vector::new(angle.cos() * far, angle.sin() * far));
        painter.stroke(&Line::new(from, to), color, &pen);
    }
}

/// An upright bar with round ends, `half` of it on each side of the middle.
fn bar(half: f64, top: f64, bottom: f64) -> RoundedRect {
    let corner = Point::new(-half, top);
    RoundedRect::new(Rect::new(corner, Size::new(2.0 * half, bottom - top)), half)
}

/// The shape with these corners.
fn shape<const N: usize>(corners: [(f64, f64); N]) -> Path {
    let corners = corners.map(|(x, y)| Point::new(x, y));
    let mut path = Path::new();
    path.move_to(corners[0]);
    for corner in &corners[1..] {
        path.line_to(*corner);
    }
    path.close();
    path
}
