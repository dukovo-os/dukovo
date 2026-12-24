// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the taskbar lies, and what opens beside it, at whatever edge of
//! the screen the person has it.

use std::cell::Cell;

use dukui::shell::{PanelPlace, ScreenId, edge};
use dukui::system;
use settings_file::desktop::Edge;

use crate::desk::Desk;
use crate::taskbar::measure::{Free, Measures};

/// The room between the taskbar and what stands beside it.
pub(super) const ROOM: u32 = 2;

thread_local! {
    /// Whether the panels read from right to left. DukUI tells that to a
    /// widget and not to a component, so the taskbar's widget notes it for
    /// what opens beside the bar, on the same thread.
    static MIRRORED: Cell<bool> = const { Cell::new(false) };
}

/// The taskbar was laid out from right to left, or not.
pub(super) fn reads(mirrored: bool) {
    MIRRORED.set(mirrored);
}

/// Whether the panels read from right to left.
pub(super) fn mirrored() -> bool {
    MIRRORED.get()
}

/// The end of the taskbar that a panel opens over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Over {
    /// The Super button.
    Orb,
    /// The notification area.
    Area,
}

/// The measures of the taskbar as the settings have it.
pub(super) fn measures(desk: &Desk) -> Measures {
    Measures::of(&desk.settings().taskbar, system::accessibility().text_size())
}

/// How much of `screen` its taskbar covers, from its edge.
pub(super) fn covered(desk: &Desk, screen: ScreenId) -> u32 {
    desk.covered(screen, system::accessibility().text_size())
}

/// What the taskbar of `screen` leaves to the windows, which the window
/// server lays the panels in: all of it where it hides.
pub(super) fn work_area(desk: &Desk, screen: ScreenId) -> Free {
    desk.work_area(screen, system::accessibility().text_size())
}

/// What there is of `screen` beside its taskbar, which one that hides shows
/// while something is open beside it.
pub(super) fn beside_bar(desk: &Desk, screen: ScreenId) -> Free {
    desk.beside_bar(screen, system::accessibility().text_size())
}

/// Where on its screen the top left corner of a panel at `place` lies, whose
/// margins count from what is `free`.
pub(super) fn corner(free: Free, place: &PanelPlace) -> (i32, i32) {
    let [top, right, bottom, left] = place.margin;
    let (width, height) = (place.size.0 as i32, place.size.1 as i32);
    let from_left = place.edges & edge::LEFT != 0;
    let from_top = place.edges & edge::TOP != 0;
    let x = if from_left { free.left + left } else { free.right - right - width };
    let y = if from_top { free.top + top } else { free.bottom - bottom - height };
    (x, y)
}

/// Along `edge` of a screen, `thick` deep, of which the windows leave
/// `reserve` free.
pub(super) fn along(at: Edge, thick: u32, reserve: u32) -> PanelPlace {
    let (edges, size) = match at {
        Edge::Bottom => (edge::LEFT | edge::RIGHT | edge::BOTTOM, (0, thick)),
        Edge::Top => (edge::LEFT | edge::RIGHT | edge::TOP, (0, thick)),
        Edge::Left => (edge::TOP | edge::BOTTOM | edge::LEFT, (thick, 0)),
        Edge::Right => (edge::TOP | edge::BOTTOM | edge::RIGHT, (thick, 0)),
    };
    PanelPlace { size, edges, margin: [0; 4], reserve }
}

/// A point that takes no room, for a screen without a taskbar: the window
/// server waits for a panel on each before it shows the desktop, and the
/// one there hears the keys.
pub(super) fn nowhere() -> PanelPlace {
    PanelPlace { size: (1, 1), edges: edge::BOTTOM, margin: [0; 4], reserve: 0 }
}

/// Beside the taskbar of `screen`, at the end `over`, `size` large and
/// `aside` from the edge of the screen that is there.
///
/// The window server lays a panel in what the taskbar keeps from the
/// windows, so that the margin counts from there. One that hides keeps
/// nothing, and is there while something is open beside it.
pub(super) fn place(
    desk: &Desk,
    screen: ScreenId,
    over: Over,
    size: (u32, u32),
    aside: u32,
) -> PanelPlace {
    place_off(desk, screen, over, size, (ROOM, aside))
}

/// As [`place`], but `room` from the taskbar.
pub(super) fn place_off(
    desk: &Desk,
    screen: ScreenId,
    over: Over,
    size: (u32, u32),
    (room, aside): (u32, u32),
) -> PanelPlace {
    let bar = &desk.settings().taskbar;
    let from_bar = room + if bar.hide { covered(desk, screen) } else { 0 };
    beside((bar.edge, mirrored()), from_bar, over, size, aside)
}

/// The end of a bar at `at` that `over` names, on a screen read from right
/// to left if `mirrored`: the row of a bar mirrors, and a column does not.
fn end_of(at: Edge, mirrored: bool, over: Over) -> Edge {
    match (at.is_side(), over, mirrored) {
        (true, Over::Orb, _) => Edge::Top,
        (true, Over::Area, _) => Edge::Bottom,
        (false, Over::Orb, false) | (false, Over::Area, true) => Edge::Left,
        (false, Over::Area, false) | (false, Over::Orb, true) => Edge::Right,
    }
}

/// How far from the end that `over` names a panel is to stand whose middle
/// is to be at `middle`, along a bar at `at` that is `long`, and which is
/// `size` large itself.
pub(super) fn over_the_point(
    at: Edge,
    over: Over,
    (middle, long): (f64, f64),
    size: (u32, u32),
) -> u32 {
    let half = f64::from(if at.is_side() { size.1 } else { size.0 }) / 2.0;
    let from_start = matches!(end_of(at, mirrored(), over), Edge::Left | Edge::Top);
    let middle = if from_start { middle } else { long - middle };
    (middle - half).round().max(f64::from(ROOM)) as u32
}

/// As [`place`], for a bar at `at`, read from right to left if `mirrored`,
/// that this is to be `from_bar` from.
fn beside(
    (at, mirrored): (Edge, bool),
    from_bar: u32,
    over: Over,
    size: (u32, u32),
    aside: u32,
) -> PanelPlace {
    let end = end_of(at, mirrored, over);
    let (mut edges, mut margin) = (0, [0; 4]);
    for (lies, room) in [(at, from_bar), (end, aside)] {
        let (bit, side) = match lies {
            Edge::Top => (edge::TOP, 0),
            Edge::Right => (edge::RIGHT, 1),
            Edge::Bottom => (edge::BOTTOM, 2),
            Edge::Left => (edge::LEFT, 3),
        };
        edges |= bit;
        // No margin is near what a number of this kind holds.
        margin[side] = room as i32;
    }
    PanelPlace { size, edges, margin, reserve: 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_opens_over_either_end_stands_beside_the_bar_at_every_edge() {
        let stands = |at, mirrored, over| {
            let PanelPlace { edges, margin, .. } = beside((at, mirrored), 2, over, (300, 200), 8);
            (edges, margin)
        };
        use Edge::{Bottom, Left, Right, Top};
        use edge::{BOTTOM, LEFT, RIGHT, TOP};
        assert_eq!(stands(Bottom, false, Over::Orb), (BOTTOM | LEFT, [0, 0, 2, 8]));
        assert_eq!(stands(Bottom, false, Over::Area), (BOTTOM | RIGHT, [0, 8, 2, 0]));
        assert_eq!(stands(Top, false, Over::Orb), (TOP | LEFT, [2, 0, 0, 8]));
        assert_eq!(stands(Top, false, Over::Area), (TOP | RIGHT, [2, 8, 0, 0]));
        assert_eq!(stands(Left, false, Over::Orb), (LEFT | TOP, [8, 0, 0, 2]));
        assert_eq!(stands(Left, false, Over::Area), (LEFT | BOTTOM, [0, 0, 8, 2]));
        assert_eq!(stands(Right, false, Over::Orb), (RIGHT | TOP, [8, 2, 0, 0]));
        assert_eq!(stands(Right, false, Over::Area), (RIGHT | BOTTOM, [0, 2, 8, 0]));
        // A row mirrors, and a column lies where it does in every language.
        assert_eq!(stands(Bottom, true, Over::Orb), (BOTTOM | RIGHT, [0, 8, 2, 0]));
        assert_eq!(stands(Bottom, true, Over::Area), (BOTTOM | LEFT, [0, 0, 2, 8]));
        assert_eq!(stands(Top, true, Over::Orb), (TOP | RIGHT, [2, 8, 0, 0]));
        assert_eq!(stands(Left, true, Over::Orb), (LEFT | TOP, [8, 0, 0, 2]));
        assert_eq!(stands(Right, true, Over::Area), (RIGHT | BOTTOM, [0, 2, 8, 0]));
    }

    #[test]
    fn a_panels_corner_counts_from_what_the_bar_leaves_free() {
        let lies = |at, mirrored, over| {
            let place = beside((at, mirrored), 2, over, (300, 200), 8);
            corner(Free::of((1280, 800), at, 40), &place)
        };
        use Edge::{Bottom, Left, Right, Top};
        assert_eq!(lies(Bottom, false, Over::Orb), (8, 558));
        assert_eq!(lies(Bottom, false, Over::Area), (972, 558));
        assert_eq!(lies(Bottom, true, Over::Orb), (972, 558));
        assert_eq!(lies(Top, false, Over::Orb), (8, 42));
        assert_eq!(lies(Left, false, Over::Orb), (42, 8));
        assert_eq!(lies(Right, false, Over::Area), (938, 592));
    }
}
