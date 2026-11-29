// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The picker of layouts windowd shows under a window's maximize
//! button when the pointer rests on it (ADR 0727).
//!
//! A [`Picker`] is small pictures of a screen, each divided into zones;
//! the pointer chooses a zone for the window. The picker's look and
//! the zones' places in it are the frame library's
//! ([`window_frame::picker`]).

use std::convert::Infallible;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
use smithay::utils::{Logical, Point, Rectangle, Transform};
use window_frame::picker::{self, Placed, Rows};
use window_frame::{Canvas, panel};

use crate::look::Dress;
use crate::scene::Over;
use crate::tips;
use crate::windows::zones::{Level, Side, Zone};

/// A picker on the desktop.
#[derive(Debug)]
pub struct Picker {
    at: Point<i32, Logical>,
    /// What a click on the button it shows under does.
    name: &'static str,
    placed: Placed,
    /// The target the pointer is on.
    hot: Option<usize>,
    /// The picker's pixels, and where their top left corner is from
    /// the box's: the line outside the box and its shadow are pixels
    /// too.
    pixels: MemoryRenderBuffer,
    around: Point<i32, Logical>,
}

impl Picker {
    /// A picker under `button`, a button's rectangle on the desktop,
    /// with `name` over its pictures: in the middle of the button's
    /// width, or as near to that as leaves it whole on `screen`.
    pub fn new(
        dress: &Dress,
        name: &'static str,
        button: Rectangle<i32, Logical>,
        screen: Rectangle<i32, Logical>,
    ) -> Picker {
        let placed = picker::place(&dress.theme, &*dress.letters);
        let pixels = MemoryRenderBuffer::new(Fourcc::Argb8888, (1, 1), 1, Transform::Normal, None);
        let at = tips::under(placed.size, button, 0, screen);
        let mut picker = Picker { at, name, placed, hot: None, pixels, around: Point::default() };
        picker.draw(dress);
        picker
    }

    fn draw(&mut self, dress: &Dress) {
        let (name, hot) = (self.name, self.hot);
        let all = panel::bounds(&dress.theme, self.placed.size);
        self.around = Point::from((all.x, all.y));
        let mut context = self.pixels.render();
        context.resize((all.w, all.h));
        let drawn = context.draw(|pixels| {
            let canvas = &mut Canvas::over(all, pixels);
            picker::draw(&dress.theme, &*dress.letters, name, hot, canvas);
            Ok::<_, Infallible>(vec![Rectangle::from_size((all.w, all.h).into())])
        });
        let Ok(()) = drawn;
    }

    /// The picker's area of the desktop.
    pub fn area(&self) -> Rectangle<i32, Logical> {
        Rectangle::new(self.at, self.placed.size.into())
    }

    /// The picker's pixels, and where they lie on the desktop.
    pub fn over(&self) -> Over<'_> {
        Over { at: self.at + self.around, pixels: &self.pixels }
    }

    /// The target at the place `at` of the desktop.
    fn target_at(&self, at: Point<f64, Logical>) -> Option<usize> {
        let within = (at - self.at.to_f64()).to_i32_floor::<i32>();
        self.placed.target_at(within.x, within.y)
    }

    /// The zone the target at the place `at` of the desktop stands
    /// for.
    pub fn zone_at(&self, at: Point<f64, Logical>) -> Option<Zone> {
        let target = self.placed.targets[self.target_at(at)?];
        let side = if target.right { Side::Right } else { Side::Left };
        Some(match target.rows {
            Rows::Both => Zone::Half(side),
            Rows::Upper => Zone::Quarter(side, Level::Upper),
            Rows::Lower => Zone::Quarter(side, Level::Lower),
        })
    }

    /// The pointer is at the place `at` of the desktop: the target
    /// there shows so. Returns whether that is another than before.
    pub fn point(&mut self, dress: &Dress, at: Point<f64, Logical>) -> bool {
        let hot = self.target_at(at);
        if hot == self.hot {
            return false;
        }
        self.hot = hot;
        self.draw(dress);
        true
    }
}
