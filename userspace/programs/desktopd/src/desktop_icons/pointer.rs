// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pointer does on the desktop: a press chooses, Ctrl adds or
//! takes away, Shift takes the run between, two presses open, and a drag
//! from an empty place draws a frame. A drag of an icon is the window
//! server's drag, of which only its end comes here ([`super::grid`]).

use std::collections::BTreeSet;
use std::time::Instant;

use dukui::layout::{Point, Rect, Size};

use super::{Deed, Icon, Id, Surface};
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
    Icon { id: Id, held: Held },
    /// On an empty place, from where a frame is drawn over what was
    /// chosen before.
    Ground { from: Point, to: Point, before: BTreeSet<Id> },
}

/// What the pointer is doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pointer {
    press: Option<Press>,
    /// The last press on an icon, for a second one to open it.
    last: Option<(Id, Instant)>,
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
    pub fn pressed(&self) -> Option<&Id> {
        match &self.press {
            Some(Press::Icon { id, .. }) => Some(id),
            _ => None,
        }
    }
}

impl Surface {
    /// The icon the pointer holds down, which a drag takes.
    #[must_use]
    pub fn pressed(&self) -> Option<&Id> {
        self.pointer.pressed()
    }

    /// The primary button went down on the icon `hit`, or on an empty
    /// place, at `at`.
    pub fn down(&mut self, hit: Option<&Id>, at: Point, held: Held, icons: &[Icon]) {
        let press = match hit {
            Some(id) => {
                self.press_icon(id, held, icons);
                Press::Icon { id: id.clone(), held }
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

    fn press_icon(&mut self, id: &Id, held: Held, icons: &[Icon]) {
        if held.shift {
            self.run_to(id, held.control, icons);
        } else if held.control {
            if !self.chosen.remove(id) {
                self.chosen.insert(id.clone());
            }
            self.anchor = Some(id.clone());
        } else if !self.is_chosen(id) {
            // One of several chosen stays with them, for them to be dragged.
            self.only(id);
        }
        self.focus = Some(id.clone());
    }

    /// Chooses the run from the anchor to `id`, besides what is chosen if
    /// `adds`.
    pub(super) fn run_to(&mut self, id: &Id, adds: bool, icons: &[Icon]) {
        let place = |id: &Id| icons.iter().position(|icon| icon.id() == id);
        let Some(end) = place(id) else { return };
        let start = self.anchor.as_ref().and_then(place).unwrap_or(end);
        if !adds {
            self.chosen.clear();
        }
        let run = &icons[start.min(end)..=start.max(end)];
        self.chosen.extend(run.iter().map(|icon| icon.id().clone()));
        self.anchor = icons.get(start).map(|icon| icon.id().clone());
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
        let touched = icons.iter().filter(touches).map(|icon| icon.id().clone());
        self.chosen.extend(touched);
    }

    /// The button came up over the icon `hit`, or over none, at `now`;
    /// with `one_press` one press opens.
    pub fn up(&mut self, hit: Option<&Id>, now: Instant, one_press: bool) -> Option<Deed> {
        let press = self.pointer.press.take()?;
        let Press::Icon { id, held } = press else { return None };
        if hit != Some(&id) || held.control || held.shift {
            return None;
        }
        // One of several that is pressed without a drag is chosen alone.
        self.only(&id);
        let last = self.pointer.last.take();
        let twice = last.is_some_and(|(its, then)| {
            its == id && now.saturating_duration_since(then) <= DOUBLE_PRESS
        });
        if one_press || twice {
            return Some(Deed::Open(vec![id]));
        }
        self.pointer.last = Some((id, now));
        None
    }

    /// The pointer was lost, or a drag took over.
    pub fn canceled(&mut self) {
        self.pointer.press = None;
    }

    /// The other button went down on the icon `hit`, which is chosen first if
    /// it was not, or on an empty place, which chooses nothing: it asks for
    /// the menu, or begins a drag of the icon.
    pub fn menu_at(&mut self, hit: Option<&Id>) {
        self.pointer.press = hit.map(|id| Press::Icon { id: id.clone(), held: Held::default() });
        match hit {
            Some(id) if self.is_chosen(id) => self.focus = Some(id.clone()),
            Some(id) => self.only(id),
            None => self.clear(),
        }
    }
}
