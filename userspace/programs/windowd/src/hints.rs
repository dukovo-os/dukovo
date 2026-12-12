// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The hints that a hidden window will likely be shown soon
//! (`dukovo_frame_clock_v1`'s `about_to_show` and `show_canceled`,
//! dukovo-frame-clock(7), windowd(1)).
//!
//! A program that is told early can make what the first frame after
//! the show needs while the person is still choosing. windowd hints
//! only for a window it will show, and never holds a show back for a
//! hint. Two things hint:
//!
//! - The list of windows. Its first selection is hinted at once, as
//!   that is the window a quick switch goes to; each selection after
//!   that is hinted once it has rested for [`REST_NS`], and again each
//!   [`AGAIN_NS`] while it rests. A window the selection leaves, and
//!   every window hinted when the list closes on another, is told that
//!   the show will not come.
//! - The press of a frame's minimize or close button, which hints each
//!   suspended window the click would uncover, and cancels them if the
//!   button is let go off the button.
//!
//! [`crate::manager`] says what the list and the buttons do and when;
//! this module keeps what was hinted and when the next hint is due, in
//! the clock the loop runs the other timed behaviors by
//! ([`Hints::due`], [`Hints::tick`]). A window that is not suspended
//! shows already, and is never hinted ([`crate::frame_clock`]).

use smithay::desktop::Window;
use window_frame::Button;

use crate::shell::Shell;

/// How long the list's selection rests on a window before the window is
/// hinted: a person who passes over windows with Tab hints none of
/// them, and one who stops on a window has its program ready by the
/// time the list closes (section 35.4 of the design).
const REST_NS: u64 = 150_000_000;

/// How long after a hint the same window is hinted again while the
/// selection rests on it: a program frees what a hint made if no show
/// comes within 2 seconds, so each hint starts those seconds again
/// (section 35.4 of the design).
const AGAIN_NS: u64 = 1_000_000_000;

/// The window the list's selection rests on.
#[derive(Debug)]
struct Rest {
    window: Window,
    /// When the window is hinted next, on the monotonic clock, or none
    /// when it is not to be hinted.
    next_ns: Option<u64>,
}

/// What windowd hinted, and what it is yet to hint.
#[derive(Debug, Default)]
pub struct Hints {
    /// Whether the list of windows shows, as the last look saw it.
    open: bool,
    /// The window the list's selection rests on.
    rest: Option<Rest>,
    /// The windows the list hinted, until the list closes.
    listed: Vec<Window>,
    /// The windows the press of a button hinted, until its release.
    pressed: Vec<Window>,
}

impl Hints {
    /// The list of windows shows, with `selected` chosen in it, at
    /// `now_ns`. The first look at an open list hints its selection at
    /// the next [`Hints::tick`]; a selection that moved is hinted once
    /// it has rested, and the window it left is told the show will not
    /// come. Returns whether a program was told.
    pub fn selecting(&mut self, shell: &Shell, selected: Option<&Window>, now_ns: u64) -> bool {
        let first = !core::mem::replace(&mut self.open, true);
        if self.rest.as_ref().map(|rest| &rest.window) == selected && !first {
            return false;
        }
        let told = self.rest.take().is_some_and(|left| self.cancel(shell, &left.window));
        self.rest = selected.map(|window| {
            let at = if first { now_ns } else { now_ns.saturating_add(REST_NS) };
            Rest { window: window.clone(), next_ns: Some(at) }
        });
        told
    }

    /// The list closed, on `chosen` or on none: every window it hinted
    /// but `chosen` is told that the show will not come. Returns whether
    /// a program was told.
    pub fn closed(&mut self, shell: &Shell, chosen: Option<&Window>) -> bool {
        self.open = false;
        self.rest = None;
        let mut told = false;
        for window in core::mem::take(&mut self.listed) {
            if Some(&window) != chosen {
                shell.cancel_show(&window);
                told = true;
            }
        }
        told
    }

    /// When the next hint of the list is due, on the monotonic clock.
    pub fn due(&self) -> Option<u64> {
        self.rest.as_ref()?.next_ns
    }

    /// It is `now_ns`: hints the window the selection rests on if its
    /// hint is due. Returns whether a program was told.
    pub fn tick(&mut self, shell: &Shell, now_ns: u64) -> bool {
        let Some(rest) = &mut self.rest else { return false };
        if rest.next_ns.is_none_or(|at| at > now_ns) {
            return false;
        }
        // A window that is not suspended shows already: nothing is
        // hinted, and nothing is until the selection moves.
        if !shell.hint_show(&rest.window) {
            rest.next_ns = None;
            return false;
        }
        rest.next_ns = Some(now_ns.saturating_add(AGAIN_NS));
        if !self.listed.contains(&rest.window) {
            self.listed.push(rest.window.clone());
        }
        true
    }

    /// `button` of `window`'s frame went down: the suspended windows
    /// that the click would uncover are hinted, if it is a minimize or
    /// a close.
    pub fn pressed(&mut self, shell: &Shell, window: &Window, button: Button) {
        // A press that came before this one's release hinted windows
        // that no click of its shows.
        self.released(shell, false);
        if button == Button::Maximize {
            return;
        }
        let hidden = shell.windows.unseen(true);
        let still = shell.windows.unseen_without(true, Some(window));
        for uncovered in hidden.iter().filter(|other| *other != window && !still.contains(other)) {
            if shell.hint_show(uncovered) {
                self.pressed.push(uncovered.clone());
            }
        }
    }

    /// The button went up, on the button or off it, or its hold ended
    /// some other way (off it). The click, if it happens, is what shows
    /// the windows hinted; one let go off the button shows none, and
    /// each is told so.
    pub fn released(&mut self, shell: &Shell, on_button: bool) {
        for window in core::mem::take(&mut self.pressed) {
            if !on_button {
                shell.cancel_show(&window);
            }
        }
    }

    /// Tells `window`, if the list hinted it, that the show will not
    /// come. Returns whether it was told.
    fn cancel(&mut self, shell: &Shell, window: &Window) -> bool {
        let Some(at) = self.listed.iter().position(|hinted| hinted == window) else {
            return false;
        };
        shell.cancel_show(&self.listed.swap_remove(at));
        true
    }
}
