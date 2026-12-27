// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A list that is recorded from other rows than before has only what is new
//! drawn, and looks as one that is drawn anew.

use std::collections::HashMap;

use dukui_render::color::Color;
use dukui_render::compose::{Composer, Mode};
use dukui_render::geometry::{Point, Rect, Size, Vector};
use dukui_render::painter::{Drawn, Painter};
use dukui_render::tiles::{CallingThread, Pixels, Renderer};

use super::*;

/// The window, and the list's view in it.
const WINDOW: (u16, u16) = (120, 140);
const AT: (f64, f64) = (10.0, 8.0);
const VIEW: (u16, u16) = (100, 120);

/// How tall a row is, and how many there are at first.
const TALL: u32 = 24;
const ROWS: u32 = 120;

/// How many rows are in view, with those that are in part.
const SHOWN: u32 = VIEW.1 as u32 / TALL + 1;

/// A list of rows that each have a color, of which it keeps what it drew.
struct Rows {
    colors: Vec<u8>,
    drawn: HashMap<u32, Drawn>,
}

impl Rows {
    fn new() -> Rows {
        Rows { colors: (0..ROWS).map(|row| (row * 37) as u8).collect(), drawn: HashMap::new() }
    }

    fn color(&mut self, row: u32, color: u8) {
        self.colors[row as usize] = color;
        self.drawn.remove(&row);
    }

    /// The rows `recorded`, those that did not change drawn again, with the
    /// view's top at `offset`.
    fn layer(&mut self, recorded: Range<u32>, offset: u32) -> ScrollLayer {
        let mut scene = Scene::new(1.0);
        let tall = f64::from(TALL);
        let size = Size::new(f64::from(VIEW.0), tall);
        let whole = Size::new(size.width, tall * f64::from(recorded.end - recorded.start));
        let mut painter = Painter::new(&mut scene, Rect::new(Point::new(0.0, 0.0), whole));
        for row in recorded.clone() {
            let place = Rect::new(Point::new(0.0, f64::from(row - recorded.start) * tall), size);
            // A line between the rows, as a list draws those of all first.
            let line = Rect::new(place.origin, Size::new(size.width, 1.0));
            painter.fill(&line, Color::rgb8(90, 90, 90));
        }
        for row in recorded.clone() {
            let corner = Point::new(0.0, f64::from(row - recorded.start) * tall);
            let last = self.drawn.get(&row);
            if last.is_some_and(|drawn| painter.draw_again(drawn, corner)) {
                continue;
            }
            let color = Color::rgb8(self.colors[row as usize], 80, 200);
            let drawn = painter.keep(Rect::new(corner, size), |painter| {
                let mark = Rect::new(corner + Vector::new(6.0, 5.0), Size::new(70.0, 12.0));
                painter.fill(&mark, color);
            });
            self.drawn.insert(row, drawn);
        }
        ScrollLayer {
            serial: 7,
            at: AT,
            size: VIEW,
            content: Arc::new(scene),
            length: self.colors.len() as u32 * TALL,
            recorded: recorded.start * TALL..recorded.end * TALL,
            scroll: Scrolled::Jumped(f64::from(offset)),
            going: None,
            offset: f64::from(offset),
            headers: Vec::new(),
            thumb: None,
            marks: Vec::new(),
            index: None,
        }
    }
}

/// A window with a list, and what it shows.
struct Shown {
    layering: Layering,
    composer: Composer,
    pixels: Vec<u8>,
}

impl Shown {
    fn new() -> Shown {
        let mut base = Scene::new(1.0);
        let all = Rect::new(Point::new(0.0, 0.0), Size::new(WINDOW.0.into(), WINDOW.1.into()));
        Painter::new(&mut base, all).fill(&all, Color::rgb8(20, 20, 30));
        Shown {
            layering: Layering::default(),
            composer: Composer::new(WINDOW.0, WINDOW.1, Arc::new(base), VIEW.1.into()),
            pixels: vec![0; usize::from(WINDOW.0) * usize::from(WINDOW.1) * 4],
        }
    }

    /// Shows `layer` in a frame. Returns what of the window it drew.
    fn show(&mut self, renderer: &Renderer, layer: ScrollLayer, mode: Mode) -> Damage {
        for change in self.layering.changes(vec![layer], Vec::new()) {
            self.composer.apply(change, 0);
        }
        let damage = self.composer.sample(0).damage;
        let stride = usize::from(WINDOW.0) * 4;
        let mut target = Pixels::new(&mut self.pixels, WINDOW.0, WINDOW.1, stride).unwrap();
        self.composer.draw(renderer, &mut target, damage.rects(), mode, &CallingThread);
        damage
    }
}

#[test]
fn rows_that_come_beside_the_view_draw_nothing_in_the_window() {
    let renderer = Renderer::new();
    let (mut rows, mut shown) = (Rows::new(), Shown::new());
    let offset = 50 * TALL;
    shown.show(&renderer, rows.layer(50..50 + SHOWN, offset), Mode::Flat);
    for recorded in [50..60, 46..60, 40..66, 42..58] {
        let damage = shown.show(&renderer, rows.layer(recorded.clone(), offset), Mode::Flat);
        assert!(damage.is_empty(), "{recorded:?}: {damage:?}");
    }
    rows.color(52, 1);
    let damage = shown.show(&renderer, rows.layer(38..58, offset), Mode::Flat);
    let row = 2 * TALL + AT.1 as u32;
    let within = |rect: &PixelRect| u32::from(rect.y) >= row && rect.bottom() <= row + TALL;
    assert!(!damage.is_empty() && damage.rects().iter().all(within), "{damage:?}");
}

#[test]
fn a_list_recorded_from_other_rows_looks_as_one_drawn_anew() {
    let renderer = Renderer::new();
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut below = |most: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % u64::from(most)) as u32
    };
    let (mut rows, mut shown) = (Rows::new(), Shown::new());
    let mut top = 50;
    for step in 0..400 {
        match below(8) {
            0..=2 => rows.color(top + below(SHOWN), below(256) as u8),
            3 => {
                let count = rows.colors.len() as u32;
                rows.color(below(count), below(256) as u8);
            }
            4 => top = (top + below(7)).saturating_sub(3).clamp(1, ROWS - SHOWN),
            5 => top = 1 + below(ROWS - SHOWN),
            // Rows come and go at the end, so that the content is longer or
            // shorter.
            6 => rows.colors.push(below(256) as u8),
            _ => {
                let last = rows.colors.len() as u32;
                if last > ROWS {
                    rows.colors.pop();
                    rows.drawn.remove(&(last - 1));
                }
            }
        }
        let count = rows.colors.len() as u32;
        let recorded = top.saturating_sub(below(9))..(top + SHOWN + below(9)).min(count);
        let offset = top * TALL + below(TALL);
        let mode = if below(3) == 0 { Mode::Flat } else { Mode::Layers };
        let layer = rows.layer(recorded, offset);
        shown.show(&renderer, layer.clone(), mode);
        let mut anew = Shown::new();
        anew.show(&renderer, layer, Mode::Flat);
        assert!(shown.pixels == anew.pixels, "step {step}, the view's top at the row {top}");
        for _ in 0..below(4) {
            shown.composer.make_next(&renderer, &CallingThread);
        }
    }
}
