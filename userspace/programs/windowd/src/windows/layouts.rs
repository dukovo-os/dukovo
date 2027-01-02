// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The layouts windows snap into: which zones make each up, which a
//! screen offers, and what a choice of one does (ADR 0727).
//!
//! A [`Layout`] is zones ([`super::zones`]) with the splits it means.
//! The picker and the snap bar show them, a choice of a zone there has
//! the desktop's splits be the layout's ([`Windows::snap_in`]), and the
//! zones left free are what the other windows are offered for
//! ([`Windows::offered`]).

use smithay::desktop::Window;
use smithay::utils::{Logical, Point, Rectangle, Size};
use window_frame::picker::Part;
use window_frame::{Button, Shape};

use super::zones::{Fills, Level, Place, Side, Splits, WHOLE, Zone, unit};
use super::{Framed, Restore, Windows};

/// The narrowest work area, in points, that offers three columns.
const COLUMNS_FROM: i32 = 1920;

/// The narrowest work area that offers a quarter, a half and a quarter.
const MIDDLE_FROM: i32 = 2560;

const HALVES: [Zone; 2] = [Zone::Half(Side::Left), Zone::Half(Side::Right)];

const COLUMNS: [Zone; 3] =
    [Zone::Third(Place::Left), Zone::Third(Place::Middle), Zone::Third(Place::Right)];

const QUARTERS: [Zone; 4] = [
    Zone::Quarter(Side::Left, Level::Upper),
    Zone::Quarter(Side::Right, Level::Upper),
    Zone::Quarter(Side::Left, Level::Lower),
    Zone::Quarter(Side::Right, Level::Lower),
];

/// One large on the left and two stacked on the right.
const STACKED: [Zone; 3] = [
    Zone::Half(Side::Left),
    Zone::Quarter(Side::Right, Level::Upper),
    Zone::Quarter(Side::Right, Level::Lower),
];

/// A layout of a screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Two halves.
    Halves,
    /// Two thirds and one third.
    TwoThirds,
    /// Three columns.
    Columns,
    /// Four quarters.
    Quarters,
    /// One large and two stacked beside it.
    Stacked,
    /// A quarter, a half and a quarter.
    Middle,
}

impl Layout {
    /// The six, in the order they are shown.
    pub const ALL: [Layout; 6] = [
        Layout::Halves,
        Layout::TwoThirds,
        Layout::Columns,
        Layout::Quarters,
        Layout::Stacked,
        Layout::Middle,
    ];

    /// Its zones, in the order their numbers go.
    pub fn zones(self) -> &'static [Zone] {
        match self {
            Layout::Halves | Layout::TwoThirds => &HALVES,
            Layout::Columns | Layout::Middle => &COLUMNS,
            Layout::Quarters => &QUARTERS,
            Layout::Stacked => &STACKED,
        }
    }

    /// The splits of a desktop that has `now` once the layout is chosen
    /// there: those its zones meet at are the layout's.
    pub fn splits(self, now: Splits) -> Splits {
        let [across, left, right] = now.shares();
        let [first, second] = Splits::default().columns();
        let half = WHOLE / 2;
        let sides = match self {
            Layout::Halves => [half, left, right],
            Layout::TwoThirds => [second, left, right],
            Layout::Quarters => [half, half, half],
            Layout::Stacked => [half, left, half],
            Layout::Columns | Layout::Middle => [across, left, right],
        };
        let columns = match self {
            Layout::Columns => [first, second],
            Layout::Middle => [WHOLE / 4, WHOLE - WHOLE / 4],
            _ => now.columns(),
        };
        Splits::of_shares(sides).and_then(|splits| splits.with_columns(columns)).unwrap_or(now)
    }

    /// Where its zones lie, as shares of a screen, for its picture.
    pub fn parts(self) -> Vec<Part> {
        let splits = self.splits(Splits::default());
        let part = |zone: &Zone| {
            let area = splits.area(unit(), *zone);
            let (left, top) = (area.loc.x, area.loc.y);
            Part { left, top, right: left + area.size.w, bottom: top + area.size.h }
        };
        self.zones().iter().map(part).collect()
    }

    /// The layouts a screen whose work area is `work` points large
    /// offers. A screen that is taller than wide is too narrow for
    /// columns and thirds.
    pub fn offered(work: Size<i32, Logical>) -> Vec<Layout> {
        let upright = work.h > work.w;
        let fits = |layout: &Layout| match layout {
            Layout::Halves | Layout::Quarters | Layout::Stacked => true,
            Layout::TwoThirds => !upright,
            Layout::Columns => !upright && work.w >= COLUMNS_FROM,
            Layout::Middle => !upright && work.w >= MIDDLE_FROM,
        };
        Layout::ALL.into_iter().filter(fits).collect()
    }
}

/// The zones that are offered beside a window snapped to `zone` with no
/// layout chosen, as by an arrow key or a drag to an edge, while `taken`
/// are those of the windows that are snapped.
fn around(zone: Zone, taken: &[Zone], splits: Splits) -> &'static [Zone] {
    match zone {
        Zone::Half(_) => &HALVES,
        Zone::Third(_) => &COLUMNS,
        Zone::Quarter(side, _) => {
            // The other side whole, while nothing lies in it, beside the
            // two parts of this side.
            let other = if side == Side::Left { Side::Right } else { Side::Left };
            if taken.iter().any(|taken| splits.overlaps(*taken, Zone::Half(other))) {
                &QUARTERS
            } else if side == Side::Left {
                &MIRRORED
            } else {
                &STACKED
            }
        }
    }
}

/// Two stacked on the left and one large on the right.
const MIRRORED: [Zone; 3] = [
    Zone::Half(Side::Right),
    Zone::Quarter(Side::Left, Level::Upper),
    Zone::Quarter(Side::Left, Level::Lower),
];

/// What is offered after a window was snapped.
#[derive(Debug)]
pub struct Offered<'a> {
    /// The desktop it is offered on: its screen's name, and the number that
    /// stays the desktop's own ([`super::desks::Row::numbers`]).
    pub desk: (String, u32),
    /// The zones of the layout.
    pub layout: Vec<Zone>,
    /// Those nothing lies in, with their areas.
    pub free: Vec<(Zone, Rectangle<i32, Logical>)>,
    /// The windows that are not snapped, the one that last had the
    /// keyboard first.
    pub others: Vec<&'a Framed>,
}

impl Windows {
    /// What is offered after `window` was snapped, in the layout of the
    /// zones `layout`, or in the one its zone suggests: the zones none
    /// of the snapped windows of its screen's desktop lies in, and the
    /// windows of that desktop that are not snapped. `None` with no free
    /// zone or no such window.
    pub fn offered(&self, window: &Window, layout: Option<&[Zone]>) -> Option<Offered<'_>> {
        let snapped = self.framed(window)?;
        let (name, desk) = (&snapped.screen, snapped.desk);
        let work =
            self.screens().iter().find(|(other, _)| other == name).map(|on| self.work_of(on))?;
        let here = |framed: &&Framed| framed.screen == *name && framed.desk == desk;
        let shows = |framed: &Framed| !framed.minimized && !framed.behind && !framed.full;
        let taken = |framed: &Framed| framed.zone.filter(|_| shows(framed));
        let zones: Vec<Zone> = self.framed.iter().filter(here).filter_map(taken).collect();
        let splits = self.splits_of(name, desk);
        let layout = match layout {
            Some(layout) => layout.to_vec(),
            None => around(snapped.zone?, &zones, splits).to_vec(),
        };
        let free = splits.free(&layout, &zones);
        let free: Vec<_> = free.into_iter().map(|zone| (zone, splits.area(work, zone))).collect();
        let mut others = self.by_use();
        others.retain(|framed| here(framed) && taken(framed).is_none() && !framed.full);
        let desk = (name.clone(), *self.row(name).numbers().get(desk)?);
        let any = !free.is_empty() && !others.is_empty();
        any.then_some(Offered { desk, layout, free, others })
    }

    /// The area `zone` of `layout` has on the screen named `screen`, on
    /// the desktop that shows there.
    pub fn area_in(
        &self,
        screen: &str,
        layout: Layout,
        zone: Zone,
    ) -> Option<Rectangle<i32, Logical>> {
        let on = self.screens().into_iter().find(|(name, _)| name == screen)?;
        let splits = self.splits_of(screen, self.row(screen).shown());
        Some(layout.splits(splits).area(self.work_of(&on), zone))
    }

    /// Snaps `window`, or the window it is fastened to, to `zone` of
    /// `layout` on the screen named `screen`: the desktop's splits are
    /// the layout's from then on, and the windows snapped there follow,
    /// as when an edge is dragged. A full-screen window stays that.
    pub fn snap_in(&mut self, window: &Window, screen: &str, layout: Layout, zone: Zone) {
        let window = self.holder(window);
        let Some(index) = self.framed.iter().position(|framed| framed.window == window) else {
            return;
        };
        let Some(on) = self.screens().into_iter().find(|(name, _)| name == screen) else { return };
        let framed = &self.framed[index];
        if framed.full {
            return;
        }
        let desk = if framed.screen == screen { framed.desk } else { self.row(screen).shown() };
        let splits = layout.splits(self.splits_of(screen, desk));
        self.desks.splits.insert((screen.to_owned(), desk), splits);
        self.follow_splits(screen, desk, Some(index));
        self.snap_on(index, &on, zone);
        self.enter_group(index);
    }

    /// The window that the picker of layouts shows for when the keys ask
    /// for it of `window`, and what it shows under: the maximize button
    /// of its frame, or the middle of the frame's top for a frame with no
    /// button. `None` for a window that is full screen, which snaps
    /// nowhere.
    pub fn picker_anchor(&self, window: &Window) -> Option<(Window, Rectangle<i32, Logical>)> {
        let window = self.holder(window);
        let framed = self.framed(&window)?;
        if framed.fills() == Fills::Screen {
            return None;
        }
        let button = framed.layout.button(Button::Maximize);
        let has = matches!(framed.layout.shape, Shape::Normal | Shape::Maximized) && button.w > 0;
        let anchor = if has {
            let at = framed.at + Point::from((button.x, button.y));
            Rectangle::new(at, (button.w, button.h).into())
        } else {
            let at = framed.at + Point::from((framed.frame().size.w / 2, 0));
            Rectangle::new(at, (0, 0).into())
        };
        Some((window, anchor))
    }

    /// `window`, which was snapped by a drag, goes back to where `was`
    /// says when it is restored.
    pub fn restores_from(&mut self, window: &Window, was: Restore) {
        if let Some(framed) = self.framed_mut(window) {
            framed.restore = was;
        }
    }

    /// Has the windows snapped on the desktop at `desk` of the screen
    /// named `screen`, all but the one at `but`, fill their zones as the
    /// splits are now.
    pub(super) fn follow_splits(&mut self, screen: &str, desk: usize, but: Option<usize>) {
        let Some(on) = self.screens().into_iter().find(|(name, _)| name == screen) else { return };
        for index in 0..self.framed.len() {
            let framed = &self.framed[index];
            let here = framed.screen == screen && framed.desk == desk && !framed.full;
            if let Some(zone) = framed.zone.filter(|_| here && Some(index) != but) {
                self.snap_on(index, &on, zone);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offered(width: i32, height: i32) -> Vec<Layout> {
        Layout::offered((width, height).into())
    }

    #[test]
    fn a_screen_offers_more_layouts_the_wider_it_is() {
        use Layout::{Columns, Halves, Quarters, Stacked, TwoThirds};
        assert_eq!(offered(1024, 768), [Halves, TwoThirds, Quarters, Stacked]);
        assert_eq!(offered(1919, 1080), [Halves, TwoThirds, Quarters, Stacked]);
        assert_eq!(offered(1920, 1080), [Halves, TwoThirds, Columns, Quarters, Stacked]);
        assert_eq!(offered(2559, 1440), [Halves, TwoThirds, Columns, Quarters, Stacked]);
        assert_eq!(offered(2560, 1440), Layout::ALL);
    }

    #[test]
    fn a_screen_taller_than_wide_offers_halves_quarters_and_one_large_with_two() {
        use Layout::{Halves, Quarters, Stacked};
        assert_eq!(offered(1440, 2560), [Halves, Quarters, Stacked]);
        assert_eq!(offered(2560, 2600), [Halves, Quarters, Stacked]);
    }

    fn widths(layout: Layout, screen: i32) -> Vec<i32> {
        let splits = layout.splits(Splits::default());
        let area = Rectangle::from_size(Size::from((screen, 1200)));
        layout.zones().iter().map(|zone| splits.area(area, *zone).size.w).collect()
    }

    #[test]
    fn each_layout_means_its_own_splits() {
        assert_eq!(widths(Layout::Halves, 2400), [1200, 1200]);
        assert_eq!(widths(Layout::TwoThirds, 2400), [1600, 800]);
        assert_eq!(widths(Layout::Columns, 2400), [800, 800, 800]);
        assert_eq!(widths(Layout::Quarters, 2400), [1200; 4]);
        assert_eq!(widths(Layout::Stacked, 2400), [1200; 3]);
        assert_eq!(widths(Layout::Middle, 2400), [600, 1200, 600]);
    }

    #[test]
    fn a_layout_leaves_the_splits_its_zones_do_not_meet_at() {
        let now = Layout::Middle.splits(Layout::TwoThirds.splits(Splits::default()));
        assert_eq!(now.shares()[0], Splits::default().columns()[1]);
        assert_eq!(now.columns(), [WHOLE / 4, 3 * WHOLE / 4]);
    }

    #[test]
    fn no_two_zones_of_a_layout_overlap_and_together_they_fill_the_screen() {
        for layout in Layout::ALL {
            let parts = layout.parts();
            let area =
                |part: &Part| i64::from(part.right - part.left) * i64::from(part.bottom - part.top);
            assert_eq!(parts.iter().map(area).sum::<i64>(), WHOLE * WHOLE, "{layout:?}");
            let splits = layout.splits(Splits::default());
            for (at, one) in layout.zones().iter().enumerate() {
                let others = &layout.zones()[at + 1..];
                assert!(others.iter().all(|other| !splits.overlaps(*one, *other)), "{layout:?}");
            }
        }
    }

    #[test]
    fn a_snap_with_no_layout_chosen_offers_what_its_zone_suggests() {
        let splits = Splits::default();
        let upper = Zone::Quarter(Side::Left, Level::Upper);
        assert_eq!(around(HALVES[0], &[HALVES[0]], splits), HALVES);
        assert_eq!(around(COLUMNS[1], &[COLUMNS[1]], splits), COLUMNS);
        assert_eq!(around(upper, &[upper], splits), MIRRORED);
        assert_eq!(around(upper, &[upper, QUARTERS[1]], splits), QUARTERS);
        assert_eq!(around(QUARTERS[3], &[QUARTERS[3]], splits), STACKED);
    }
}
