// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The work area of a screen: what the desktop's panels leave of it
//! (ADR 1202).
//!
//! A panel, as the taskbar, reserves rows or columns at an edge of its
//! screen ([`crate::shell_protocol::surfaces`]). The rest is the
//! screen's work area, which maximized and snapped windows fill and
//! everything windowd places keeps to. A full-screen window has the
//! whole screen, and the edges a dragged window snaps at stay the
//! screen's own. With nothing reserved the work area is the screen.

use smithay::utils::{Logical, Point, Rectangle};
use window_frame::Shape;

use super::zones::Fills;
use super::{Screen, Windows};

/// The part of a screen, in each direction, that panels may reserve at
/// the most: one in this many.
const SHARE: i32 = 3;

/// How much panels may reserve of `room`, the height or the width of a
/// screen.
pub fn most_of(room: i32) -> i32 {
    room.max(0) / SHARE
}

/// How much of a screen panels keep for themselves at each of its
/// edges, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reserved {
    /// At the top.
    pub top: i32,
    /// At the bottom.
    pub bottom: i32,
    /// At the left.
    pub left: i32,
    /// At the right.
    pub right: i32,
}

/// `first` and `second`, which lie at the two ends of a length of
/// `room`, as much of each as the share of the length has room for:
/// the first goes first.
fn shared((first, second): (i32, i32), room: i32) -> (i32, i32) {
    let most = most_of(room);
    let first = first.clamp(0, most);
    (first, second.clamp(0, most - first))
}

impl Reserved {
    /// As much of it as a screen whose area is `screen` has room for: a
    /// third of its height and a third of its width.
    pub fn on(self, screen: Rectangle<i32, Logical>) -> Reserved {
        let (top, bottom) = shared((self.top, self.bottom), screen.size.h);
        let (left, right) = shared((self.left, self.right), screen.size.w);
        Reserved { top, bottom, left, right }
    }

    /// What it leaves of `screen`, the area of a screen.
    pub fn within(self, screen: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
        let Reserved { top, bottom, left, right } = self.on(screen);
        Rectangle::new(
            screen.loc + Point::from((left, top)),
            (screen.size.w - left - right, screen.size.h - top - bottom).into(),
        )
    }
}

impl Windows {
    /// What of `screen` is left for the windows.
    pub fn work_of(&self, (name, area): &Screen) -> Rectangle<i32, Logical> {
        self.reserved.get(name).map_or(*area, |reserved| reserved.within(*area))
    }

    /// The work area of the screen whose area is `screen`.
    pub(super) fn work_in(&self, screen: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
        // With nothing reserved anywhere no screen is looked for.
        if self.reserved.is_empty() {
            return screen;
        }
        let on = self.screens().into_iter().find(|(_, area)| *area == screen);
        on.map_or(screen, |on| self.work_of(&on))
    }

    /// The work area of the screen the place `at` is on, or of the
    /// first.
    pub fn work_at(&self, at: Point<f64, Logical>) -> Rectangle<i32, Logical> {
        self.work_in(self.screen_at(at))
    }

    /// What is reserved on the screen named `screen`.
    pub fn reserved_on(&self, screen: &str) -> Reserved {
        self.reserved.get(screen).copied().unwrap_or_default()
    }

    /// The panels of the screen named `screen` keep `reserved` of it
    /// from now on. The maximized and the snapped windows there fill
    /// what is left, and any other window moves only if its title bar
    /// is out of reach in it. Returns whether that is a change.
    pub fn reserve(&mut self, screen: &str, reserved: Reserved) -> bool {
        if self.reserved_on(screen) == reserved {
            return false;
        }
        if reserved == Reserved::default() {
            self.reserved.remove(screen);
        } else {
            self.reserved.insert(screen.to_owned(), reserved);
        }
        let screens = self.screens();
        let Some(on) = screens.iter().find(|(name, _)| name == screen) else { return true };
        let work = self.work_of(on);
        for index in 0..self.framed.len() {
            let its = super::most_of(&screens, Windows::on(&self.framed[index]));
            if its.is_some_and(|its| its.0 == on.0) {
                self.keep_to(index, on, work);
            }
        }
        true
    }

    /// The screens there are are those named `screens`: what was kept of
    /// any other is not.
    pub fn keep_reserved(&mut self, screens: &[String]) {
        self.reserved.retain(|name, _| screens.contains(name));
    }

    /// Has the window at `index` keep to `work`, the work area of
    /// `screen`, the screen it is on.
    fn keep_to(&mut self, index: usize, screen: &Screen, work: Rectangle<i32, Logical>) {
        let framed = &self.framed[index];
        // An attached dialog goes where its window does.
        if framed.attached() {
            return;
        }
        if framed.fills() == Fills::Nothing {
            let at = self.reachable_on(work, framed.at, framed.layout.frame.w);
            if at != framed.at {
                self.place(index, Some(at));
                self.put(index);
            }
            return;
        }
        // Where it goes when it fills nothing any more is in reach too.
        let own = framed.layout.frame.w;
        let restored = framed.restore.at.map(|at| {
            let width = framed.restore.frame.map_or(own, |frame| frame.w);
            self.reachable_on(work, at, width)
        });
        let back = framed.back.map(|back| self.reachable_on(work, back.at, back.frame.w));
        let framed = &mut self.framed[index];
        framed.restore.at = restored;
        if let (Some(back), Some(at)) = (&mut framed.back, back) {
            back.at = at;
        }
        if !framed.full {
            self.refit(index, screen.1);
            self.put(index);
        }
    }

    /// Has the window at `index`, which fills a part of a screen, fill
    /// that part of the screen whose area is `screen`. Its frame is
    /// there at once, and its program is asked to draw it at that size.
    pub(super) fn refit(&mut self, index: usize, screen: Rectangle<i32, Logical>) {
        let theme = self.dress.theme;
        let zone = self.framed[index].zone.map(|zone| self.zone_area(index, screen, zone));
        let work = self.work_in(screen);
        let framed = &mut self.framed[index];
        let (fills, shape) = match zone {
            _ if framed.full => (screen, Shape::Full),
            Some(area) => (area, Shape::Normal),
            None => (work, Shape::Maximized),
        };
        let resized = framed.fills.size != fills.size;
        framed.fills = fills;
        if framed.layout.shape == shape {
            framed.at = framed.filled_at();
        }
        if resized && let Some(toplevel) = framed.window.toplevel() {
            let bar = super::TitleBar::of(&framed.window).told();
            let size = framed.size_in(&theme, shape, bar, fills.size);
            toplevel.with_pending_state(|state| state.size = Some(size));
            toplevel.send_pending_configure();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> Rectangle<i32, Logical> {
        Rectangle::new((100, 50).into(), (900, 600).into())
    }

    #[test]
    fn a_screen_with_nothing_reserved_is_all_work_area() {
        assert_eq!(Reserved::default().within(screen()), screen());
        let none = Rectangle::default();
        assert_eq!(Reserved { top: 40, ..Reserved::default() }.within(none), none);
    }

    #[test]
    fn what_is_reserved_at_each_edge_is_left_out() {
        let reserved = Reserved { top: 24, bottom: 48, left: 10, right: 20 };
        let left = Rectangle::new((110, 74).into(), (870, 528).into());
        assert_eq!(reserved.within(screen()), left);
    }

    #[test]
    fn at_most_a_third_of_the_screen_is_reserved_in_each_direction() {
        let greedy = Reserved { top: 150, bottom: 150, left: 0, right: i32::MAX };
        assert_eq!(greedy.on(screen()), Reserved { top: 150, bottom: 50, left: 0, right: 300 });
        let work = greedy.within(screen());
        assert_eq!((work.size.w, work.size.h), (600, 400));
    }
}
