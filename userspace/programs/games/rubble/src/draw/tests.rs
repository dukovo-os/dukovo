// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pictures of the field and of what stands in it, each kept in
//! `tests/golden`.

use dukui::prelude::*;
use dukui::render::Transform;
use dukui::testing::TestApp;

use super::*;
use crate::app::AppCommand;
use crate::app::tests::SCHEMES;
use crate::levels;
use crate::walls::Place;

/// Something drawn over the whole window.
struct Scene(fn(&mut Painter<'_>, Look, Size));

impl Component for Scene {
    type Command = AppCommand;

    fn run(&mut self, _: AppCommand, _: &mut Cx<Scene>) {}

    fn view(&self) -> Element<AppCommand> {
        picture(&(), self.0).describe(Text::verbatim("A picture")).into_element()
    }
}

/// Keeps the pictures of `draw` in a window of `size`, in each scheme.
fn pictures(name: &str, (width, height): (u32, u32), draw: fn(&mut Painter<'_>, Look, Size)) {
    let mut app = TestApp::showing(Scene(draw));
    app.resize(width, height);
    app.snapshot_in(name, SCHEMES);
}

#[test]
fn a_wall_of_each_place() {
    pictures("places", (800, 600), |painter, look, size| {
        let half = Size::new(size.width / 2.0, size.height / 2.0);
        for (at, number) in [3, 11, 14, 24].into_iter().enumerate() {
            let Some(level) = levels::level(number) else { return };
            let corner = Vector::new((at % 2) as f64 * half.width, (at / 2) as f64 * half.height);
            painter.transform(Transform::translate(corner), |painter| {
                painter.clip(&Rect::new(Point::default(), half), |painter| {
                    wall(painter, look, half, &level);
                });
            });
        }
    });
}

#[test]
fn every_material_whole_and_cracked_and_every_capsule() {
    pictures("bricks", (420, 260), |painter, look, size| {
        scene(painter, look, size, Place::OldTown);
        for (at, material) in Material::ALL.into_iter().enumerate() {
            let place = |row: f64| {
                Rect::new(Point::new(12.0 + at as f64 * 66.0, row), Size::new(60.0, 29.0))
            };
            bricks::brick(painter, look, place(14.0), 1.2, Brick { material, cracked: false }, 11);
            bricks::brick(painter, look, place(54.0), 1.2, Brick { material, cracked: true }, 11);
        }
        let powers = [Power::Wide, Power::Easy, Power::Triple, Power::Catch, Power::Life];
        for (at, power) in powers.into_iter().enumerate() {
            capsule(painter, look, power, Point::new(50.0 + at as f64 * 80.0, 120.0), 1.4);
        }
        paddle(painter, look, Point::new(130.0, 200.0), 96.0, 1.4);
        ball(painter, look, Point::new(300.0, 190.0), 2.0);
    });
}
