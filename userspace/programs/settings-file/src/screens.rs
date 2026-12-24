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
//!
//! A layout has corners and no sizes, so a screen whose scale, mode or turn
//! changes would leave a gap or stand over another. Whoever changes one of
//! these writes the layout with it: [`kept`] has the areas the screens then
//! have, and [`layout_kept`] the layout.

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

    /// Whether it is wholly left of `other`, right of it, above it and below
    /// it. Of one that it touches it is one of these, and of one that it
    /// overlaps none.
    fn sides_of(self, other: Area) -> [bool; 4] {
        [
            self.right() <= other.x,
            self.x >= other.right(),
            self.bottom() <= other.y,
            self.y >= other.bottom(),
        ]
    }

    /// It on a desktop whose corner goes from `was` to `is`.
    fn with_corner(self, was: (i32, i32), is: (i32, i32)) -> Area {
        let to = |at: i32, was: i32, is: i32| at.saturating_sub(was).saturating_add(is);
        Area { x: to(self.x, was.0, is.0), y: to(self.y, was.1, is.1), ..self }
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

/// What `layout` has the place of `screen` by: its name, or else its monitor.
fn key_in<'a>(layout: &Places, screen: &Shown<'a>) -> Option<&'a str> {
    let named = [screen.name, screen.monitor].into_iter();
    named.filter(|key| !key.is_empty()).find(|key| layout.contains_key(*key))
}

/// The layout for `shown` once the one at `changed` has an area of the size
/// `size` there, as after another scale, mode or turn of it: that of
/// `layouts` which is in use for them, with the screens as [`kept`] puts them.
/// None where none is in use, as the screens are side by side then at any
/// size, and none where it stays as it is.
#[must_use]
pub fn layout_kept(
    shown: &[Shown<'_>],
    layouts: &[Places],
    changed: usize,
    size: (i32, i32),
) -> Option<Places> {
    let fits = |layout| Some((layout, by_layout(shown, layout)?));
    let (layout, before): (&Places, Vec<Area>) = layouts.iter().find_map(fits)?;
    check(&before).ok()?;
    let areas = shown.iter().zip(kept(&before, changed, size));
    let corner = |(screen, area): (&Shown<'_>, Area)| {
        Some((key_in(layout, screen)?.to_owned(), (area.x, area.y)))
    };
    let after: Places = areas.filter_map(corner).collect();
    (after != *layout).then_some(after)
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
        let key = key_in(layout, screen)?;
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

/// Where the screens that stood as `before` stand once the one at `changed`
/// has the size `size`, as after another scale, mode or turn of it. `before`
/// is good ([`check`]), and so is what comes back, in the same order.
///
/// The others move up to its edges, so that they stand to each other as they
/// did: each on the side it was on of each screen that it touched, with level
/// tops, level bottoms or level sides as they were. Where that cannot be had
/// for all of them, a screen keeps as much of it as there is a place for. The
/// corner of the whole desktop stays where it was.
#[must_use]
pub fn kept(before: &[Area], changed: usize, size: (i32, i32)) -> Vec<Area> {
    let corner = corner_of(before);
    // From 0, 0 on the sums below stay far from what an i32 holds, wherever
    // the person's file has the screens.
    let before: Vec<Area> = before.iter().map(|area| area.with_corner(corner, (0, 0))).collect();
    let mut after = before.clone();
    if let Some(changed) = after.get_mut(changed) {
        (changed.width, changed.height) = size;
    }
    // The screens that have their place, in the order in which the edges lead
    // to them from the one that changed.
    let mut placed = vec![changed];
    let mut from = 0;
    while let Some((&beside, was)) = placed.get(from).and_then(|at| Some((at, before.get(*at)?))) {
        from += 1;
        for (at, area) in before.iter().enumerate() {
            if placed.contains(&at) || !was.touches(*area) {
                continue;
            }
            let others: Vec<(Area, Area)> =
                placed.iter().map(|&other| (before[other], after[other])).collect();
            after[at] = nearest(*area, moved_up(*area, *was, after[beside]), &others);
            placed.push(at);
        }
    }
    let now = corner_of(&after);
    after.into_iter().map(|area| area.with_corner(now, corner)).collect()
}

/// The column of the leftmost edge of `areas`, and the row of the topmost.
fn corner_of(areas: &[Area]) -> (i32, i32) {
    let least = |edge: fn(&Area) -> i32| areas.iter().map(edge).min().unwrap_or(0);
    (least(|area| area.x), least(|area| area.y))
}

/// Where `area` goes with a screen it touches, which stood at `was` and
/// stands at `is`: against the same side of it.
fn moved_up(area: Area, was: Area, is: Area) -> Area {
    let down = along((area.y, area.height), (was.y, was.height), (is.y, is.height));
    let across = along((area.x, area.width), (was.x, was.width), (is.x, is.width));
    match area.sides_of(was) {
        [true, ..] => Area { x: is.x - area.width, y: down, ..area },
        [_, true, ..] => Area { x: is.right(), y: down, ..area },
        [_, _, true, _] => Area { x: across, y: is.y - area.height, ..area },
        _ => Area { x: across, y: is.bottom(), ..area },
    }
}

/// Where an edge begins along another, which was `was` and is `is`, each its
/// beginning and its length. An edge that ended level with the other, and did
/// not begin so, still does. Any other begins as far before the other as it
/// did, or as large a share of the way along it: so a screen that gets its
/// old size back finds the others where they were.
fn along(edge: (i32, i32), was: (i32, i32), is: (i32, i32)) -> i32 {
    if edge.0 != was.0 && edge.0 + edge.1 == was.0 + was.1 {
        return is.0 + is.1 - edge.1;
    }
    if edge.0 <= was.0 {
        return is.0 - (was.0 - edge.0);
    }
    let (within, long) = (i64::from(edge.0 - was.0), i64::from(was.1));
    let share = (within * i64::from(is.1) + long / 2) / long;
    // They share one point at the least. What is left is less than a length,
    // which an i32 holds.
    is.0 + share.min(i64::from(is.1) - 1) as i32
}

/// The place for the screen that stood at `was`, among `others`, each where
/// it stood and where it stands. That is the place against one of them and
/// over none at which it touches the most of those it touched, then is on the
/// most of the sides it was on, then is nearest to `wanted`.
fn nearest(was: Area, wanted: Area, others: &[(Area, Area)]) -> Area {
    let lost = |place: Area| {
        let mut lost = (0, 0);
        for &(other_was, other_is) in others {
            let sides = was.sides_of(other_was).into_iter().zip(place.sides_of(other_is));
            let left = sides.filter(|&(before, after)| before && !after).count();
            let apart = was.touches(other_was) && (left > 0 || !place.touches(other_is));
            lost = (lost.0 + usize::from(apart), lost.1 + left);
        }
        lost
    };
    let far = |place: Area| {
        let (x, y) = (i64::from(place.x - wanted.x), i64::from(place.y - wanted.y));
        x * x + y * y
    };
    // Against each side of each, in line with an edge of any of them or as
    // far along as is wanted.
    let level = |(_, is): &(Area, Area)| {
        let columns = [is.x, is.right() - was.width, is.x - was.width, is.right()];
        let rows = [is.y, is.bottom() - was.height, is.y - was.height, is.bottom()];
        columns.into_iter().zip(rows)
    };
    let lines: Vec<(i32, i32)> =
        others.iter().flat_map(level).chain([(wanted.x, wanted.y)]).collect();
    let against = |&(_, is): &(Area, Area)| {
        let places = lines.iter().flat_map(move |&(x, y)| {
            let beside = [is.x - was.width, is.right()].map(|x| Area { x, y, ..was });
            let stacked = [is.y - was.height, is.bottom()].map(|y| Area { x, y, ..was });
            beside.into_iter().chain(stacked)
        });
        places.filter(move |place| place.touches(is))
    };
    let free = |place: &Area| !others.iter().any(|(_, is)| is.overlaps(*place));
    let places = [wanted].into_iter().chain(others.iter().flat_map(against)).filter(free);
    // Beside the screen that reaches furthest to the right there is always a
    // place.
    places.min_by_key(|&place| (lost(place), far(place))).unwrap_or(wanted)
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

    /// [`kept`], which is good whatever it is asked.
    fn keeps(before: &[Area], changed: usize, size: (i32, i32)) -> Vec<Area> {
        assert_eq!(check(before), Ok(()), "{before:?}");
        let after = kept(before, changed, size);
        assert_eq!(check(&after), Ok(()), "{before:?}, {changed} at {size:?}: {after:?}");
        assert_eq!((after[changed].width, after[changed].height), size);
        after
    }

    #[test]
    fn a_screen_that_was_dragged_to_the_left_stays_there_at_another_size() {
        // Screen 2 is left of screen 1, and is set to 150%.
        let before = [rect(2560, 0, 1920, 1080), rect(0, 0, 2560, 1440)];
        let after = keeps(&before, 1, area((2560, 1440), Turn::None, 1.5));
        assert_eq!(after, [rect(1707, 0, 1920, 1080), rect(0, 0, 1707, 960)]);
        assert_eq!(keeps(&after, 1, (2560, 1440)), before);
        // The one on the right leaves the other where it is, and turned it
        // still begins there.
        assert_eq!(keeps(&before, 0, (1080, 1920)), [rect(2560, 0, 1080, 1920), before[1]]);
        // Above it, the corner of the desktop stays too.
        let above = [rect(-100, 300, 800, 600), rect(-100, -300, 800, 600)];
        let smaller = [rect(-100, 0, 800, 600), rect(-100, -300, 400, 300)];
        assert_eq!(keeps(&above, 1, (400, 300)), smaller);
    }

    #[test]
    fn screens_side_by_side_are_so_at_any_size_of_one() {
        let sizes = [(1920, 1080), (2560, 1440), (1280, 800)];
        let row = |sizes: [(i32, i32); 3]| {
            let shown = sizes.map(|size| Shown { name: "", monitor: "", size });
            places(&shown, &[]).0
        };
        for changed in 0..3 {
            let mut after = sizes;
            after[changed] = (1080, 1920);
            assert_eq!(keeps(&row(sizes), changed, (1080, 1920)), row(after), "{changed}");
        }
    }

    #[test]
    fn level_bottoms_stay_level_and_a_place_along_an_edge_keeps_its_share_of_it() {
        let level = [rect(0, 360, 1920, 1080), rect(1920, 0, 2560, 1440)];
        assert_eq!(
            keeps(&level, 0, (1280, 720)),
            [rect(0, 720, 1280, 720), rect(1280, 0, 2560, 1440)]
        );
        // Half the way down it, and back.
        let half = [rect(0, 0, 1920, 1080), rect(1920, 540, 2560, 1440)];
        let after = keeps(&half, 0, (1280, 720));
        assert_eq!(after, [rect(0, 0, 1280, 720), rect(1280, 360, 2560, 1440)]);
        assert_eq!(keeps(&after, 0, (1920, 1080)), half);
        // The last row of it is where they touch, however small it gets.
        let last = [rect(0, 0, 1920, 1080), rect(1920, 1079, 800, 600)];
        assert_eq!(keeps(&last, 0, (640, 360))[1], rect(640, 359, 800, 600));
    }

    #[test]
    fn two_that_touched_each_other_and_a_third_still_do() {
        // Two monitors above a laptop's screen in their middle.
        let desk = [rect(1152, 1080, 1536, 864), rect(0, 0, 1920, 1080), rect(1920, 0, 1920, 1080)];
        let larger = keeps(&desk, 0, (1920, 1080));
        assert_eq!(larger, [rect(1152, 1080, 1920, 1080), desk[1], desk[2]]);
        assert_eq!(keeps(&larger, 0, (1536, 864)), desk);
        // One that no longer reaches both is below the one it can be.
        let small = keeps(&desk, 1, (960, 540));
        assert!(small[1].right() == small[2].x && small[0].y == small[2].bottom(), "{small:?}");
    }

    #[test]
    fn four_screens_in_a_square_are_on_the_sides_they_were_when_one_is_smaller() {
        let square = [
            rect(0, 0, 1920, 1080),
            rect(1920, 0, 1920, 1080),
            rect(0, 1080, 1920, 1080),
            rect(1920, 1080, 1920, 1080),
        ];
        let after = keeps(&square, 0, (1280, 720));
        let [first, right, below, across] = after[..] else { unreachable!() };
        assert!(right.x == first.right() && below.y == first.bottom());
        assert!(across.x == below.right() && across.y == right.bottom());
        assert_eq!((right.y, across.x), (first.y, right.x));
    }

    #[test]
    fn whatever_the_screens_and_the_size_the_desktop_is_in_one_piece() {
        let sizes = [(1920, 1080), (1080, 1920), (2560, 1440), (683, 384), (3840, 1600)];
        // Each screen goes to a side of one before it, as the digits of
        // `round` say, where there is room.
        let mut kinds = 0;
        for round in 0..6000_usize {
            let mut digits = round;
            let mut next = |most: usize| {
                let digit = digits % most;
                digits /= most;
                digit
            };
            let mut screens = vec![rect(0, 0, 1920, 1080)];
            for at in 1..4 {
                let (width, height) = sizes[(round + at) % sizes.len()];
                let beside = screens[next(at) % screens.len()];
                let place = match next(4) {
                    0 => (beside.right(), beside.y),
                    1 => (beside.x - width, beside.bottom() - height),
                    2 => (beside.x + 300, beside.bottom()),
                    _ => (beside.right() - width, beside.y - height),
                };
                let place = rect(place.0, place.1, width, height);
                if !screens.iter().any(|screen| screen.overlaps(place)) {
                    screens.push(place);
                }
            }
            kinds += usize::from(screens.len() == 4);
            let changed = round % screens.len();
            for size in sizes {
                let after = keeps(&screens, changed, size);
                assert_eq!(corner_of(&after), corner_of(&screens));
                // The first that it touches is still on the same side of it.
                let beside = (0..screens.len()).find(|&at| screens[at].touches(screens[changed]));
                let beside = beside.expect("the desktop is in one piece");
                let sides = |all: &[Area]| all[beside].sides_of(all[changed]);
                let was = sides(&screens).iter().position(|side| *side).unwrap();
                assert!(sides(&after)[was], "{screens:?}, {changed} at {size:?}: {after:?}");
            }
        }
        assert!(kinds > 1000, "{kinds}");
    }

    #[test]
    fn screens_at_the_end_of_what_a_number_holds_are_kept_without_a_sum_past_it() {
        for x in [i32::MIN, i32::MAX - 4000] {
            let before = [rect(x, 0, 1920, 1080), rect(x + 1920, 0, 1920, 1080)];
            let after = keeps(&before, 0, (1280, 720));
            assert_eq!(after[1].x, x + 1280);
        }
        assert_eq!(kept(&[], 0, (800, 600)), []);
    }

    #[test]
    fn the_layout_in_use_has_the_screens_where_they_stay_and_by_the_keys_it_had() {
        let screen = |name, monitor, size| Shown { name, monitor, size };
        let shown = [screen("DP-1", "A 27", (1920, 1080)), screen("DP-2", "B 24", (1600, 900))];
        let layout = |places: &[(&str, (i32, i32))]| -> Places {
            places.iter().map(|(key, at)| ((*key).to_owned(), *at)).collect()
        };
        // The second stands left of the first, which its monitor names.
        let left = layout(&[("A 27", (1600, 0)), ("DP-2", (0, 0))]);
        let other = layout(&[("A 27", (0, 0))]);
        let layouts = [other.clone(), left.clone()];
        let smaller = layout_kept(&shown, &layouts, 1, (800, 450));
        assert_eq!(smaller, Some(layout(&[("A 27", (800, 0)), ("DP-2", (0, 0))])));
        let (areas, unused) = places(
            &[shown[0], screen("DP-2", "B 24", (800, 450))],
            &[other.clone(), smaller.unwrap()],
        );
        assert_eq!((areas[0].x, unused), (800, None));
        // The size of the one on the right moves none.
        assert_eq!(layout_kept(&shown, &layouts, 0, (960, 540)), None);
        // None is for these screens, or it is not used.
        assert_eq!(layout_kept(&shown, &[other], 1, (800, 450)), None);
        let gap = layout(&[("A 27", (1700, 0)), ("DP-2", (0, 0))]);
        assert_eq!(layout_kept(&shown, &[gap, left], 1, (800, 450)), None);
    }

    #[test]
    fn a_screen_s_entry_is_its_monitor_s_unless_the_name_s_says_the_key() {
        assert_eq!(entry_key("a/0", "DEL One", false), "DEL One");
        assert_eq!(entry_key("a/0", "DEL One", true), "a/0");
        assert_eq!(entry_key("a/0", "", false), "a/0");
    }
}
