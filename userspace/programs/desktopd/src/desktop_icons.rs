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
mod id;
pub mod kept;
pub mod keys;
pub mod light;
pub mod pointer;

use std::collections::{BTreeSet, HashSet};
use std::time::Duration;

use dukui::layout::Rect;
use dukui::prelude::DateTime;
use dukui::{Text, system};
use file_kit::menus::Does;
use file_work::names::NAME_MAX;
use settings_file::desktop::{ICON_NAME_MOST, Item};

pub use id::Id;
pub use keys::{Arrow, Key};

use edit::Change;
use grid::Placed;
use pointer::Pointer;

/// How long the line that offers to undo a removal stays.
pub const UNDO_FOR: Duration = Duration::from_secs(10);

/// Until when a removal of `now` can be undone, as the person asked for more
/// time or not.
fn undo_until(now: DateTime) -> DateTime {
    now.plus(system::accessibility().timeout(UNDO_FOR))
}

/// An icon as a screen shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Icon {
    /// What it is, and its place.
    pub placed: Placed,
    /// The name under it.
    pub name: Text,
    /// The box it stands in.
    pub rect: Rect,
}

impl Icon {
    /// What it is.
    #[must_use]
    pub fn id(&self) -> &Id {
        &self.placed.id
    }
}

/// What the person asked for that the model cannot do itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Deed {
    /// Open these.
    Open(Vec<Id>),
    /// Type the name of this one.
    Rename(Id),
    /// Take these off the desktop, and the files to the Trash.
    Remove(Vec<Id>),
    /// Show what is known of these.
    Details(Vec<Id>),
    /// Move these one place this way.
    Move(Arrow, Vec<Id>),
    /// Bring back what was removed, or undo what was done with files.
    Undo,
    /// Do this with the files that are chosen, or in their folder.
    Files(Does),
}

/// The name that is being typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Renaming {
    /// Whose it is.
    pub id: Id,
    /// What the field holds.
    pub text: String,
}

/// What was taken off a moment ago.
#[derive(Clone, Debug, PartialEq)]
pub struct Removed {
    /// The apps, each with its place in the list.
    pub items: Vec<(usize, Item)>,
    /// The others, which the settings show again.
    pub others: Vec<Id>,
    /// Where the first of them stood.
    pub at: Rect,
    /// Until when undo is offered.
    pub until: DateTime,
}

/// The state of one screen's desktop.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surface {
    chosen: BTreeSet<Id>,
    /// Whether that is the icon the keyboard came to, and the person chose
    /// nothing.
    came: bool,
    /// The icon the keyboard is on.
    focus: Option<Id>,
    /// Where a run that Shift takes starts.
    anchor: Option<Id>,
    pointer: Pointer,
    typed: keys::Typed,
    renaming: Option<Renaming>,
    removed: Option<Removed>,
}

impl Surface {
    /// Whether the icon of `id` is chosen.
    #[must_use]
    pub fn is_chosen(&self, id: &Id) -> bool {
        self.chosen.contains(id)
    }

    /// The chosen icons of `icons`, in their order.
    #[must_use]
    pub fn chosen(&self, icons: &[Icon]) -> Vec<Id> {
        let chosen = icons.iter().filter(|icon| self.is_chosen(icon.id()));
        chosen.map(|icon| icon.id().clone()).collect()
    }

    /// The icon the keyboard is on.
    #[must_use]
    pub fn focus(&self) -> Option<&Id> {
        self.focus.as_ref()
    }

    /// The keyboard is on the icon of `id` now, as Tab takes it.
    pub fn follow_focus(&mut self, id: Id) {
        self.focus = Some(id);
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
        let ids: HashSet<&Id> = icons.iter().map(Icon::id).collect();
        let there = |id: &Id| ids.contains(id);
        self.chosen.retain(|id| there(id));
        self.focus = self.focus.take().filter(|id| there(id));
        self.anchor = self.anchor.take().filter(|id| there(id));
        self.renaming = self.renaming.take().filter(|renaming| there(&renaming.id));
    }

    /// Chooses the icon of `id` alone and puts the keyboard on it.
    pub fn only(&mut self, id: &Id) {
        self.chosen = BTreeSet::from([id.clone()]);
        self.came = false;
        self.focus = Some(id.clone());
        self.anchor.clone_from(&self.focus);
    }

    /// Chooses these icons and no others, and puts the keyboard on the first.
    pub fn choose(&mut self, ids: impl IntoIterator<Item = Id>) {
        self.chosen = ids.into_iter().collect();
        self.came = false;
        self.focus = self.chosen.first().cloned();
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
            let chosen = icons.iter().find(|icon| self.is_chosen(icon.id()));
            match chosen {
                Some(icon) => self.focus = Some(icon.id().clone()),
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

    /// Starts to type the name of `id`, which is `text`.
    pub fn rename(&mut self, id: &Id, text: String) {
        self.only(id);
        self.renaming = Some(Renaming { id: id.clone(), text });
    }

    /// The file `from` is the file `to` now: what the person chose stays
    /// chosen, and the keyboard stays on it.
    pub fn renamed(&mut self, from: &Id, to: &Id) {
        if self.chosen.remove(from) {
            self.chosen.insert(to.clone());
        }
        for its in [&mut self.focus, &mut self.anchor].into_iter().flatten() {
            if its == from {
                its.clone_from(to);
            }
        }
    }

    /// The field holds `text`.
    pub fn typed_name(&mut self, text: &str) {
        if let Some(renaming) = &mut self.renaming {
            let most = if renaming.id.file().is_some() { NAME_MAX } else { ICON_NAME_MOST };
            renaming.text = cut(text, most);
        }
    }

    /// The name is to be kept: what was typed, and for what.
    pub fn keep_name(&mut self) -> Option<Renaming> {
        self.renaming.take()
    }

    /// The name stays as it was.
    pub fn leave_name(&mut self) {
        self.renaming = None;
    }

    /// These were taken off at `now`, the first of which stood `at`: apps
    /// as [`Change::taken`] gives them, and `others`.
    pub fn took(&mut self, items: Vec<(usize, Item)>, others: Vec<Id>, at: Rect, now: DateTime) {
        self.chosen.clear();
        let some = !items.is_empty() || !others.is_empty();
        self.removed = some.then(|| Removed { items, others, at, until: undo_until(now) });
    }

    /// What brings back what was taken off last, and offers it no more.
    pub fn undo(&mut self) -> Option<Change> {
        let Removed { items, others, .. } = self.removed.take()?;
        Some(Change::PutBack(items, others))
    }

    /// Offers the undo for its whole time again, counted from `now`.
    pub fn restart_undo(&mut self, now: DateTime) {
        if let Some(removed) = &mut self.removed {
            removed.until = undo_until(now);
        }
    }

    /// Offers no undo any more once its time is over at `now`.
    pub fn expire(&mut self, now: DateTime) {
        self.removed = self.removed.take().filter(|removed| now < removed.until);
    }
}

/// `text` as a name can be: without control characters and cut to `most`
/// bytes at a character.
fn cut(text: &str, most: usize) -> String {
    let mut name: String = text.chars().filter(|c| !c.is_control()).collect();
    let mut end = name.len().min(most);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name.truncate(end);
    name
}

#[cfg(test)]
mod tests;
