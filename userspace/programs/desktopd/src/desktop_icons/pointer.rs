// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pointer does on the desktop: a press chooses, Ctrl adds or
//! takes away, Shift takes the run between, two presses open, and a drag
//! from an empty place draws a frame. A drag of an icon is the window
//! server's drag, of which only its end comes here ([`super::grid`]).

use std::collections::BTreeSet;
use std::time::Instant;

use dukui::layout::{Point, Rect, Size};

use super::{Deed, Icon, Surface};
use crate::overview::DOUBLE_PRESS;

/// What is held down with a press.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// Ctrl.
    pub control: bool,
    /// Shift.
    pub shift: bool,
}

/// A button that is down.
#[derive(Clone, Debug, PartialEq)]
enum Press {
    /// On an icon, which was chosen alone or with others before.
    Icon { launcher: String, held: Held },
    /// On an empty place, from where a frame is drawn over what was
    /// chosen before.
    Ground { from: Point, to: Point, before: BTreeSet<String> },
}

/// What the pointer is doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pointer {
    press: Option<Press>,
    /// The last press on an icon, for a second one to open it.
    last: Option<(String, Instant)>,
}

impl Pointer {
    /// The frame that is being dragged.
    #[must_use]
    pub fn frame(&self) -> Option<Rect> {
        let Some(Press::Ground { from, to, .. }) = &self.press else { return None };
        let corner = Point::new(from.x.min(to.x), from.y.min(to.y));
        let size = Size::new((from.x - to.x).abs(), (from.y - to.y).abs());
        (size.width > 0.0 || size.height > 0.0).then(|| Rect::new(corner, size))
    }

    /// The icon that is pressed, which a drag takes.
    #[must_use]
    pub fn pressed(&self) -> Option<&str> {
        match &self.press {
            Some(Press::Icon { launcher, .. }) => Some(launcher),
            _ => None,
        }
    }
}

impl Surface {
    /// The icon the pointer holds down, which a drag takes.
    #[must_use]
    pub fn pressed(&self) -> Option<&str> {
        self.pointer.pressed()
    }

    /// The primary button went down on the icon `hit`, or on an empty
    /// place, at `at`.
    pub fn down(&mut self, hit: Option<&str>, at: Point, held: Held, icons: &[Icon]) {
        let press = match hit {
            Some(launcher) => {
                self.press_icon(launcher, held, icons);
                Press::Icon { launcher: launcher.to_owned(), held }
            }
            None => {
                if !held.control && !held.shift {
                    self.clear();
                }
                Press::Ground { from: at, to: at, before: self.chosen.clone() }
            }
        };
        self.pointer.press = Some(press);
    }

    fn press_icon(&mut self, launcher: &str, held: Held, icons: &[Icon]) {
        if held.shift {
            self.run_to(launcher, held.control, icons);
        } else if held.control {
            if !self.chosen.remove(launcher) {
                self.chosen.insert(launcher.to_owned());
            }
            self.anchor = Some(launcher.to_owned());
        } else if !self.is_chosen(launcher) {
            // One of several chosen stays with them, for them to be dragged.
            self.only(launcher);
        }
        self.focus = Some(launcher.to_owned());
    }

    /// Chooses the run from the anchor to `launcher`, besides what is
    /// chosen if `adds`.
    pub(super) fn run_to(&mut self, launcher: &str, adds: bool, icons: &[Icon]) {
        let place = |id: &str| icons.iter().position(|icon| icon.launcher() == id);
        let Some(end) = place(launcher) else { return };
        let start = self.anchor.as_deref().and_then(place).unwrap_or(end);
        if !adds {
            self.chosen.clear();
        }
        let run = &icons[start.min(end)..=start.max(end)];
        self.chosen.extend(run.iter().map(|icon| icon.launcher().to_owned()));
        self.anchor = icons.get(start).map(|icon| icon.launcher().to_owned());
    }

    /// The pointer is at `at` with the button down: the frame chooses what
    /// it touches.
    pub fn moved(&mut self, at: Point, icons: &[Icon]) {
        let Some(Press::Ground { to, .. }) = &mut self.pointer.press else { return };
        *to = at;
        let frame = self.pointer.frame();
        let Some(Press::Ground { before, .. }) = &self.pointer.press else { return };
        self.chosen.clone_from(before);
        let touches = |icon: &&Icon| frame.is_some_and(|f| icon.rect.intersect(&f).is_some());
        let touched = icons.iter().filter(touches).map(|icon| icon.launcher().to_owned());
        self.chosen.extend(touched);
    }

    /// The button came up over the icon `hit`, or over none, at `now`;
    /// with `one_press` one press opens.
    pub fn up(&mut self, hit: Option<&str>, now: Instant, one_press: bool) -> Option<Deed> {
        let press = self.pointer.press.take()?;
        let Press::Icon { launcher, held } = press else { return None };
        if hit != Some(launcher.as_str()) || held.control || held.shift {
            return None;
        }
        // One of several that is pressed without a drag is chosen alone.
        self.only(&launcher);
        let last = self.pointer.last.take();
        let twice = last.is_some_and(|(id, then)| {
            id == launcher && now.saturating_duration_since(then) <= DOUBLE_PRESS
        });
        if one_press || twice {
            return Some(Deed::Open(vec![launcher]));
        }
        self.pointer.last = Some((launcher, now));
        None
    }

    /// The pointer was lost, or a drag took over.
    pub fn canceled(&mut self) {
        self.pointer.press = None;
    }

    /// The menu is asked for on the icon `hit`, which is chosen first if it
    /// was not, or on an empty place, which chooses nothing.
    pub fn menu_at(&mut self, hit: Option<&str>) {
        self.pointer.press = None;
        match hit {
            Some(launcher) if self.is_chosen(launcher) => self.focus = Some(launcher.to_owned()),
            Some(launcher) => self.only(launcher),
            None => self.clear(),
        }
    }
}
