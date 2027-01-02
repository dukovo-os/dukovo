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
//!
//! A panel that comes, grows or goes to another edge may lie where the title
//! bar of a window is that fills nothing, and the person could not take hold
//! of it any more. Such a window goes into what is left, by the least way,
//! and back to where it was when there is room again, unless the person put
//! it elsewhere since ([`Aside`]). It is at its new place at once, as the
//! windows are that fill the work area.

use smithay::utils::{Logical, Point, Rectangle, Size};
use window_frame::{Layout, Shape};

use super::zones::Fills;
use super::{Framed, Screen, Windows};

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

/// Where a window was before a panel of its screen came where its title bar
/// was. While it is where that put it, the next change is reckoned from here:
/// a taskbar that goes from edge to edge and back has every window where it
/// was.
#[derive(Clone, Copy, Debug)]
pub(super) struct Aside {
    /// The screen's area, and its work area then.
    screen: Rectangle<i32, Logical>,
    work: Rectangle<i32, Logical>,
    /// The box of its frame then.
    frame: Rectangle<i32, Logical>,
    /// The box it was given.
    put: Rectangle<i32, Logical>,
}

/// Where something of a window lies along its frame, or the room of a screen
/// along the same direction: from where, and how long.
type Span = (i32, i32);

/// Where a frame `length` long goes along one direction that is `at` there,
/// and how long it is then, as the room `was` becomes `left`: where it is,
/// unless one of its `parts` was within that room and is no more. Then all of
/// it goes into what is left, and is no longer than that.
fn along(at: i32, length: i32, parts: [Span; 2], was: Span, left: Span) -> (i32, i32) {
    let within = |(from, long): Span, (start, room): Span| {
        at + from >= start && at + from + long <= start + room
    };
    if !parts.into_iter().any(|part| within(part, was) && !within(part, left)) {
        return (at, length);
    }
    let length = length.min(left.1);
    (at.clamp(left.0, left.0 + left.1 - length), length)
}

/// Where the buttons of a frame that is `width` wide lie along it, by where
/// they do in `layout`, whose frame may have another width: they are at the
/// same end.
fn buttons_along(layout: &Layout, width: i32) -> Span {
    let shown = || layout.buttons.iter().filter(|button| button.w > 0);
    let from = shown().map(|button| button.x).min().unwrap_or(0);
    let to = shown().map(|button| button.x + button.w).max().unwrap_or(0);
    let at_the_end = from * 2 > layout.frame.w;
    (if at_the_end { from + width - layout.frame.w } else { from }, to - from)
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
    /// what is left, and any other window moves only if its title bar or
    /// its buttons are not in it any more, or if it had moved for that and
    /// has room again. Returns whether that is a change.
    pub fn reserve(&mut self, screen: &str, reserved: Reserved) -> bool {
        if self.reserved_on(screen) == reserved {
            return false;
        }
        let screens = self.screens();
        let on = screens.iter().find(|(name, _)| name == screen);
        let was = on.map(|on| self.work_of(on));
        if reserved == Reserved::default() {
            self.reserved.remove(screen);
        } else {
            self.reserved.insert(screen.to_owned(), reserved);
        }
        let (Some(on), Some(was)) = (on, was) else { return true };
        for index in 0..self.framed.len() {
            let its = super::most_of(&screens, Windows::on(&self.framed[index]));
            if its.is_some_and(|its| its.0 == on.0) {
                self.keep_to(index, on, was);
            }
        }
        true
    }

    /// The screens there are are those named `screens`: what was kept of
    /// any other is not.
    pub fn keep_reserved(&mut self, screens: &[String]) {
        self.reserved.retain(|name, _| screens.contains(name));
    }

    /// Has the window at `index` keep to the work area of `screen`, the
    /// screen it is on, which was `was` until now.
    fn keep_to(&mut self, index: usize, screen: &Screen, was: Rectangle<i32, Logical>) {
        let framed = &self.framed[index];
        // One that is fastened to another goes where that does.
        if framed.fastened() {
            return;
        }
        if framed.fills() == Fills::Nothing {
            let here = framed.frame();
            let to = self.step_aside(index, here, screen, was);
            if to.size != here.size {
                self.framed[index].ask_for(&self.dress.theme, to.size);
            }
            if to.loc != here.loc {
                self.place(index, Some(to.loc));
                self.put(index);
            }
            return;
        }
        // Where it goes when it fills nothing any more is in reach too.
        if let Some(back) = framed.back {
            let to = self.step_aside(index, Rectangle::new(back.at, back.frame), screen, was);
            self.framed[index].back = Some(super::Back { at: to.loc, frame: to.size });
        } else if let Some(at) = framed.restore.at {
            let own = Size::from((framed.layout.frame.w, framed.layout.frame.h));
            let frame = framed.restore.frame;
            let here = Rectangle::new(at, frame.unwrap_or(own));
            let to = self.step_aside(index, here, screen, was);
            let restore = &mut self.framed[index].restore;
            restore.at = Some(to.loc);
            // A size that its program is to choose stays that.
            restore.frame = if to.size == here.size { frame } else { Some(to.size) };
        }
        if !self.framed[index].full {
            self.refit(index, screen.1);
            self.put(index);
        }
    }

    /// The box that the frame of the window at `index` is to have on
    /// `screen`, whose work area was `was` until now: `here`, which it has or
    /// will have once it fills nothing any more, or the nearest in what is
    /// left if its title bar or its buttons are not in that. A window that
    /// the person has not moved since that first happened is reckoned from
    /// where it was then ([`Aside`]).
    fn step_aside(
        &mut self,
        index: usize,
        here: Rectangle<i32, Logical>,
        screen: &Screen,
        was: Rectangle<i32, Logical>,
    ) -> Rectangle<i32, Logical> {
        let (left, framed) = (self.work_of(screen), &self.framed[index]);
        let aside = framed.aside.filter(|it| it.screen == screen.1 && it.put.loc == here.loc);
        let mut from =
            aside.unwrap_or(Aside { screen: screen.1, work: was, frame: here, put: here });
        if from.put.size == from.frame.size {
            // Nobody made it smaller: its size is its program's.
            from.frame.size = here.size;
        }
        if left.contains_rect(from.work) {
            // It has all the room again that it had where it was.
            self.framed[index].aside = None;
            return from.frame;
        }
        let Rectangle { loc: at, size } = from.frame;
        let buttons = buttons_along(&framed.layout, size.w);
        let bar = (0, self.dress.theme.bar);
        let across = |area: Rectangle<i32, Logical>| (area.loc.x, area.size.w);
        let down = |area: Rectangle<i32, Logical>| (area.loc.y, area.size.h);
        let (was, parts) = (from.work, [(0, size.w), buttons]);
        let (x, w) = along(at.x, size.w, parts, across(was), across(left));
        let (y, h) = along(at.y, size.h, [bar, bar], down(was), down(left));
        // Of one that hung over an edge of the screen some stays in reach.
        let to = Rectangle::new(self.reachable_on(left, (x, y).into(), w), (w, h).into());
        self.framed[index].aside = (to != from.frame).then_some(Aside { put: to, ..from });
        to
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

impl Framed {
    /// Asks the program of the window, which fills nothing, to draw it for a
    /// frame of `size`, or as near to that as its limits let.
    fn ask_for(&self, theme: &window_frame::Theme, size: Size<i32, Logical>) {
        let Some(toplevel) = self.window.toplevel() else { return };
        let bar = super::TitleBar::of(&self.window).told();
        let inner = self.size_in(theme, Shape::Normal, bar, size);
        toplevel.with_pending_state(|state| state.size = Some(inner));
        toplevel.send_pending_configure();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_goes_into_what_is_left_only_for_a_part_that_was_in_it_and_is_no_more() {
        let (bar, buttons) = ((0, 300), (200, 100));
        let goes = |at, was, left| along(at, 300, [bar, buttons], was, left);
        // Free of what came, or away from it.
        assert_eq!(goes(100, (0, 1000), (48, 952)), (100, 300));
        // The bar's beginning, or its end, would be hidden.
        assert_eq!(goes(10, (0, 1000), (48, 952)), (48, 300));
        assert_eq!(goes(700, (0, 1000), (0, 952)), (652, 300));
        // It hung over the edge before, and its buttons are where they were.
        assert_eq!(goes(-100, (0, 1000), (48, 952)), (-100, 300));
        // There its buttons would be hidden.
        assert_eq!(goes(-160, (0, 1000), (48, 952)), (48, 300));
        // It is larger than what is left.
        assert_eq!(goes(10, (0, 400), (150, 250)), (150, 250));
    }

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
