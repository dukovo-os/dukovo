// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is offered after a window was snapped: in every zone of the
//! layout that is free, a tile for each window that is not snapped, to
//! press or choose by the keys (ADR 0727).
//!
//! A tile's picture is a plain plate with the window's icon, and over it
//! lies the small picture of the window where [`Offers::picture_places`]
//! says ([`crate::copies`]). A private window's keeps to the plate. The
//! tiles' look and places are the frame library's
//! ([`window_frame::tiles`]).

use smithay::desktop::Window;
use smithay::utils::{Logical, Point, Rectangle};
use window_frame::tiles::{self, Face, Fit, Grid};
use window_frame::{Canvas, Rect, Zoom, panel};

use crate::look::Dress;
use crate::picker::neighbor;
use crate::picture::Picture;
use crate::scene::Over;
use crate::windows::elevated;
use crate::windows::layouts::Offered;
use crate::windows::zones::{Arrow, Zone};

/// What a tile says for a window without a title.
const UNTITLED: &str = "Window";

/// The box of tiles of one free zone.
#[derive(Debug)]
struct Boxed {
    zone: Zone,
    /// The zone's area, and the box's corner on the desktop.
    area: Rectangle<i32, Logical>,
    at: Point<i32, Logical>,
    fit: Fit,
    grid: Grid,
}

/// A window that is offered.
#[derive(Debug)]
struct Listed {
    window: Window,
    title: String,
    elevated: bool,
}

/// A tile as the screen reader is told of it: its window, the window's
/// title, the tile's area and whether it is the chosen one.
pub type ReadTile<'a> = (&'a Window, &'a str, Rectangle<i32, Logical>, bool);

/// What the tiles say of the windows `listed`.
fn faces(listed: &[Listed]) -> Vec<Face<'_>> {
    listed.iter().map(|listed| Face { title: &listed.title, elevated: listed.elevated }).collect()
}

/// The offer that shows.
#[derive(Debug)]
pub struct Offers {
    /// The zones of the layout the offer is of.
    layout: Vec<Zone>,
    listed: Vec<Listed>,
    boxes: Vec<Boxed>,
    /// Which tile the pointer or the keys are on, counting through the
    /// boxes.
    chosen: usize,
    /// Where the picture of all boxes begins, and how large it is.
    around: Rectangle<i32, Logical>,
    zoom: Zoom,
    picture: Picture,
}

impl Offers {
    /// The offer of `offered`, on a screen at `zoom`. `None` if no zone
    /// has room for a tile.
    pub fn new(dress: &Dress, offered: &Offered<'_>, zoom: Zoom) -> Option<Offers> {
        let listed: Vec<Listed> = offered
            .others
            .iter()
            .map(|framed| {
                let title = framed.title();
                let title = if title.is_empty() { UNTITLED } else { title };
                let elevated = elevated(&framed.window);
                Listed { window: framed.window.clone(), title: title.to_owned(), elevated }
            })
            .collect();
        let (theme, letters) = (&dress.theme, &*dress.letters);
        let faces = faces(&listed);
        let boxed = |(zone, area): &(Zone, Rectangle<i32, Logical>)| {
            let fit = tiles::fit(theme, letters, (area.size.w, area.size.h), listed.len())?;
            let grid = tiles::grid(theme, letters, fit, &faces);
            let at = area.loc + Point::from((area.size.w - grid.size.0, area.size.h - grid.size.1));
            let at = area.loc + (at - area.loc).to_f64().downscale(2.0).to_i32_round();
            Some(Boxed { zone: *zone, area: *area, at, fit, grid })
        };
        let boxes: Vec<Boxed> = offered.free.iter().filter_map(boxed).collect();
        let box_area = |boxed: &Boxed| Rectangle::new(boxed.at, boxed.grid.size.into());
        let around = boxes.iter().map(box_area).reduce(Rectangle::merge)?;
        let (layout, picture) = (offered.layout.clone(), Picture::default());
        let mut offers = Offers { layout, listed, boxes, chosen: 0, around, zoom, picture };
        offers.draw(dress);
        Some(offers)
    }

    /// The box and the place in it of the tile `index`.
    fn tile(&self, index: usize) -> Option<(&Boxed, usize)> {
        let mut before = 0;
        for boxed in &self.boxes {
            if index < before + boxed.fit.count {
                return Some((boxed, index - before));
            }
            before += boxed.fit.count;
        }
        None
    }

    fn count(&self) -> usize {
        self.boxes.iter().map(|boxed| boxed.fit.count).sum()
    }

    /// Every tile's place on the desktop, box after box.
    fn rects(&self) -> Vec<Rect> {
        let tiles = |boxed: &Boxed| {
            let at = boxed.at;
            boxed.grid.tiles.iter().map(move |tile| tile.rect.moved(at.x, at.y)).collect::<Vec<_>>()
        };
        self.boxes.iter().flat_map(tiles).collect()
    }

    fn draw(&mut self, dress: &Dress) {
        let (letters, number) = (&*dress.letters, self.zoom.number());
        let theme = dress.theme.zoomed(self.zoom);
        let scaled = |points: i32| (f64::from(points) * number).round() as i32;
        let size = (scaled(self.around.size.w), scaled(self.around.size.h));
        let faces = faces(&self.listed);
        let (boxes, around, chosen) = (&self.boxes, self.around, self.chosen);
        let draw = |canvas: &mut Canvas<'_>| {
            canvas.clear();
            let mut before = 0;
            for boxed in boxes {
                let width = scaled(boxed.fit.width);
                let grid = tiles::grid(&theme, letters, Fit { width, ..boxed.fit }, &faces);
                let from = boxed.at - around.loc;
                let at = (scaled(from.x), scaled(from.y));
                let lit = chosen.checked_sub(before).filter(|lit| *lit < boxed.fit.count);
                tiles::draw(&theme, letters, (at, &grid), &faces, lit, canvas);
                before += boxed.fit.count;
            }
        };
        self.picture.draw(self.zoom, panel::bounds(&theme, size), draw);
    }

    /// The offer's picture, and where it lies.
    pub fn over(&self) -> Over<'_> {
        Over { at: self.around.loc, picture: &self.picture }
    }

    /// The area of the desktop the boxes lie in.
    pub fn over_area(&self) -> Rectangle<i32, Logical> {
        self.around
    }

    /// The zones of the layout the offer is of.
    pub fn layout(&self) -> &[Zone] {
        &self.layout
    }

    /// The windows that are offered.
    pub fn listed(&self) -> impl Iterator<Item = &Window> {
        self.listed.iter().map(|listed| &listed.window)
    }

    /// Where each window's small picture goes on the desktop, in every
    /// box.
    pub fn picture_places(&self) -> Vec<(Window, Rectangle<i32, Logical>)> {
        let of_box = |boxed: &Boxed| {
            let at = boxed.at;
            let place = move |(tile, listed): (&tiles::Tile, &Listed)| {
                let rect = tile.picture.moved(at.x, at.y);
                let size = (rect.w, rect.h).into();
                (listed.window.clone(), Rectangle::new((rect.x, rect.y).into(), size))
            };
            boxed.grid.tiles.iter().zip(&self.listed).map(place).collect::<Vec<_>>()
        };
        self.boxes.iter().flat_map(of_box).collect()
    }

    /// The window of the tile `index`, its zone, and a place in that
    /// zone's area.
    pub fn choice(&self, index: usize) -> Option<(&Window, Zone, Point<f64, Logical>)> {
        let (boxed, at) = self.tile(index)?;
        let area = boxed.area.to_f64();
        let middle = area.loc + area.size.downscale(2.0).to_point();
        Some((&self.listed.get(at)?.window, boxed.zone, middle))
    }

    /// The tile the pointer or the keys are on.
    pub fn chosen(&self) -> usize {
        self.chosen
    }

    /// The zone of the chosen tile's box, and the tiles of that box.
    pub fn read(&self) -> Option<(Zone, Vec<ReadTile<'_>>)> {
        let (boxed, chosen) = self.tile(self.chosen)?;
        let tiles = boxed.grid.tiles.iter().zip(&self.listed).enumerate();
        let rows = tiles.map(|(at, (tile, listed))| {
            let rect = tile.rect.moved(boxed.at.x, boxed.at.y);
            let size = (rect.w, rect.h).into();
            let area = Rectangle::new((rect.x, rect.y).into(), size);
            (&listed.window, listed.title.as_str(), area, at == chosen)
        });
        Some((boxed.zone, rows.collect()))
    }

    /// The tile at the place `at` of the desktop.
    pub fn tile_at(&self, at: Point<f64, Logical>) -> Option<usize> {
        let place = at.to_i32_floor::<i32>();
        self.rects().iter().position(|rect| rect.contains(place.x, place.y))
    }

    /// Has the tile `index` be the chosen one. Returns whether it was
    /// another.
    pub fn choose(&mut self, dress: &Dress, index: usize) -> bool {
        if index == self.chosen || index >= self.count() {
            return false;
        }
        self.chosen = index;
        self.draw(dress);
        true
    }

    /// Chooses the next tile, or the one before for `back`, going
    /// round.
    pub fn step(&mut self, dress: &Dress, back: bool) {
        let count = self.count().max(1);
        let next = if back { self.chosen + count - 1 } else { self.chosen + 1 };
        self.choose(dress, next % count);
    }

    /// Chooses the tile next to the chosen one in the direction
    /// `arrow`.
    pub fn arrow(&mut self, dress: &Dress, arrow: Arrow) {
        let next = neighbor(&self.rects(), self.chosen, arrow);
        self.choose(dress, next);
    }
}
