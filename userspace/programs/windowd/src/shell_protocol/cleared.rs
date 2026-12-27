// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desk that is cleared, and back: Super+D, and desktopd's `clear`.
//!
//! Each window that shows slides past the nearest edge of its screen and
//! leaves [`EDGE`] points of itself there, so that the person sees that it is
//! not gone. It counts as minimized. A press on one of the edges, or clearing
//! the desk again while no window shows, brings all of them back over one
//! another as they were. Until then they stay out there, whatever opens
//! meanwhile: that is cleared away over them, and comes back with them. One
//! that is shown by itself, as from the taskbar, comes back alone.
//!
//! Its program draws nothing for the edge meanwhile, as for any window that
//! is minimized. Only when the desk gets another look is it asked for one
//! more picture, or the edge would show the look of before.
//!
//! No window goes out at the bottom, where the taskbar lies over it: one that
//! fills the screen would leave nothing to be seen.

use smithay::desktop::Window;
use smithay::utils::{Logical, Point, Rectangle};

use crate::motion::{Way, between};
use crate::shell::Shell;

/// How long a window takes to its edge and back, in nanoseconds: as long as
/// the desktops take to slide.
const CLEARS_NS: u64 = 200_000_000;

/// How much of a window is left at its screen's edge, in points: enough to
/// press, and little enough to leave the desktop clear.
const EDGE: i32 = 12;

/// A window that is off its place, or on its way there or back.
#[derive(Debug)]
struct Off<W> {
    window: W,
    /// How far out it was as it set off, and is to be: 1 at the edge, and 0
    /// in its place.
    from: f64,
    to: f64,
    way: Way,
    /// Whether its program is yet to draw it in the look that the desk has
    /// now.
    is_old: bool,
}

impl<W> Off<W> {
    fn out(&self) -> f64 {
        between(self.from, self.to, self.way.share())
    }

    /// Has it go out, or in, from where it is.
    fn turn(&mut self, out: bool, still: bool) {
        (self.from, self.to) = (self.out(), if out { 1.0 } else { 0.0 });
        let far = (self.to - self.from).abs();
        self.way = Way::new((CLEARS_NS as f64 * far) as u64, still);
    }
}

/// The windows that clearing the desk took off it. A window is here once, so
/// there are no more than windows.
#[derive(Debug)]
pub struct Cleared<W> {
    /// Them, from the back to the front.
    off: Vec<Off<W>>,
    /// The one that had the keyboard.
    active: Option<W>,
    /// Whether the desk was cleared since desktopd was last told.
    untold: bool,
}

impl<W> Default for Cleared<W> {
    fn default() -> Cleared<W> {
        Cleared { off: Vec::new(), active: None, untold: false }
    }
}

impl<W: Clone + PartialEq> Cleared<W> {
    /// Takes `windows`, which showed, from the back to the front, over those
    /// that are off already. `active` had the keyboard.
    pub fn take_off(&mut self, windows: Vec<W>, active: Option<W>, still: bool) {
        for window in windows {
            let known = self.off.iter().position(|off| off.window == window);
            let mut off = known.map_or_else(
                || Off { window, from: 0.0, to: 0.0, way: Way::new(0, false), is_old: false },
                |at| self.off.remove(at),
            );
            off.turn(true, still);
            self.off.push(off);
        }
        self.active = active.or_else(|| self.active.take());
        self.untold = true;
    }

    /// The desk has another look now, in which no program has drawn yet.
    pub fn look_changed(&mut self) {
        self.off.iter_mut().for_each(|off| off.is_old = true);
    }

    /// The program of `window` drew it.
    pub fn drew(&mut self, window: &W) {
        let drawn = self.off.iter_mut().find(|off| off.window == *window);
        drawn.into_iter().for_each(|off| off.is_old = false);
    }

    /// Whether the edge of `window` shows a look that the desk has no more.
    pub fn is_old(&self, window: &W) -> bool {
        self.off.iter().any(|off| off.is_old && off.window == *window)
    }

    /// The windows that are off, from the back to the front.
    pub fn windows(&self) -> impl DoubleEndedIterator<Item = &W> {
        self.off.iter().map(|off| &off.window)
    }

    /// The window that had the keyboard before the desk was cleared, once.
    fn take_active(&mut self) -> Option<W> {
        self.active.take()
    }

    /// Whether the desk was cleared since this was last asked.
    pub fn take_untold(&mut self) -> bool {
        core::mem::take(&mut self.untold)
    }

    /// Has each window go to where it belongs, by whether `minimized` says
    /// that it is still off, and lets go of those that it knows no more.
    /// Returns whether any set off.
    pub fn settle(&mut self, minimized: impl Fn(&W) -> Option<bool>, still: bool) -> bool {
        let mut sets_off = false;
        self.off.retain_mut(|off| {
            let Some(out) = minimized(&off.window) else { return false };
            if out != (off.to > 0.0) {
                off.turn(out, still);
                sets_off = true;
            }
            true
        });
        sets_off
    }

    /// Whether any window is off the desk, or on its way there.
    pub fn any_off(&self) -> bool {
        self.off.iter().any(|off| off.to > 0.0)
    }

    /// Whether any window is off its place.
    pub fn any(&self) -> bool {
        !self.off.is_empty()
    }

    /// It is `now_ns`. Returns whether any is on its way, and is due another
    /// frame.
    pub fn step(&mut self, now_ns: u64) -> bool {
        let mut moves = false;
        self.off.retain_mut(|off| {
            let over = off.way.step(now_ns);
            moves |= !over;
            !over || off.to > 0.0
        });
        moves
    }

    /// Every window is where it goes at once.
    pub fn end_motion(&mut self) {
        self.off.retain(|off| off.to > 0.0);
        for off in &mut self.off {
            (off.from, off.way) = (off.to, Way::new(0, false));
        }
    }

    /// How far out `window` is, if it is off its place: 1 at the edge.
    pub fn out(&self, window: &W) -> Option<f64> {
        self.off.iter().find(|off| off.window == *window).map(Off::out)
    }

    /// The way of `window`, while it is off its place.
    pub fn way(&self, window: &W) -> Option<&Way> {
        self.off.iter().find(|off| off.window == *window).map(|off| &off.way)
    }
}

/// How far the window whose frame is `frame` goes past the nearest edge of
/// its screen, `screen`, to leave [`EDGE`] points there: to the left, to the
/// right or up. One that shows less than that already stays.
pub fn past_the_edge(
    frame: Rectangle<i32, Logical>,
    screen: Rectangle<i32, Logical>,
) -> Point<i32, Logical> {
    let (right, bottom) = (frame.loc.x + frame.size.w, frame.loc.y + frame.size.h);
    let left = Point::from(((screen.loc.x + EDGE - right).min(0), 0));
    let to_right = Point::from(((screen.loc.x + screen.size.w - EDGE - frame.loc.x).max(0), 0));
    let up = Point::from((0, (screen.loc.y + EDGE - bottom).min(0)));
    let far = |way: &Point<i32, Logical>| way.x.abs() + way.y.abs();
    // Of two that are as near, the first: the sides before the top.
    [left, to_right, up].into_iter().min_by_key(far).unwrap_or_default()
}

impl Shell {
    /// Has the windows that show go past the edges of their screens, on every
    /// screen, or, where none shows, brings back those that did.
    pub fn clear_desk(&mut self) {
        if !self.clear_windows() {
            self.uncover_desk();
        }
    }

    /// Has the windows that show go past the edges of their screens, on every
    /// screen. Returns whether any showed.
    pub fn clear_windows(&mut self) -> bool {
        let active = self.active().cloned();
        let showed = self.windows.clear();
        if showed.is_empty() {
            return false;
        }
        self.close_popups(&showed);
        let still = self.windows.still;
        self.windows.views.cleared.take_off(showed, active, still);
        self.focus(None);
        self.changed.windows = true;
        true
    }

    /// Brings back the windows that clearing the desk took off it, over one
    /// another as they were, and the keyboard with them if they show: one of
    /// another desktop is back there.
    pub fn uncover_desk(&mut self) {
        let off: Vec<Window> = self.windows.views.cleared.windows().cloned().collect();
        if off.is_empty() {
            return;
        }
        self.windows.put_back(&off);
        let had = self.windows.views.cleared.take_active();
        // One on a desktop that does not show is seen there once that does,
        // and has no key until then.
        let had = had.filter(|window| self.windows.showing(window));
        self.focus(had.or_else(|| self.windows.next_for_keys()).as_ref());
        // The window with the keyboard came to the front for it.
        self.windows.put_back(&off);
        self.changed.windows = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    /// `a` and `b` over it, cleared off the desk and out at the edges.
    fn cleared() -> Cleared<char> {
        let mut cleared = Cleared::default();
        cleared.take_off(vec!['a', 'b'], Some('b'), false);
        assert!(cleared.step(MS * 1000) && !cleared.step(MS * 1192));
        cleared
    }

    #[test]
    fn a_window_goes_past_the_edge_that_is_nearest_and_never_the_lower_one() {
        let screen = rect(100, 0, 1000, 600);
        let goes = |frame| past_the_edge(frame, screen);
        // 12 of its points are left at the edge each time.
        assert_eq!(goes(rect(150, 200, 200, 300)), (-238, 0).into());
        assert_eq!(goes(rect(800, 200, 200, 300)), (288, 0).into());
        assert_eq!(goes(rect(400, 20, 400, 100)), (0, -108).into());
        // Near the lower edge it goes to a side all the same.
        assert_eq!(goes(rect(500, 560, 100, 300)), (-488, 0).into());
        // One that fills the screen goes up.
        assert_eq!(goes(screen), (0, -588).into());
        // One that shows less than that already stays.
        assert_eq!(goes(rect(-190, 200, 300, 300)), (0, 0).into());
    }

    #[test]
    fn a_window_takes_200_ms_to_the_edge_and_stays_there() {
        let mut cleared = Cleared::default();
        cleared.take_off(vec!['a'], None, false);
        assert_eq!(cleared.out(&'a'), Some(0.0));
        assert!(cleared.step(MS * 1000) && cleared.step(MS * 1191));
        assert!(!cleared.step(MS * 1192) && !cleared.step(MS * 9000));
        assert_eq!((cleared.out(&'a'), cleared.out(&'b')), (Some(1.0), None));
    }

    #[test]
    fn a_window_that_is_minimized_no_more_comes_back_alone_and_from_where_it_is() {
        let mut cleared = cleared();
        assert!(cleared.settle(|window| Some(*window == 'a'), false));
        assert_eq!(cleared.out(&'b'), Some(1.0));
        assert!(cleared.any_off(), "the other is off still");
        assert!(cleared.step(MS * 2000) && cleared.step(MS * 2092));
        assert!((cleared.out(&'b').unwrap() - 0.125).abs() < 1e-6);
        cleared.settle(|_| Some(true), false);
        assert!((cleared.out(&'b').unwrap() - 0.125).abs() < 1e-6);
        cleared.settle(|window| Some(*window == 'a'), false);
        cleared.step(MS * 3000);
        assert!(!cleared.step(MS * 3200));
        assert_eq!(cleared.windows().collect::<Vec<_>>(), [&'a']);
        // One that closed is let go of.
        cleared.settle(|_| None, false);
        assert_eq!(cleared.windows().count(), 0);
    }

    #[test]
    fn a_window_cleared_again_is_over_those_that_are_off_already() {
        let mut cleared = cleared();
        cleared.take_off(vec!['a', 'c'], None, false);
        assert_eq!(cleared.windows().collect::<Vec<_>>(), [&'b', &'a', &'c']);
        // Nobody had the keyboard then, so it goes to the one of before.
        assert_eq!(cleared.take_active(), Some('b'));
    }

    #[test]
    fn a_desk_whose_motion_is_ended_is_as_it_was_to_be() {
        let mut cleared = Cleared::default();
        cleared.take_off(vec!['a', 'b'], None, false);
        cleared.step(MS * 1000);
        cleared.settle(|window| Some(*window == 'a'), false);
        cleared.end_motion();
        assert_eq!((cleared.out(&'a'), cleared.out(&'b')), (Some(1.0), None));
    }

    #[test]
    fn that_the_desk_was_cleared_is_told_once() {
        let mut cleared = cleared();
        assert!(cleared.take_untold() && !cleared.take_untold());
    }
}
