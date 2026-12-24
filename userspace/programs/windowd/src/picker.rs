// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The picker of layouts windowd shows under a window's maximize button,
//! when the pointer rests on it or Super+Z is pressed (ADR 0727), and in
//! the snap bar ([`crate::snap_bar`]).
//!
//! A [`Picker`] is a small picture of each layout the screen offers
//! ([`crate::windows::layouts`]); the pointer or the keys choose a zone
//! of one. By the keys a digit chooses a layout, whose zones then show
//! their own, and a second digit the zone. The picker's look and the
//! zones' places in it are the frame library's
//! ([`window_frame::picker`]).

use input::abi::{
    KEY_1, KEY_9, KEY_DOWN, KEY_ENTER, KEY_KP1, KEY_KP2, KEY_KP3, KEY_KP4, KEY_KP5, KEY_KP6,
    KEY_KP7, KEY_KP8, KEY_KP9, KEY_KPENTER, KEY_LEFT, KEY_RIGHT, KEY_SPACE, KEY_UP,
};
use smithay::utils::{Logical, Point, Rectangle};
use window_frame::picker::{self, Menu, Numbers, Part, Placed};
use window_frame::{Rect, Zoom, panel};

use crate::look::Dress;
use crate::picture::{On, Picture};
use crate::scene::Over;
use crate::tips;
use crate::windows::layouts::Layout;
use crate::windows::zones::{Arrow, Zone};

/// How many pictures a row of the picker holds.
const COLUMNS: usize = 3;

/// How far under the top of the work area the snap bar is, in points.
const UNDER_TOP: i32 = 8;

/// The keys of the keypad's digits from 1 on.
const KEYPAD: [u16; 9] =
    [KEY_KP1, KEY_KP2, KEY_KP3, KEY_KP4, KEY_KP5, KEY_KP6, KEY_KP7, KEY_KP8, KEY_KP9];

/// The digit from 1 to 9 the key `code` types.
fn digit(code: u16) -> Option<usize> {
    if (KEY_1..=KEY_9).contains(&code) {
        return Some(usize::from(code - KEY_1) + 1);
    }
    KEYPAD.iter().position(|key| *key == code).map(|at| at + 1)
}

/// The arrow the key `code` is.
pub fn arrow_of(code: u16) -> Option<Arrow> {
    Some(match code {
        KEY_LEFT => Arrow::Left,
        KEY_RIGHT => Arrow::Right,
        KEY_UP => Arrow::Up,
        KEY_DOWN => Arrow::Down,
        _ => return None,
    })
}

/// Which of `rects` lies next to the one at `from` in the direction
/// `arrow`: the nearest whose middle is that way, one straight ahead
/// before one to the side. `from` if none is.
pub fn neighbor(rects: &[Rect], from: usize, arrow: Arrow) -> usize {
    // Twice the middle, to stay with whole numbers.
    let middle = |rect: &Rect| (2 * rect.x + rect.w, 2 * rect.y + rect.h);
    let Some((x, y)) = rects.get(from).map(middle) else { return from };
    let ahead = |rect: &Rect| {
        let (other_x, other_y) = middle(rect);
        let (along, aside) = match arrow {
            Arrow::Left => (x - other_x, y - other_y),
            Arrow::Right => (other_x - x, y - other_y),
            Arrow::Up => (y - other_y, x - other_x),
            Arrow::Down => (other_y - y, x - other_x),
        };
        (along > 0).then(|| i64::from(along) + 2 * i64::from(aside.abs()))
    };
    let nearest = rects.iter().enumerate().filter_map(|(at, rect)| Some((ahead(rect)?, at))).min();
    nearest.map_or(from, |(_, at)| at)
}

/// Where the keys are in a picker they opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Keys {
    /// The pointer opened it: there are no digits.
    No,
    /// The next digit chooses a layout.
    Layouts,
    /// The next digit chooses a zone of the layout of this index.
    Zones(usize),
}

/// What a key did to a picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pressed {
    /// The picker stays, and may show another thing.
    Stays,
    /// A zone of a layout is chosen.
    Chose(Layout, Zone),
    /// The picker is to go.
    Closes,
}

/// A zone of a picker, as the screen reader is told of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadZone {
    /// The layout it is a zone of.
    pub layout: Layout,
    /// Which zone it is.
    pub zone: Zone,
    /// Where its picture lies on the desktop.
    pub area: Rectangle<i32, Logical>,
    /// The digit that chooses it, or its layout while that is to be chosen
    /// first.
    pub digit: Option<usize>,
    /// Whether the pointer or the keys are on it.
    pub chosen: bool,
}

/// A picker on the desktop.
#[derive(Debug)]
pub struct Picker {
    at: Point<i32, Logical>,
    /// What a click on the button it shows under does, if it shows under
    /// one.
    name: Option<&'static str>,
    layouts: Vec<Layout>,
    parts: Vec<Vec<Part>>,
    columns: usize,
    placed: Placed,
    /// The target the pointer or the keys are on.
    hot: Option<usize>,
    keys: Keys,
    /// The zoom of the screen the picker shows on, and its picture
    /// for that screen's pixels.
    zoom: Zoom,
    picture: Picture,
}

impl Picker {
    fn new(
        dress: &Dress,
        name: Option<&'static str>,
        layouts: Vec<Layout>,
        columns: usize,
        zoom: Zoom,
    ) -> Picker {
        let parts: Vec<Vec<Part>> = layouts.iter().map(|layout| layout.parts()).collect();
        let menu = Menu { layouts: &parts, columns, name };
        let placed = picker::place(&dress.theme, &*dress.letters, &menu);
        let (at, picture) = (Point::default(), Picture::default());
        Picker {
            at,
            name,
            layouts,
            parts,
            columns,
            placed,
            hot: None,
            keys: Keys::No,
            zoom,
            picture,
        }
    }

    /// A picker under `button`, a button's rectangle on the desktop,
    /// with `name` over its pictures: in the middle of the button's
    /// width, or as near to that as leaves it whole on the screen, whose
    /// work area and zoom `screen` is.
    pub fn under(
        dress: &Dress,
        name: &'static str,
        button: Rectangle<i32, Logical>,
        screen: On,
    ) -> Picker {
        let layouts = Layout::offered(screen.0.size);
        let mut picker = Picker::new(dress, Some(name), layouts, COLUMNS, screen.1);
        picker.at = tips::under(picker.placed.size, button, 0, screen.0);
        picker.draw(dress);
        picker
    }

    /// The picker as the keys open it, there: with the layouts numbered
    /// and the keys on the first.
    pub fn keyed(mut self, dress: &Dress) -> Picker {
        (self.keys, self.hot) = (Keys::Layouts, Some(0));
        self.draw(dress);
        self
    }

    /// The snap bar: the layouts a screen offers in one row, a little under
    /// the top in the middle of its work area, whose zoom `screen` is too.
    pub fn row(dress: &Dress, screen: On) -> Picker {
        let (work, zoom) = screen;
        let layouts = Layout::offered(work.size);
        let columns = layouts.len();
        let mut picker = Picker::new(dress, None, layouts, columns, zoom);
        picker.at = work.loc + Point::from(((work.size.w - picker.placed.size.0) / 2, UNDER_TOP));
        picker.draw(dress);
        picker
    }

    /// Draws the picker's picture for the pixels of its screen, laid
    /// out again from the theme in those pixels.
    fn draw(&mut self, dress: &Dress) {
        let letters = &*dress.letters;
        let (zoom, theme) = (self.zoom, dress.theme.zoomed(self.zoom));
        let menu = Menu { layouts: &self.parts, columns: self.columns, name: self.name };
        let all = panel::bounds(&theme, picker::place(&theme, letters, &menu).size);
        let numbers = match self.keys {
            Keys::No => Numbers::None,
            Keys::Layouts => Numbers::Layouts,
            Keys::Zones(layout) => Numbers::Zones(layout),
        };
        let hot = self.hot;
        self.picture
            .draw(zoom, all, |canvas| picker::draw(&theme, letters, &menu, hot, numbers, canvas));
    }

    /// The picker's area of the desktop.
    pub fn area(&self) -> Rectangle<i32, Logical> {
        Rectangle::new(self.at, self.placed.size.into())
    }

    /// Has the picker's corner be at `at`.
    pub fn move_to(&mut self, at: Point<i32, Logical>) {
        self.at = at;
    }

    /// The picker's picture, and where its box lies on the desktop.
    pub fn over(&self) -> Over<'_> {
        Over { at: self.at, picture: &self.picture }
    }

    /// The target at the place `at` of the desktop.
    fn target_at(&self, at: Point<f64, Logical>) -> Option<usize> {
        let within = (at - self.at.to_f64()).to_i32_floor::<i32>();
        self.placed.target_at(within.x, within.y)
    }

    fn choice(&self, target: usize) -> Option<(Layout, Zone)> {
        let target = self.placed.targets.get(target)?;
        let layout = *self.layouts.get(target.layout)?;
        Some((layout, *layout.zones().get(target.zone)?))
    }

    /// Every zone it shows, layout after layout.
    pub fn read(&self) -> impl Iterator<Item = ReadZone> {
        self.placed.targets.iter().enumerate().filter_map(|(at, target)| {
            let (layout, zone) = self.choice(at)?;
            let rect = target.rect;
            let from = self.at + Point::from((rect.x, rect.y));
            let digit = match self.keys {
                Keys::Layouts => Some(target.layout + 1),
                Keys::Zones(layout) if layout == target.layout => Some(target.zone + 1),
                Keys::Zones(_) | Keys::No => None,
            };
            let area = Rectangle::new(from, (rect.w, rect.h).into());
            Some(ReadZone { layout, zone, area, digit, chosen: self.hot == Some(at) })
        })
    }

    /// The layout and its zone the target at the place `at` of the
    /// desktop stands for.
    pub fn zone_at(&self, at: Point<f64, Logical>) -> Option<(Layout, Zone)> {
        self.choice(self.target_at(at)?)
    }

    /// The pointer is at the place `at` of the desktop: the target
    /// there shows so. A picker the keys opened keeps their target while
    /// the pointer is on none. Returns whether it shows another than
    /// before.
    pub fn point(&mut self, dress: &Dress, at: Point<f64, Logical>) -> bool {
        let hot = self.target_at(at);
        if hot == self.hot || (hot.is_none() && self.keys != Keys::No) {
            return false;
        }
        self.hot = hot;
        self.draw(dress);
        true
    }

    /// The first target of the layout of index `layout`.
    fn first_of(&self, layout: usize) -> Option<usize> {
        self.placed.targets.iter().position(|target| target.layout == layout)
    }

    /// The key `code` went down in a picker the keys opened: the arrows
    /// move, Enter and Space choose, a digit chooses a layout and then a
    /// zone, and any other key closes.
    pub fn key(&mut self, dress: &Dress, code: u16) -> Pressed {
        let chosen = self.hot.and_then(|hot| self.choice(hot));
        if let Some(arrow) = arrow_of(code) {
            let rects: Vec<Rect> = self.placed.targets.iter().map(|target| target.rect).collect();
            let hot = neighbor(&rects, self.hot.unwrap_or(0), arrow);
            self.hot = Some(hot);
            if let Keys::Zones(_) = self.keys {
                self.keys = Keys::Zones(self.placed.targets[hot].layout);
            }
        } else if matches!(code, KEY_ENTER | KEY_KPENTER | KEY_SPACE) {
            return chosen.map_or(Pressed::Closes, |(layout, zone)| Pressed::Chose(layout, zone));
        } else {
            let Some(number) = digit(code) else { return Pressed::Closes };
            match self.keys {
                Keys::Layouts if number <= self.layouts.len() => {
                    self.keys = Keys::Zones(number - 1);
                    self.hot = self.first_of(number - 1);
                }
                Keys::Zones(layout) => {
                    let layout = self.layouts[layout];
                    let zone = layout.zones().get(number - 1);
                    return zone.map_or(Pressed::Closes, |zone| Pressed::Chose(layout, *zone));
                }
                _ => return Pressed::Closes,
            }
        }
        self.draw(dress);
        Pressed::Stays
    }
}

#[cfg(test)]
mod tests {
    use input::abi::{KEY_A, KEY_ESC};

    use super::*;
    use crate::windows::zones::{Level, Side};

    fn picker() -> (Dress, Picker) {
        let dress = Dress::default();
        let screen = (Rectangle::from_size((1024, 768).into()), Zoom::ONE);
        let button = Rectangle::new((500, 100).into(), (30, 20).into());
        let picker = Picker::under(&dress, "Maximize", button, screen).keyed(&dress);
        (dress, picker)
    }

    #[test]
    fn a_digit_chooses_a_layout_and_the_next_a_zone_of_it() {
        let (dress, mut picker) = picker();
        assert_eq!(picker.key(&dress, KEY_1 + 3), Pressed::Stays);
        let chose = picker.key(&dress, KEY_KP2);
        let upper = Zone::Quarter(Side::Right, Level::Upper);
        assert_eq!(chose, Pressed::Chose(Layout::Stacked, upper));
    }

    #[test]
    fn a_digit_that_names_nothing_and_any_other_key_close_it() {
        for keys in [&[KEY_1 + 4][..], &[KEY_1, KEY_1 + 2], &[KEY_A], &[KEY_ESC]] {
            let (dress, mut picker) = picker();
            let (last, first) = keys.split_last().unwrap();
            for key in first {
                assert_eq!(picker.key(&dress, *key), Pressed::Stays);
            }
            assert_eq!(picker.key(&dress, *last), Pressed::Closes, "{keys:?}");
        }
    }

    #[test]
    fn the_arrows_go_to_the_zone_that_way_and_enter_chooses_it() {
        let (dress, mut picker) = picker();
        let half = |side| Zone::Half(side);
        picker.key(&dress, KEY_RIGHT);
        let chose = picker.key(&dress, KEY_ENTER);
        assert_eq!(chose, Pressed::Chose(Layout::Halves, half(Side::Right)));
        picker.key(&dress, KEY_DOWN);
        let below = picker.key(&dress, KEY_SPACE);
        assert!(matches!(below, Pressed::Chose(Layout::Stacked, _)), "{below:?}");
    }

    #[test]
    fn the_neighbor_is_the_nearest_that_way_and_none_is_none() {
        let rects = [Rect::new(0, 0, 10, 10), Rect::new(20, 0, 10, 10), Rect::new(0, 20, 10, 10)];
        assert_eq!(neighbor(&rects, 0, Arrow::Right), 1);
        assert_eq!(neighbor(&rects, 0, Arrow::Down), 2);
        assert_eq!(neighbor(&rects, 0, Arrow::Left), 0);
        assert_eq!(neighbor(&rects, 2, Arrow::Up), 0);
        assert_eq!(neighbor(&rects, 9, Arrow::Up), 9);
    }

    #[test]
    fn the_snap_bar_is_one_row_at_the_top_in_the_middle_of_the_work_area() {
        let work = Rectangle::new((0, 40).into(), (1920, 1040).into());
        let bar = Picker::row(&Dress::default(), (work, Zoom::ONE));
        let area = bar.area();
        assert_eq!((area.loc.y, area.size.h), (40 + 8, 12 + 48 + 2 * 3));
        assert_eq!(area.loc.x, (1920 - area.size.w) / 2);
        assert_eq!(area.size.w, 12 + 5 * (72 + 2 * 3) + 4 * 10);
    }
}
