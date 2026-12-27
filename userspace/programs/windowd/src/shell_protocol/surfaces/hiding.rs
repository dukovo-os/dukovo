// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A panel that slides off its edge while nobody needs it, and back, as
//! desktopd's taskbar does where the person has it hide (`set_auto_hide`,
//! ADR 1202).
//!
//! [`Shell::settle_hiding`] looks, whenever something happened on the
//! desktop, at what each such panel is needed for ([`Need`]), and
//! [`Shell::step_hiding`] moves it with the frames that are drawn
//! ([`Hiding`]). Nothing is due while a panel rests where it is, away or
//! not. A panel that does not come is under a window that fills its screen,
//! or a button is held; one that does not go is needed still.

use smithay::desktop::PopupManager;
use smithay::utils::{Logical, Point, Rectangle};
use window_protocols::shell::Layer;

use super::place::Edge;
use super::{Panel, Surfaces};
use crate::shell::Shell;

/// How long a panel takes to slide off the screen or back, in nanoseconds.
const WAY_NS: u64 = 150_000_000;

/// How long the pointer rests at the edge before the panel comes, in
/// nanoseconds: one that only passes brings nothing.
const REST_NS: u64 = 100_000_000;

/// How long a panel stays that nobody needs any more, in nanoseconds: a
/// pointer that slipped off it is back by then.
const LINGER_NS: u64 = 300_000_000;

/// How many points at the edge bring the panel back.
const STRIP: f64 = 2.0;

/// What a panel is needed for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Need {
    /// Nothing.
    None,
    /// The pointer is at its edge.
    Edge,
    /// It is to show, as every panel is that does not hide.
    #[default]
    Shows,
}

/// How far a panel is off its edge.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hiding {
    need: Need,
    /// Whether it is away, or on its way there.
    away: bool,
    /// How much of its way off the screen it has gone, of 1.
    gone: f64,
    /// When it was last moved, while it moves.
    moved_ns: Option<u64>,
    /// Since when it has been needed otherwise than it lies, once a step
    /// saw that.
    since_ns: Option<u64>,
}

impl Hiding {
    /// It is needed for `need`.
    fn needed(&mut self, need: Need) {
        if self.need != need {
            (self.need, self.since_ns) = (need, None);
        }
    }

    /// How long what it is needed for must hold before it turns around, if
    /// it is to.
    fn turns_after(&self) -> Option<u64> {
        match (self.away, self.need) {
            (true, Need::Shows) => Some(0),
            (true, Need::Edge) => Some(REST_NS),
            (false, Need::None) => Some(LINGER_NS),
            _ => None,
        }
    }

    /// When it is to turn around, on the monotonic clock: at once to begin
    /// to count.
    fn due(&self) -> Option<u64> {
        let after = self.turns_after()?;
        Some(self.since_ns.map_or(0, |since| since.saturating_add(after)))
    }

    /// It is `now_ns`: it turns around if that is due, and is as far as it
    /// is by now, or at its end at once if `still`. Returns whether it moved
    /// or is to.
    fn step(&mut self, now_ns: u64, still: bool) -> bool {
        if let Some(after) = self.turns_after() {
            let since = *self.since_ns.get_or_insert(now_ns);
            if now_ns.saturating_sub(since) >= after {
                (self.away, self.since_ns) = (!self.away, None);
                self.moved_ns = Some(now_ns);
            }
        }
        let Some(before) = self.moved_ns else { return false };
        let by = if still { 1.0 } else { now_ns.saturating_sub(before) as f64 / WAY_NS as f64 };
        let (by, end) = if self.away { (by, 1.0) } else { (-by, 0.0) };
        self.gone = (self.gone + by).clamp(0.0, 1.0);
        self.moved_ns = (self.gone != end).then_some(now_ns);
        true
    }

    /// Whether nothing of it is on the screen.
    pub fn is_away(&self) -> bool {
        self.gone >= 1.0
    }

    /// How far off the screen a panel is that is `length` long that way: it
    /// sets out and arrives gently.
    fn offset(&self, length: i32) -> i32 {
        let share = self.gone * self.gone * (3.0 - 2.0 * self.gone);
        (share * f64::from(length)).round() as i32
    }
}

/// The strip of `screen` at `edge` that brings a panel back.
fn strip_holds(screen: Rectangle<i32, Logical>, edge: Edge, at: Point<f64, Logical>) -> bool {
    let screen = screen.to_f64();
    let from = match edge {
        Edge::Top => at.y - screen.loc.y,
        Edge::Bottom => screen.loc.y + screen.size.h - at.y,
        Edge::Left => at.x - screen.loc.x,
        Edge::Right => screen.loc.x + screen.size.w - at.x,
    };
    screen.contains(at) && from <= STRIP
}

impl Panel {
    /// How far it has slid off its edge.
    pub(super) fn slid(&self) -> Point<i32, Logical> {
        let (lies, place) = self.drawn_for();
        let size = place.size;
        match lies.lies_along() {
            Some(Edge::Top) => (0, -self.hiding.offset(size.h)).into(),
            Some(Edge::Bottom) => (0, self.hiding.offset(size.h)).into(),
            Some(Edge::Left) => (-self.hiding.offset(size.w), 0).into(),
            Some(Edge::Right) => (self.hiding.offset(size.w), 0).into(),
            None => Point::default(),
        }
    }
}

impl Surfaces {
    /// Whether `panel` is a surface over its screen's others that the
    /// person is with: what a panel that hides opened keeps that one there.
    /// The panel of a switch between the windows is there for a moment, and
    /// brings nothing with it.
    fn is_with(&self, panel: &Panel, pointer: Point<f64, Logical>) -> bool {
        let stays = panel.now.dismiss && !panel.dismissed;
        panel.layer == Layer::Top
            && panel.mapped
            && !panel.switches
            && (stays || self.keys.are_for(&panel.surface) || panel.under(pointer).is_some())
    }

    /// When a panel that hides is to turn around, on the monotonic clock.
    pub fn hiding_due(&self) -> Option<u64> {
        self.panels.iter().filter_map(|panel| panel.hiding.due()).min()
    }
}

impl Shell {
    /// Looks at what each panel that hides is needed for, while a button of
    /// the pointer is `held` or none is.
    pub fn settle_hiding(&mut self, held: bool) {
        let Some(pointer) = self.seat.get_pointer() else { return };
        let at = pointer.current_location();
        let needs: Vec<Need> = self
            .desktopd
            .surfaces
            .panels
            .iter()
            .map(|panel| self.need_of(panel, at, held))
            .collect();
        for (panel, need) in self.desktopd.surfaces.panels.iter_mut().zip(needs) {
            panel.hiding.needed(need);
        }
    }

    /// What `panel` is needed for, with the pointer at `at`.
    fn need_of(&self, panel: &Panel, at: Point<f64, Logical>, held: bool) -> Need {
        let Some(edge) = panel.now.lies_along().filter(|_| panel.now.hides && panel.mapped) else {
            return Need::Shows;
        };
        // It would be under the window that fills the screen.
        if self.windows.over_panels(&panel.screen.name()) > 0 {
            return Need::None;
        }
        let surfaces = &self.desktopd.surfaces;
        let beside = |other: &Panel| other.screen == panel.screen && surfaces.is_with(other, at);
        let away = panel.hiding.away;
        let shows = surfaces.keys.are_for(&panel.surface)
            || PopupManager::popups_for_surface(&panel.surface).next().is_some()
            || surfaces.panels.iter().any(beside)
            // A drag that began on it may leave it.
            || !away && (held || panel.under(at).is_some());
        let screen = self.windows.space.output_geometry(&panel.screen);
        if shows {
            Need::Shows
        } else if !held && screen.is_some_and(|screen| strip_holds(screen, edge, at)) {
            Need::Edge
        } else {
            Need::None
        }
    }

    /// It is `now_ns`: the panels that slide are as far as they are by now.
    /// Returns whether one moved or is to, and is due another frame.
    pub fn step_hiding(&mut self, now_ns: u64) -> bool {
        let still = self.windows.still;
        let mut moves = false;
        for panel in &mut self.desktopd.surfaces.panels {
            moves |= panel.hiding.step(now_ns, still);
        }
        // What is under the pointer, and who is seen, may be another.
        self.changed.windows |= moves;
        moves
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    #[test]
    fn a_panel_goes_once_nobody_needs_it_for_a_moment_and_rests_away() {
        let mut hiding = Hiding::default();
        assert_eq!(hiding.due(), None);
        hiding.needed(Need::None);
        assert_eq!(hiding.due(), Some(0), "the next step begins to count");
        assert!(!hiding.step(1000 * MS, false));
        assert_eq!(hiding.due(), Some(1300 * MS));
        assert!(!hiding.step(1299 * MS, false));
        assert!(hiding.step(1300 * MS, false));
        assert!(hiding.step(1375 * MS, false));
        assert_eq!((hiding.offset(40), hiding.is_away()), (20, false));
        assert!(hiding.step(1450 * MS, false));
        assert_eq!((hiding.offset(40), hiding.is_away()), (40, true));
        assert_eq!(hiding.due(), None);
        assert!(!hiding.step(2000 * MS, false), "no frame is asked for while it rests");
    }

    #[test]
    fn a_pointer_that_passes_the_edge_brings_nothing_and_one_that_rests_does() {
        let away = Hiding { need: Need::None, away: true, gone: 1.0, ..Hiding::default() };
        let mut hiding = away;
        hiding.needed(Need::Edge);
        hiding.step(1000 * MS, false);
        hiding.needed(Need::None);
        assert!(!hiding.step(1200 * MS, false) && hiding.is_away());
        hiding.needed(Need::Edge);
        assert!(!hiding.step(2000 * MS, false));
        assert_eq!(hiding.due(), Some(2100 * MS));
        hiding.step(2100 * MS, false);
        hiding.step(2250 * MS, false);
        assert_eq!(hiding.offset(40), 0);
    }

    #[test]
    fn a_panel_that_is_needed_on_its_way_off_turns_around_where_it_is() {
        let going = Hiding { away: true, moved_ns: Some(0), ..Hiding::default() };
        let mut hiding = Hiding { need: Need::None, ..going };
        hiding.step(75 * MS, false);
        assert_eq!(hiding.offset(40), 20);
        hiding.needed(Need::Shows);
        hiding.step(75 * MS, false);
        assert_eq!(hiding.offset(40), 20);
        hiding.step(150 * MS, false);
        assert_eq!((hiding.offset(40), hiding.due()), (0, None));
    }

    #[test]
    fn a_panel_moves_at_once_where_nothing_moves() {
        let mut hiding = Hiding { need: Need::None, away: false, ..Hiding::default() };
        hiding.step(0, true);
        hiding.step(LINGER_NS, true);
        assert!(hiding.is_away());
    }

    #[test]
    fn two_points_at_the_edge_are_its_strip() {
        let screen = Rectangle::new((100, 0).into(), (1000, 600).into());
        let holds = |edge, x: f64, y: f64| strip_holds(screen, edge, (x, y).into());
        assert!(holds(Edge::Bottom, 500.0, 598.5) && !holds(Edge::Bottom, 500.0, 597.0));
        assert!(holds(Edge::Top, 500.0, 1.0) && !holds(Edge::Top, 500.0, 3.0));
        assert!(holds(Edge::Left, 101.0, 300.0) && !holds(Edge::Left, 99.0, 300.0));
        assert!(holds(Edge::Right, 1099.0, 300.0) && !holds(Edge::Right, 1090.0, 300.0));
    }
}
