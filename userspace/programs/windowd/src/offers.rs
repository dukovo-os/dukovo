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

use std::rc::Rc;

use smithay::desktop::Window;
use smithay::utils::{Logical, Point, Rectangle};
use window_frame::tiles::{self, Face, Fit, Grid};
use window_frame::{AppIcon, Rect, Zoom, panel};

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
    /// A picture for each box: the zones may have most of the screen between
    /// them, and another choice changes one or two of the boxes.
    picture: Picture,
    /// The chosen tile that the picture has, if one of its own is, and what
    /// it was drawn with, once it was.
    drawn: Option<(Option<usize>, Dress)>,
}

impl Boxed {
    /// Draws it with the tiles that `faces` say, and with the one at `lit`
    /// the chosen one, for a screen at `zoom`, unless it looks so already.
    fn draw(&mut self, dress: &Dress, zoom: Zoom, faces: &[Face<'_>], lit: Option<usize>) {
        if self.drawn.as_ref().is_some_and(|(had, with)| *had == lit && with == dress) {
            return;
        }
        self.drawn = Some((lit, dress.clone()));
        let (theme, letters) = (dress.theme.zoomed(zoom), &*dress.letters);
        let width = (f64::from(self.fit.width) * zoom.number()).round() as i32;
        let grid = tiles::grid(&theme, letters, Fit { width, ..self.fit }, faces);
        self.picture.draw(zoom, panel::bounds(&theme, grid.size), |canvas| {
            canvas.clear();
            tiles::draw(&theme, letters, ((0, 0), &grid), faces, lit, canvas);
        });
    }
}

/// A window that is offered.
#[derive(Debug)]
struct Listed {
    window: Window,
    title: String,
    /// Its app's icon, as large as the tile's.
    icon: Option<Rc<AppIcon>>,
    elevated: bool,
}

/// A tile as the screen reader is told of it: its window, the window's
/// title, the tile's area and whether it is the chosen one.
pub type ReadTile<'a> = (&'a Window, &'a str, Rectangle<i32, Logical>, bool);

/// What the tiles say of the windows `listed`.
fn faces(listed: &[Listed]) -> Vec<Face<'_>> {
    let faces = listed.iter().map(|listed| Face {
        title: &listed.title,
        icon: listed.icon.as_deref(),
        elevated: listed.elevated,
    });
    faces.collect()
}

/// The offer that shows.
#[derive(Debug)]
pub struct Offers {
    /// The desktop it is offered on ([`Offered::desk`]).
    desk: (String, u32),
    /// The zones of the layout the offer is of.
    layout: Vec<Zone>,
    listed: Vec<Listed>,
    boxes: Vec<Boxed>,
    /// Which tile the pointer or the keys are on, counting through the
    /// boxes.
    chosen: usize,
    /// The rectangle around all boxes.
    around: Rectangle<i32, Logical>,
    zoom: Zoom,
}

impl Offers {
    /// The offer of `offered`, on a screen at `zoom`. `None` if no zone
    /// has room for a tile.
    pub fn new(dress: &Dress, offered: &Offered<'_>, zoom: Zoom) -> Option<Offers> {
        let listed: Vec<Listed> = offered
            .others
            .iter()
            .map(|framed| {
                let title = framed.title_shown();
                let title = if title.is_empty() { UNTITLED.into() } else { title };
                let icon = framed.icon_at(dress.theme.zoomed(zoom).icon_side);
                let elevated = elevated(&framed.window);
                Listed { window: framed.window.clone(), title: title.into_owned(), icon, elevated }
            })
            .collect();
        let (theme, letters) = (&dress.theme, &*dress.letters);
        let faces = faces(&listed);
        let boxed = |(zone, area): &(Zone, Rectangle<i32, Logical>)| {
            let fit = tiles::fit(theme, letters, (area.size.w, area.size.h), listed.len())?;
            let grid = tiles::grid(theme, letters, fit, &faces);
            let at = area.loc + Point::from((area.size.w - grid.size.0, area.size.h - grid.size.1));
            let at = area.loc + (at - area.loc).to_f64().downscale(2.0).to_i32_round();
            let picture = Picture::default();
            Some(Boxed { zone: *zone, area: *area, at, fit, grid, picture, drawn: None })
        };
        let boxes: Vec<Boxed> = offered.free.iter().filter_map(boxed).collect();
        let box_area = |boxed: &Boxed| Rectangle::new(boxed.at, boxed.grid.size.into());
        let around = boxes.iter().map(box_area).reduce(Rectangle::merge)?;
        let (desk, layout) = (offered.desk.clone(), offered.layout.clone());
        let mut offers = Offers { desk, layout, listed, boxes, chosen: 0, around, zoom };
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

    /// Draws the boxes that do not look as they are to.
    fn draw(&mut self, dress: &Dress) {
        let (faces, mut before) = (faces(&self.listed), 0);
        for boxed in &mut self.boxes {
            let lit = self.chosen.checked_sub(before).filter(|lit| *lit < boxed.fit.count);
            boxed.draw(dress, self.zoom, &faces, lit);
            before += boxed.fit.count;
        }
    }

    /// The picture of each box, and where it lies, from the front to the
    /// back: the shadow of one falls on those before it.
    pub fn overs(&self) -> impl Iterator<Item = Over<'_>> {
        self.boxes.iter().rev().map(|boxed| Over { at: boxed.at, picture: &boxed.picture })
    }

    /// The area of the desktop the boxes lie in.
    pub fn over_area(&self) -> Rectangle<i32, Logical> {
        self.around
    }

    /// The desktop it is offered on ([`Offered::desk`]).
    pub fn desk(&self) -> &(String, u32) {
        &self.desk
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
