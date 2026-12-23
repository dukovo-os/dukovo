// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the screens are on the desktop (windowd.json(5), SCREENS,
//! ADR 0725), for the window server, which puts them there, and Settings,
//! which shows them and writes where the person dragged them.
//!
//! A screen's area of the desktop is its mode's size, turned as its
//! picture is and divided by its scale. Where the areas are is the
//! person's to say, in a layout for the set of screens there are; for a
//! set with no layout they are side by side in the display layer's order,
//! their tops level. A layout must leave the desktop in one piece and no
//! place on two screens, or the pointer could not reach a screen, or a
//! window would show twice.

use std::collections::BTreeMap;

/// How far a screen's picture is turned, clockwise, for a monitor that
/// stands turned as far the other way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Turn {
    /// Not at all.
    #[default]
    None,
    /// By 90 degrees.
    Quarter,
    /// By 180 degrees.
    Half,
    /// By 270 degrees.
    ThreeQuarters,
}

impl Turn {
    /// Every turn, from none.
    pub const ALL: [Turn; 4] = [Turn::None, Turn::Quarter, Turn::Half, Turn::ThreeQuarters];

    /// The turn by `degrees`, if a screen can be turned so.
    #[must_use]
    pub fn of_degrees(degrees: u64) -> Option<Turn> {
        Turn::ALL.into_iter().find(|turn| u64::from(turn.degrees()) == degrees)
    }

    /// As the file has it.
    #[must_use]
    pub fn degrees(self) -> u32 {
        match self {
            Turn::None => 0,
            Turn::Quarter => 90,
            Turn::Half => 180,
            Turn::ThreeQuarters => 270,
        }
    }

    /// Whether the picture's width is the screen's height.
    #[must_use]
    pub fn sideways(self) -> bool {
        matches!(self, Turn::Quarter | Turn::ThreeQuarters)
    }
}

/// The mode a screen is set to: its size in pixels and, if the person
/// names one, its frames a second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModeSet {
    /// The width and the height.
    pub size: (u32, u32),
    /// The frames a second, to the nearest whole number.
    pub hz: Option<u32>,
}

impl ModeSet {
    /// The mode `text` names: `1920x1080` or `1920x1080@60`.
    #[must_use]
    pub fn of(text: &str) -> Option<ModeSet> {
        let (size, hz) = match text.split_once('@') {
            Some((size, hz)) => (size, Some(hz)),
            None => (text, None),
        };
        let (width, height) = size.split_once('x')?;
        let number = |digits: &str| {
            let plain = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
            digits.parse::<u32>().ok().filter(|number| plain && *number > 0)
        };
        let hz = match hz {
            Some(hz) => Some(number(hz)?),
            None => None,
        };
        Some(ModeSet { size: (number(width)?, number(height)?), hz })
    }

    /// Which of `modes`, each its width, height and frames in a thousand
    /// seconds, this names: of its size, and at the rate nearest the one it
    /// names, or the fastest if it names none. Of two as good, the one the
    /// monitor lists first.
    #[must_use]
    pub fn among(self, modes: impl IntoIterator<Item = (u32, u32, u32)>) -> Option<usize> {
        let sized = modes.into_iter().enumerate();
        let sized = sized.filter(|(_, (width, height, _))| (*width, *height) == self.size);
        match self.hz {
            Some(hz) => {
                let wanted = hz.saturating_mul(1000);
                sized
                    .filter(|(_, (.., rate))| rate.abs_diff(wanted) <= 500)
                    .min_by_key(|(_, (.., rate))| rate.abs_diff(wanted))
            }
            None => sized.min_by_key(|(_, (.., rate))| std::cmp::Reverse(*rate)),
        }
        .map(|(at, _)| at)
    }
}

impl std::fmt::Display for ModeSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}x{}", self.size.0, self.size.1)?;
        self.hz.map_or(Ok(()), |hz| write!(f, "@{hz}"))
    }
}

/// The size of the area of the desktop a screen shows in a mode of `mode`
/// pixels, turned by `turn` and at the scale `scale`: no pixel of the
/// screen is left without a place on the desktop.
#[must_use]
pub fn area(mode: (u32, u32), turn: Turn, scale: f64) -> (i32, i32) {
    let (width, height) = if turn.sideways() { (mode.1, mode.0) } else { mode };
    // A screen is far smaller than an i32 holds, and a float past it
    // saturates.
    let points = |pixels: u32| (f64::from(pixels) / scale).ceil() as i32;
    (points(width), points(height))
}

/// An area of the desktop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    /// The column of its left edge.
    pub x: i32,
    /// The row of its top edge.
    pub y: i32,
    /// Its width.
    pub width: i32,
    /// Its height.
    pub height: i32,
}

impl Area {
    /// The column after its last.
    #[must_use]
    pub fn right(self) -> i32 {
        self.x.saturating_add(self.width)
    }

    /// The row after its last.
    #[must_use]
    pub fn bottom(self) -> i32 {
        self.y.saturating_add(self.height)
    }

    /// Whether it and `other` have a place in common.
    #[must_use]
    pub fn overlaps(self, other: Area) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    /// Whether it and `other` share a length of an edge, which the pointer
    /// crosses from one to the other.
    #[must_use]
    pub fn touches(self, other: Area) -> bool {
        let across = self.x.max(other.x) < self.right().min(other.right());
        let down = self.y.max(other.y) < self.bottom().min(other.bottom());
        let side_by_side = self.right() == other.x || other.right() == self.x;
        let stacked = self.bottom() == other.y || other.bottom() == self.y;
        (side_by_side && down) || (stacked && across)
    }
}

/// The places of a set of screens: for each, by its name or its monitor,
/// where its corner is on the desktop.
pub type Places = BTreeMap<String, (i32, i32)>;

/// Lays the layout `places` over `layouts`: it takes the place of the one
/// for the same screens, and is one more otherwise.
pub fn lay_layout(layouts: &mut Vec<Places>, places: Places) {
    match layouts.iter_mut().find(|layout| layout.keys().eq(places.keys())) {
        Some(layout) => *layout = places,
        None => layouts.push(places),
    }
}

/// A screen the desktop shows on, as a layout looks at it.
#[derive(Clone, Copy, Debug)]
pub struct Shown<'a> {
    /// Its name, as programs are told it.
    pub name: &'a str,
    /// Its monitor's maker and model, or nothing if it has neither.
    pub monitor: &'a str,
    /// The size of its area of the desktop.
    pub size: (i32, i32),
}

/// Why the layout for a set of screens is not used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unused {
    /// A place would be on two screens.
    Overlap,
    /// A screen would touch no other along an edge.
    Apart,
}

impl std::fmt::Display for Unused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Unused::Overlap => "puts one screen over another",
            Unused::Apart => "leaves a gap between the screens",
        })
    }
}

/// Where each of `shown` is: by the layout of `layouts` that is for
/// exactly these screens, each by its name or else by its monitor, or side
/// by side with no such layout. A layout that cannot be used is said why,
/// and the screens are side by side.
#[must_use]
pub fn places(shown: &[Shown<'_>], layouts: &[Places]) -> (Vec<Area>, Option<Unused>) {
    let laid = layouts.iter().find_map(|layout| by_layout(shown, layout));
    let unused = laid.as_ref().and_then(|areas| check(areas).err());
    match laid {
        Some(areas) if unused.is_none() => (areas, None),
        _ => {
            let mut left = 0;
            let beside = shown.iter().map(|screen| {
                let (width, height) = screen.size;
                let area = Area { x: left, y: 0, width, height };
                left = area.right();
                area
            });
            (beside.collect(), unused)
        }
    }
}

/// The areas `layout` gives `shown`, if it is for exactly them.
#[must_use]
pub fn by_layout(shown: &[Shown<'_>], layout: &Places) -> Option<Vec<Area>> {
    if layout.len() != shown.len() {
        return None;
    }
    let mut keys: Vec<&str> = Vec::new();
    let mut areas = Vec::new();
    for screen in shown {
        let key = [screen.name, screen.monitor]
            .into_iter()
            .find(|key| !key.is_empty() && layout.contains_key(*key))?;
        // Two monitors of one model are told apart by their names alone.
        if keys.contains(&key) {
            return None;
        }
        keys.push(key);
        let ((x, y), (width, height)) = (layout[key], screen.size);
        areas.push(Area { x, y, width, height });
    }
    Some(areas)
}

/// Whether the desktop of `areas` is in one piece with no place on two
/// screens.
///
/// # Errors
///
/// What is wrong with it.
pub fn check(areas: &[Area]) -> Result<(), Unused> {
    for (at, a) in areas.iter().enumerate() {
        if areas[at + 1..].iter().any(|b| a.overlaps(*b)) {
            return Err(Unused::Overlap);
        }
    }
    // The screens that are reached from the first, edge by edge.
    let mut reached = vec![false; areas.len()];
    let mut next = vec![0];
    while let Some(at) = next.pop() {
        if at >= areas.len() || std::mem::replace(&mut reached[at], true) {
            continue;
        }
        let beside = |to: &usize| !reached[*to] && areas[at].touches(areas[*to]);
        next.extend((0..areas.len()).filter(beside));
    }
    if reached.contains(&false) { Err(Unused::Apart) } else { Ok(()) }
}

/// The key of the entry of `screens` that a change of a screen is written
/// into: the monitor's, which goes with it to any socket, unless
/// `name_sets` it, as the entry by the screen's name is then read over the
/// monitor's, or the monitor says no maker and model.
#[must_use]
pub fn entry_key<'a>(name: &'a str, monitor: &'a str, name_sets: bool) -> &'a str {
    if name_sets || monitor.is_empty() { name } else { monitor }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: i32, height: i32) -> Area {
        Area { x, y, width, height }
    }

    #[test]
    fn a_mode_is_a_size_and_perhaps_a_rate() {
        assert_eq!(ModeSet::of("1920x1080"), Some(ModeSet { size: (1920, 1080), hz: None }));
        assert_eq!(ModeSet::of("1280x800@75"), Some(ModeSet { size: (1280, 800), hz: Some(75) }));
        for text in ["", "1920", "1920x", "x1080", "0x600", "800x600@", "800x600@0", "+8x6"] {
            assert_eq!(ModeSet::of(text), None, "{text}");
        }
    }

    #[test]
    fn of_two_modes_as_good_the_one_listed_first_is_meant() {
        let modes = [(640, 480, 60_000), (640, 480, 75_000), (640, 480, 75_000)];
        assert_eq!(ModeSet::of("640x480").unwrap().among(modes), Some(1));
        assert_eq!(ModeSet::of("640x480@60").unwrap().among(modes), Some(0));
        assert_eq!(ModeSet::of("640x480@75").unwrap().among(modes), Some(1));
        assert_eq!(ModeSet::of("800x600").unwrap().among(modes), None);
    }

    #[test]
    fn a_turn_is_written_as_its_degrees() {
        for turn in Turn::ALL {
            assert_eq!(Turn::of_degrees(turn.degrees().into()), Some(turn));
        }
        assert_eq!(Turn::of_degrees(45), None);
    }

    #[test]
    fn a_layout_is_good_in_one_piece_with_no_overlap() {
        let first = rect(0, 0, 800, 600);
        assert_eq!(check(&[first, rect(800, 599, 800, 600)]), Ok(()));
        assert_eq!(check(&[first, rect(799, 0, 800, 600)]), Err(Unused::Overlap));
        assert_eq!(check(&[first, rect(800, 600, 800, 600)]), Err(Unused::Apart));
        assert_eq!(check(&[]), Ok(()));
    }

    #[test]
    fn a_screen_s_entry_is_its_monitor_s_unless_the_name_s_says_the_key() {
        assert_eq!(entry_key("a/0", "DEL One", false), "DEL One");
        assert_eq!(entry_key("a/0", "DEL One", true), "a/0");
        assert_eq!(entry_key("a/0", "", false), "a/0");
    }
}
