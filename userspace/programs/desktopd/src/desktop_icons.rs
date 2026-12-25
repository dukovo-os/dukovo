// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The icons on the desktop of one screen, without any drawing: what is
//! chosen, what the pointer ([`pointer`]) and the keys ([`keys`]) do,
//! which name is being typed and what was taken off a moment ago. The
//! [`grid`] says where each icon stands, and [`edit`] what changes the
//! list in desktop.json(5); [`light`] says where the picture behind them
//! is bright.

pub mod edit;
pub mod grid;
pub mod keys;
pub mod light;
pub mod pointer;

use std::collections::BTreeSet;
use std::time::Duration;

use dukui::layout::Rect;
use dukui::prelude::DateTime;
use settings_file::desktop::{ICON_NAME_MOST, Item};

pub use keys::{Arrow, Key};

use edit::Change;
use grid::Placed;
use pointer::Pointer;

/// How long the line that offers to undo a removal stays.
pub const UNDO_FOR: Duration = Duration::from_secs(10);

/// An icon as a screen shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Icon {
    /// Its launcher and place.
    pub placed: Placed,
    /// The name under it.
    pub name: String,
    /// The box it stands in.
    pub rect: Rect,
}

impl Icon {
    /// Its launcher's ID.
    #[must_use]
    pub fn launcher(&self) -> &str {
        &self.placed.launcher
    }
}

/// What the person asked for that the model cannot do itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Deed {
    /// Open these apps.
    Open(Vec<String>),
    /// Type the name of this one.
    Rename(String),
    /// Take these off the desktop.
    Remove(Vec<String>),
    /// Show what is known of this app.
    Details(String),
    /// Move these one place this way.
    Move(Arrow, Vec<String>),
    /// Bring back what was removed.
    Undo,
}

/// The name that is being typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Renaming {
    /// Whose it is.
    pub launcher: String,
    /// What the field holds.
    pub text: String,
}

/// What was taken off a moment ago.
#[derive(Clone, Debug, PartialEq)]
pub struct Removed {
    /// The items, each with its place in the list.
    pub items: Vec<(usize, Item)>,
    /// Where the first of them stood.
    pub at: Rect,
    /// Until when undo is offered.
    pub until: DateTime,
}

/// The state of one screen's desktop.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surface {
    chosen: BTreeSet<String>,
    /// Whether that is the icon the keyboard came to, and the person chose
    /// nothing.
    came: bool,
    /// The icon the keyboard is on.
    focus: Option<String>,
    /// Where a run that Shift takes starts.
    anchor: Option<String>,
    pointer: Pointer,
    typed: keys::Typed,
    renaming: Option<Renaming>,
    removed: Option<Removed>,
}

impl Surface {
    /// Whether the icon of `launcher` is chosen.
    #[must_use]
    pub fn is_chosen(&self, launcher: &str) -> bool {
        self.chosen.contains(launcher)
    }

    /// The chosen icons of `icons`, in their order.
    #[must_use]
    pub fn chosen(&self, icons: &[Icon]) -> Vec<String> {
        let chosen = icons.iter().filter(|icon| self.is_chosen(icon.launcher()));
        chosen.map(|icon| icon.launcher().to_owned()).collect()
    }

    /// The icon the keyboard is on.
    #[must_use]
    pub fn focus(&self) -> Option<&str> {
        self.focus.as_deref()
    }

    /// The keyboard is on the icon of `launcher` now, as Tab takes it.
    pub fn follow_focus(&mut self, launcher: &str) {
        self.focus = Some(launcher.to_owned());
    }

    /// The frame that is being dragged.
    #[must_use]
    pub fn frame(&self) -> Option<Rect> {
        self.pointer.frame()
    }

    /// The name that is being typed.
    #[must_use]
    pub fn renaming(&self) -> Option<&Renaming> {
        self.renaming.as_ref()
    }

    /// What can still be undone.
    #[must_use]
    pub fn removed(&self) -> Option<&Removed> {
        self.removed.as_ref()
    }

    /// Lets go of what is not among `icons` any more.
    pub fn keep(&mut self, icons: &[Icon]) {
        let there = |id: &str| icons.iter().any(|icon| icon.launcher() == id);
        self.chosen.retain(|id| there(id));
        self.focus = self.focus.take().filter(|id| there(id));
        self.anchor = self.anchor.take().filter(|id| there(id));
        self.renaming = self.renaming.take().filter(|renaming| there(&renaming.launcher));
    }

    /// Chooses the icon of `launcher` alone and puts the keyboard on it.
    pub fn only(&mut self, launcher: &str) {
        self.chosen = BTreeSet::from([launcher.to_owned()]);
        self.came = false;
        self.focus = Some(launcher.to_owned());
        self.anchor.clone_from(&self.focus);
    }

    /// Chooses nothing.
    pub fn clear(&mut self) {
        self.chosen.clear();
    }

    /// Has the keyboard on an icon: the one it was on, a chosen one, or
    /// the first, which is chosen if none is.
    pub fn enter(&mut self, icons: &[Icon]) {
        if self.focus.is_none() {
            let chosen = icons.iter().find(|icon| self.is_chosen(icon.launcher()));
            match chosen {
                Some(icon) => self.focus = Some(icon.launcher().to_owned()),
                None => {
                    if let Some(first) = keys::first(icons) {
                        self.only(&first);
                        self.came = true;
                    }
                }
            }
        }
    }

    /// The person works in a window again. The icon that was chosen only as
    /// the keyboard came is not any more, and what they chose is.
    pub fn leave(&mut self) {
        if std::mem::take(&mut self.came) && self.chosen.len() == 1 {
            self.chosen.clear();
            (self.focus, self.anchor) = (None, None);
        }
    }

    /// Starts to type the name of `launcher`.
    pub fn rename(&mut self, launcher: &str, icons: &[Icon]) {
        if let Some(icon) = icons.iter().find(|icon| icon.launcher() == launcher) {
            self.only(launcher);
            self.renaming =
                Some(Renaming { launcher: launcher.to_owned(), text: icon.name.clone() });
        }
    }

    /// The field holds `text`.
    pub fn typed_name(&mut self, text: &str) {
        if let Some(renaming) = &mut self.renaming {
            renaming.text = cut(text);
        }
    }

    /// The name is to be kept: what that changes. An empty one, or the
    /// app's own `name`, gives the app's own back.
    pub fn keep_name(&mut self, own: impl Fn(&str) -> String) -> Option<Change> {
        let Renaming { launcher, text } = self.renaming.take()?;
        let text = text.trim();
        let name = (!text.is_empty() && text != own(&launcher)).then(|| text.to_owned());
        Some(Change::Rename(launcher, name))
    }

    /// The name stays as it was.
    pub fn leave_name(&mut self) {
        self.renaming = None;
    }

    /// `items` were taken off at `now`, the first of which stood `at`.
    pub fn took(&mut self, items: Vec<(usize, Item)>, at: Rect, now: DateTime) {
        self.chosen.clear();
        self.removed =
            (!items.is_empty()).then(|| Removed { items, at, until: now.plus(UNDO_FOR) });
    }

    /// What brings back what was taken off last, and offers it no more.
    pub fn undo(&mut self) -> Option<Change> {
        self.removed.take().map(|removed| Change::PutBack(removed.items))
    }

    /// Offers the undo for its whole time again, counted from `now`.
    pub fn restart_undo(&mut self, now: DateTime) {
        if let Some(removed) = &mut self.removed {
            removed.until = now.plus(UNDO_FOR);
        }
    }

    /// Offers no undo any more once its time is over at `now`.
    pub fn expire(&mut self, now: DateTime) {
        self.removed = self.removed.take().filter(|removed| now < removed.until);
    }
}

/// `text` as a name can be: without control characters and cut to
/// [`ICON_NAME_MOST`] bytes at a character.
fn cut(text: &str) -> String {
    let mut name: String = text.chars().filter(|c| !c.is_control()).collect();
    let mut end = name.len().min(ICON_NAME_MOST);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name.truncate(end);
    name
}

#[cfg(test)]
mod tests;
