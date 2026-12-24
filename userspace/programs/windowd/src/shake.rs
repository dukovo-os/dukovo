// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Shaking a window: one that is dragged by its title bar and shaken from
//! side to side has the other windows of its desktop minimized, and shaken
//! again brings them back (windowd.json(5), `windows.shake`).
//!
//! A [`Shake`] is told where the pointer is and when, and says when that
//! was a shake. It knows nothing of windows; what a shake does is
//! [`Shell::shaken`]'s.

use smithay::desktop::Window;

use crate::shell::Shell;
use crate::windows::Framed;

/// How far the pointer goes sideways one way for its turn to count.
const LEAST: f64 = 40.0;

/// How many turns make a shake, and within how long.
const TURNS: usize = 3;
const WITHIN_NS: u64 = 600_000_000;

/// The pointer's way from side to side while it drags a window.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shake {
    /// Where the pointer is, once it moved.
    at: Option<f64>,
    /// The furthest it went since it turned last, and whether that is to
    /// the right: not known until it went [`LEAST`] from where it began.
    far: f64,
    right: Option<bool>,
    /// When it turned last, the latest at the end.
    turned: [Option<u64>; TURNS],
}

impl Shake {
    /// The way of a pointer whose button went down at `x`.
    pub fn from(x: f64) -> Shake {
        Shake { far: x, ..Shake::default() }
    }

    /// The pointer is at `x`. When is said next ([`Shake::stamp`]).
    pub fn to(&mut self, x: f64) {
        self.at = Some(x);
    }

    /// The pointer came to where it is at `time_ns`. Returns whether that
    /// makes a shake, after which the turns are counted from none.
    pub fn stamp(&mut self, time_ns: u64) -> bool {
        let Some(at) = self.at.take() else { return false };
        let gone = at - self.far;
        match self.right {
            Some(right) if (gone > 0.0) == right || gone == 0.0 => self.far = at,
            _ if gone.abs() < LEAST => {}
            None => (self.right, self.far) = (Some(gone > 0.0), at),
            Some(right) => {
                (self.right, self.far) = (Some(!right), at);
                self.turned.rotate_left(1);
                self.turned[TURNS - 1] = Some(time_ns);
            }
        }
        let quick = self.turned[0].is_some_and(|first| time_ns.saturating_sub(first) <= WITHIN_NS);
        if quick {
            self.turned = [None; TURNS];
        }
        quick
    }
}

/// What a shake minimized, for the next to bring back.
#[derive(Debug)]
pub struct Shaken {
    /// The window that was shaken.
    by: Window,
    /// The windows that showed, from the back to the front.
    showed: Vec<Window>,
}

impl Shell {
    /// `window` was shaken: the other windows that show on its screen are
    /// minimized, or, if the last shake was this window's and one of those
    /// is minimized still, brought back under it.
    pub fn shaken(&mut self, window: &Window) {
        self.changed.windows = true;
        let minimized = |shell: &Shell, window: &Window| {
            shell.windows.framed(window).is_some_and(Framed::minimized)
        };
        if let Some(last) = self.shook.take().filter(|last| last.by == *window) {
            let back: Vec<Window> =
                last.showed.into_iter().filter(|window| minimized(self, window)).collect();
            if !back.is_empty() {
                self.windows.put_back(&back);
                self.focus(Some(window));
                return;
            }
        }
        let showed = self.windows.beside(window);
        for other in &showed {
            self.windows.minimize(other);
        }
        if !showed.is_empty() {
            self.shook = Some(Shaken { by: window.clone(), showed });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    /// Whether a pointer that is at each place of `way` a time of `step_ms`
    /// after the one before makes a shake, and at which.
    fn shakes(way: &[f64], step_ms: u64) -> Vec<usize> {
        let mut shake = Shake::from(way[0]);
        let mut at = Vec::new();
        for (index, x) in way.iter().enumerate().skip(1) {
            shake.to(*x);
            if shake.stamp(index as u64 * step_ms * MS) {
                at.push(index);
            }
        }
        at
    }

    #[test]
    fn three_turns_of_40_points_within_600_ms_are_a_shake() {
        assert_eq!(shakes(&[0.0, 40.0, 0.0, 40.0, 0.0], 300), [4]);
        // The second and the third turn come 602 ms after the first.
        assert_eq!(shakes(&[0.0, 40.0, 0.0, 40.0, 0.0], 301), [0; 0]);
        assert_eq!(shakes(&[0.0, 40.0, 0.0, 40.0], 10), [0; 0]);
    }

    #[test]
    fn a_way_back_of_less_than_40_points_is_no_turn() {
        assert_eq!(shakes(&[0.0, 40.0, 1.0, 40.0, 1.0, 40.0, 1.0], 10), [0; 0]);
        // Many small steps are as good as one large one.
        let there = (0..=5).map(|step| f64::from(step) * 8.0);
        let back = there.clone().rev();
        let way: Vec<f64> = there.clone().chain(back.clone()).chain(there).chain(back).collect();
        assert_eq!(shakes(&way, 5).len(), 1);
    }

    #[test]
    fn a_drag_one_way_is_no_shake_and_the_next_shake_takes_three_turns_again() {
        let way: Vec<f64> = (0..50).map(|step| f64::from(step) * 30.0).collect();
        assert_eq!(shakes(&way, 5), [0; 0]);
        let sides: Vec<f64> = (0..11).map(|step| f64::from(step % 2) * 60.0).collect();
        assert_eq!(shakes(&sides, 20), [4, 7, 10]);
    }

    #[test]
    fn a_time_with_no_motion_turns_nothing() {
        let mut shake = Shake::default();
        shake.to(0.0);
        assert!((0..9).all(|time| !shake.stamp(time)));
    }
}
