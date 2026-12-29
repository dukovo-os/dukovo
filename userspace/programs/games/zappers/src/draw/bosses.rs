// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The four bosses, in the field's units: what doesn't move of each, its
//! parts, and its rings. A ring and a part lie where the rules have them, so
//! what a bolt meets is what the person sees.

use dukui::layout::{Path, Rect, RoundedRect, Size};
use dukui::render::Painter;
use dukui::style::Color;

use super::look::{Contrast, Palette};
use super::pen::{along, arc, at, corners, disc, ellipse, hexagon, line, mirrored, round, shine};
use crate::rules::{Boss, Part, Shape};

/// A part as it looks: shut, open, or the brightness before it fires.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    Shut,
    Open,
    Bright,
}

/// How far a boss reaches from its middle, to the sides and up and down.
pub(super) fn reach(boss: Boss) -> (f64, f64) {
    match boss {
        Boss::Lantern => (118.0, 92.0),
        Boss::Loom => (214.0, 70.0),
        Boss::Orrery => (120.0, 120.0),
        Boss::Zenith => (156.0, 130.0),
    }
}

/// How far a part reaches with the light round it.
pub(super) fn part_reach(part: Part) -> (f64, f64) {
    match part.shape() {
        Shape::Round(radius) => (f64::from(radius) + 12.0, f64::from(radius) + 12.0),
        Shape::Bar(across, up) => (f64::from(across) + 10.0, f64::from(up) + 10.0),
    }
}

fn bar(across: f64, middle: f64, half: f64, corner: f64) -> RoundedRect {
    let size = Size::new(2.0 * across, 2.0 * half);
    RoundedRect::new(Rect::new(at(-across, middle - half), size), corner)
}

/// What stays of a boss when its parts are gone.
pub(super) fn body(painter: &mut Painter<'_>, palette: &Palette, boss: Boss) {
    let (colors, edge) = (&palette.bosses, palette.line.edge);
    match boss {
        Boss::Lantern => {
            shine(painter, (0.0, 0.0), 92.0, colors.lantern[3], 0.4);
            for side in [-1.0, 1.0] {
                let arm = [(34.0, -7.0), (66.0, -5.0), (66.0, 5.0), (34.0, 7.0)];
                let arm = corners(&arm.map(|(x, y)| (side * x, y)));
                painter.fill(&arm, along((0.0, -7.0), (0.0, 7.0), &colors.lantern[1..3]));
                painter.stroke(&arm, edge, &line(2.0));
            }
        }
        Boss::Loom => loom(painter, palette, 17),
        Boss::Orrery => shine(painter, (0.0, 0.0), 120.0, colors.orrery[3], 0.4),
        Boss::Zenith => zenith(painter, palette),
    }
}

/// Two beams with `pairs` pairs of threads between them, on which the
/// shuttle runs.
fn loom(painter: &mut Painter<'_>, palette: &Palette, pairs: u32) {
    let (colors, edge) = (&palette.bosses, palette.line.edge);
    let half = 12.0 * f64::from(pairs);
    for middle in [-28.0, 28.0] {
        let beam = bar(half + 2.0, middle, 8.0, 6.0);
        let faces = along((0.0, middle - 8.0), (0.0, middle + 8.0), &colors.loom[..3]);
        painter.fill(&beam, faces);
        painter.stroke(&beam, edge, &line(2.0));
    }
    for number in 0..2 * pairs {
        let x = 6.0 - half + 12.0 * f64::from(number);
        let thread = corners(&[(x, -20.0), (x, 20.0)]);
        let color = colors.threads[number as usize % 2];
        painter.stroke(&thread, color.with_alpha(0.75), &line(1.6));
    }
}

/// The Zenith's hull and its wings without their turrets.
fn zenith(painter: &mut Painter<'_>, palette: &Palette) {
    let (colors, edge) = (&palette.bosses, palette.line.edge);
    shine(painter, (0.0, 0.0), 130.0, colors.zenith[3], 0.45);
    let wing =
        [(26.0, -6.0), (82.0, -38.0), (142.0, -46.0), (130.0, 12.0), (78.0, 28.0), (26.0, 20.0)];
    let fin = [(112.0, -44.0), (142.0, -46.0), (139.0, -80.0)];
    for (wing, fin) in [(mirrored(&wing), mirrored(&fin)), (wing.to_vec(), fin.to_vec())] {
        let (wing, fin) = (corners(&wing), corners(&fin));
        painter.fill(&wing, along((0.0, -46.0), (0.0, 28.0), &colors.zenith[..3]));
        painter.stroke(&wing, edge, &line(2.0));
        painter.fill(&fin, palette.stars.gold);
        painter.stroke(&fin, edge, &line(1.6));
    }
    let half = [(0.0, -82.0), (30.0, -30.0), (34.0, 24.0), (14.0, 60.0)];
    let around: Vec<(f64, f64)> =
        half.into_iter().chain(mirrored(&half[1..]).into_iter().rev()).collect();
    let hull = corners(&around);
    painter.fill(&hull, along((-34.0, 0.0), (34.0, 0.0), &colors.hull));
    painter.stroke(&hull, edge, &line(2.0));
}

/// The outline of a part.
fn outline(part: Part) -> Path {
    match part {
        Part::LeftPod | Part::RightPod => {
            let pod = [(-20.0, -9.0), (-2.0, -21.0), (23.0, 0.0), (-2.0, 21.0), (-20.0, 9.0)];
            corners(&if part == Part::LeftPod { mirrored(&pod) } else { pod.to_vec() })
        }
        Part::Lamp => corners(&hexagon((0.0, 0.0), 50.0, std::f64::consts::TAU / 12.0)),
        Part::Shuttle => corners(&[
            (-42.0, 0.0),
            (-18.0, -16.0),
            (18.0, -16.0),
            (42.0, 0.0),
            (18.0, 16.0),
            (-18.0, 16.0),
        ]),
        Part::Crossbar => corners(&[
            (-74.0, -4.0),
            (-66.0, -10.0),
            (66.0, -10.0),
            (74.0, -4.0),
            (66.0, 10.0),
            (-66.0, 10.0),
        ]),
        _ => {
            let radius = match part.shape() {
                Shape::Round(radius) => f64::from(radius),
                Shape::Bar(across, _) => f64::from(across),
            };
            ellipse((0.0, 0.0), radius, radius, 0.0)
        }
    }
}

/// A part in its state, round its own middle.
pub(super) fn part(painter: &mut Painter<'_>, palette: &Palette, part: Part, state: State) {
    let (edge, shape) = (palette.line.edge, outline(part));
    if state == State::Bright {
        let far = part_reach(part);
        shine(painter, (0.0, 0.0), far.0.max(far.1), palette.drones.heart, 0.8);
        painter.fill(&shape, palette.drones.heart);
        return;
    }
    let colors = &palette.bosses;
    match part {
        Part::LeftPod | Part::RightPod => {
            painter.fill(&shape, along((0.0, -21.0), (0.0, 21.0), &colors.lantern[..3]));
            painter.stroke(&shape, edge, &line(2.0));
            eye(painter, edge, 8.0, colors.orrery[3]);
        }
        Part::Lamp => lamp(painter, palette, &shape, state),
        Part::Shuttle => {
            painter.fill(&shape, along((0.0, -16.0), (0.0, 16.0), &colors.shuttle));
            painter.stroke(&shape, edge, &line(2.0));
            eye(painter, edge, 6.0, Color::rgb8(255, 255, 255));
        }
        Part::OuterMoon | Part::MiddleMoon | Part::InnerMoon => {
            let color = colors.moons[moon(part)];
            let white = Color::mix(color, Color::rgb8(255, 255, 255), 0.8);
            painter.fill(&shape, edge);
            disc(painter, (0.0, 0.0), 10.0, round((-3.0, -3.0), 13.0, &[white, color]));
        }
        Part::Core => core(painter, palette, state),
        Part::LeftWing | Part::RightWing => {
            painter.fill(&shape, edge);
            let faces = [Color::rgb8(255, 255, 255), colors.turret, colors.shuttle[2]];
            disc(painter, (0.0, 0.0), 23.0, round((-6.0, -7.0), 34.0, &faces));
            eye(painter, edge, 8.0, colors.lamp[1]);
        }
        Part::Crossbar => {
            let shut = [colors.hull[2], colors.zenith[2]];
            let faces = if state == State::Open { &colors.shuttle[..] } else { &shut[..] };
            painter.fill(&shape, along((0.0, -10.0), (0.0, 10.0), faces));
            painter.stroke(&shape, edge, &line(2.0));
        }
    }
}

/// Which moon of three it is, the outer one first.
fn moon(part: Part) -> usize {
    match part {
        Part::OuterMoon => 0,
        Part::MiddleMoon => 1,
        _ => 2,
    }
}

fn eye(painter: &mut Painter<'_>, edge: Color, radius: f64, color: Color) {
    disc(painter, (0.0, 0.0), radius, edge);
    disc(painter, (0.0, 0.0), radius - 2.0, color);
}

/// The lamp of the Lantern: behind six shut panes until both pods are gone.
fn lamp(painter: &mut Painter<'_>, palette: &Palette, shape: &Path, state: State) {
    let (colors, edge) = (&palette.bosses, palette.line.edge);
    painter.fill(shape, along((0.0, -48.0), (0.0, 48.0), &colors.lantern[..3]));
    painter.stroke(shape, edge, &line(3.0));
    let around = hexagon((0.0, 0.0), 34.0, std::f64::consts::TAU / 12.0);
    let inside = corners(&around);
    if state == State::Open {
        painter.fill(&inside, round((0.0, 0.0), 37.0, &colors.lamp));
    } else {
        painter.fill(&inside, along((0.0, -34.0), (0.0, 34.0), &colors.lantern[1..3]));
    }
    painter.stroke(&inside, edge, &line(2.0));
    for pane in around {
        painter.stroke(&corners(&[(0.0, 0.0), pane]), edge.with_alpha(0.55), &line(2.0));
    }
    if state == State::Shut {
        eye(painter, edge, 7.0, colors.lamp[2]);
    }
}

/// The core of the Orrery or of the Zenith, with a pupil; a shut one is dim.
fn core(painter: &mut Painter<'_>, palette: &Palette, state: State) {
    let (colors, edge) = (&palette.bosses, palette.line.edge);
    disc(painter, (0.0, 0.0), 27.0, edge);
    let faces = if state == State::Open {
        round((-6.0, -7.0), 34.0, &colors.core)
    } else {
        round((-6.0, -7.0), 34.0, &colors.zenith[1..3])
    };
    disc(painter, (0.0, 0.0), 24.0, faces);
    painter.fill(&ellipse((0.0, 0.0), 7.0, 13.0, 0.0), edge);
    disc(painter, (2.0, -4.0), 2.6, Color::rgb8(255, 255, 255));
}

/// The arcs of a ring of `radius` with `gaps` gaps of `wide` degrees at even
/// distances, the first of them straight down. Their round ends stay out of
/// the gaps.
fn arcs(radius: f64, gaps: usize, wide: f64, end: f64) -> Vec<Path> {
    let each = std::f64::consts::TAU / gaps as f64;
    let half = wide.to_radians() / 2.0 + end / radius;
    let gap = |number: usize| std::f64::consts::FRAC_PI_2 + each * number as f64;
    (0..gaps).map(|number| arc(radius, gap(number) + half, gap(number + 1) - half)).collect()
}

/// A ring round the core, its first gap straight down.
pub(super) fn ring(
    painter: &mut Painter<'_>,
    palette: &Palette,
    boss: Boss,
    (radius, gaps, wide): (f64, usize, f64),
) {
    let (colors, edge) = (&palette.bosses, palette.line.edge);
    let faces: &[Color] = if boss == Boss::Zenith {
        &[palette.stars.gold, colors.orrery[1]]
    } else {
        &colors.orrery[..3]
    };
    let thick = if boss == Boss::Zenith { 6.0 } else { 9.0 };
    for path in arcs(radius, gaps, wide, thick / 2.0) {
        painter.stroke(&path, edge, &line(thick + 4.0));
        painter.stroke(&path, along((-radius, -radius), (radius, radius), faces), &line(thick));
    }
    let white = Color::rgb8(255, 255, 255).with_alpha(0.45);
    for path in arcs(radius + 2.0, gaps, wide, thick / 2.0) {
        painter.stroke(&path, white, &line(1.5));
    }
}

/// What stays of a boss, in high contrast.
pub(super) fn body_plain(painter: &mut Painter<'_>, colors: Contrast, boss: Boss) {
    let ink = colors.ink;
    match boss {
        Boss::Lantern => {
            for side in [-1.0, 1.0] {
                painter.stroke(
                    &corners(&[(side * 44.0, 0.0), (side * 66.0, 0.0)]),
                    ink,
                    &line(4.0),
                );
            }
        }
        Boss::Loom => {
            for middle in [-28.0, 28.0] {
                painter.stroke(&bar(206.0, middle, 6.0, 4.0), ink, &line(2.0));
            }
        }
        Boss::Orrery => {}
        Boss::Zenith => {
            let wing = [(26.0, -6.0), (142.0, -46.0), (130.0, 12.0), (26.0, 20.0)];
            for wing in [mirrored(&wing), wing.to_vec()] {
                painter.stroke(&corners(&wing), ink, &line(2.0));
            }
        }
    }
}

/// A part in high contrast: an outline when it is shut, filled in the mark's
/// color before it fires.
pub(super) fn part_plain(painter: &mut Painter<'_>, colors: Contrast, part: Part, state: State) {
    let shape = outline(part);
    match state {
        State::Bright => painter.fill(&shape, colors.mark),
        State::Open => {
            painter.fill(&shape, colors.ground);
            painter.stroke(&shape, colors.ink, &line(4.0));
            disc(painter, (0.0, 0.0), 6.0, colors.ink);
        }
        State::Shut => {
            painter.fill(&shape, colors.ground);
            painter.stroke(&shape, colors.ink, &line(1.5).dashes(&[6.0, 5.0]));
        }
    }
}

pub(super) fn ring_plain(
    painter: &mut Painter<'_>,
    colors: Contrast,
    (radius, gaps, wide): (f64, usize, f64),
) {
    for path in arcs(radius, gaps, wide, 3.0) {
        painter.stroke(&path, colors.ink, &line(6.0));
    }
}

/// A boss as a small picture round zero, whole and open, its rings turned by
/// a little.
pub(crate) fn picture(painter: &mut Painter<'_>, palette: &Palette, boss: Boss) {
    let shown = |painter: &mut Painter<'_>, piece: Part, x: f64, y: f64| {
        super::craft::pictured(painter, at(x, y), 1.0, |painter| {
            part(painter, palette, piece, State::Open);
        });
    };
    let turned = |painter: &mut Painter<'_>, radius: f64, gaps: usize, wide: f64, by: f64| {
        painter.transform(dukui::render::Transform::rotate(by), |painter| {
            ring(painter, palette, boss, (radius, gaps, wide));
        });
    };
    if boss == Boss::Loom {
        // It is much wider than high, and a small picture shows its middle.
        loom(painter, palette, 8);
        shown(painter, Part::Shuttle, 30.0, 0.0);
        return;
    }
    body(painter, palette, boss);
    match boss {
        Boss::Loom => {}
        Boss::Lantern => {
            shown(painter, Part::LeftPod, -84.0, 0.0);
            shown(painter, Part::RightPod, 84.0, 0.0);
            shown(painter, Part::Lamp, 0.0, 0.0);
        }
        Boss::Orrery => {
            for (radius, by) in [(92.0, 0.35), (68.0, 1.9), (46.0, 4.1)] {
                turned(painter, radius, 3, 56.0, by);
            }
            shown(painter, Part::Core, 0.0, 0.0);
        }
        Boss::Zenith => {
            shown(painter, Part::LeftWing, -104.0, -14.0);
            shown(painter, Part::RightWing, 104.0, -14.0);
            shown(painter, Part::Crossbar, 0.0, 72.0);
            shown(painter, Part::Core, 0.0, 0.0);
            turned(painter, 44.0, 2, 84.0, 0.5);
        }
    }
}
