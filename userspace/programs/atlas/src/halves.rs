// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a tab holds: a view of one place, or of two side by side, of which
//! one is in use.

use file_kit::list::Folder;
use file_kit::places::Where;

use crate::listed::Listed;
use crate::pane::{Pane, PaneId};

/// One pane, or two.
pub struct Halves {
    left: Pane,
    right: Option<Pane>,
    /// Whether the right one is in use.
    on_right: bool,
}

impl Halves {
    /// One pane.
    #[must_use]
    pub fn of(pane: Pane) -> Halves {
        Halves { left: pane, right: None, on_right: false }
    }

    /// The pane in use.
    #[must_use]
    pub fn used(&self) -> &Pane {
        self.right.as_ref().filter(|_| self.on_right).unwrap_or(&self.left)
    }

    /// The pane in use.
    pub fn used_mut(&mut self) -> &mut Pane {
        self.right.as_mut().filter(|_| self.on_right).unwrap_or(&mut self.left)
    }

    /// The one beside it, if there are two.
    #[must_use]
    pub fn other(&self) -> Option<&Pane> {
        let right = self.right.as_ref()?;
        Some(if self.on_right { &self.left } else { right })
    }

    /// The one beside it, if there are two.
    pub fn other_mut(&mut self) -> Option<&mut Pane> {
        let right = self.right.as_mut()?;
        Some(if self.on_right { &mut self.left } else { right })
    }

    /// Whether there are two.
    #[must_use]
    pub fn are_two(&self) -> bool {
        self.right.is_some()
    }

    /// Each pane, the left one first.
    pub fn iter(&self) -> impl Iterator<Item = &Pane> {
        std::iter::once(&self.left).chain(&self.right)
    }

    /// Each pane, the left one first.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Pane> {
        std::iter::once(&mut self.left).chain(&mut self.right)
    }

    /// The lists that show `place`, those of the columns among them.
    pub fn lists_of<'a>(&'a mut self, place: &'a Where) -> impl Iterator<Item = &'a mut Listed> {
        self.iter_mut().flat_map(Pane::lists_mut).filter(move |list| list.place() == place)
    }

    /// The rows of these.
    pub fn rows_of<'a>(&'a mut self, place: &'a Where) -> impl Iterator<Item = &'a mut Folder> {
        self.lists_of(place).filter_map(Listed::rows_mut)
    }

    /// Whether the one in use is at the right.
    #[must_use]
    pub fn is_on_right(&self) -> bool {
        self.on_right
    }

    /// Uses the pane `id`, if it is one of these.
    pub fn turn_to(&mut self, id: PaneId) {
        if let Some(right) = &self.right
            && (id == right.id() || id == self.left.id())
        {
            self.on_right = id == right.id();
        }
    }

    /// Uses the other one.
    pub fn cross(&mut self) {
        self.on_right = !self.on_right && self.right.is_some();
    }

    /// Puts `pane` at the right, where one that is there gives way to it,
    /// and uses it.
    pub fn put_beside(&mut self, pane: Pane) {
        if self.on_right
            && let Some(used) = self.right.take()
        {
            self.left = used;
        }
        self.right = Some(pane);
        self.on_right = true;
    }

    /// Leaves the pane in use alone, and gives the other one.
    pub fn part(&mut self) -> Option<Pane> {
        let right = self.right.take()?;
        let on_right = std::mem::take(&mut self.on_right);
        Some(if on_right { std::mem::replace(&mut self.left, right) } else { right })
    }

    /// The pane in use, by itself.
    #[must_use]
    pub fn into_used(self) -> Pane {
        match self.right {
            Some(right) if self.on_right => right,
            _ => self.left,
        }
    }

    /// Another tab at the same places.
    #[must_use]
    pub fn twin(&self) -> Halves {
        let right = self.right.as_ref().map(Pane::twin);
        Halves { left: self.left.twin(), right, on_right: self.on_right }
    }

    /// Lets go of the rows, for a tab that is no longer on the screen.
    pub fn rest(&mut self) {
        self.iter_mut().for_each(Pane::rest);
    }
}

#[cfg(test)]
mod tests {
    use super::{Halves, Where};
    use crate::pane::{Left, Pane};
    use crate::scratch::Scratch;

    fn pane(name: &str) -> Pane {
        Pane::at(Where::Folder(format!("/{name}")), Left::default(), &Scratch::new().common())
    }

    /// The names of the panes, the one in use in brackets.
    fn row(halves: &Halves) -> String {
        let used = halves.used().id();
        let name = |pane: &Pane| pane.path().unwrap()[1..].to_owned();
        let mark =
            |pane| if Pane::id(pane) == used { format!("[{}]", name(pane)) } else { name(pane) };
        halves.iter().map(mark).collect()
    }

    #[test]
    fn a_pane_put_beside_stands_at_the_right_of_the_one_in_use() {
        let mut halves = Halves::of(pane("a"));
        assert_eq!(row(&halves), "[a]");
        halves.put_beside(pane("b"));
        assert_eq!(row(&halves), "a[b]");
        halves.put_beside(pane("c"));
        assert_eq!(row(&halves), "b[c]");
        halves.cross();
        halves.put_beside(pane("d"));
        assert_eq!(row(&halves), "b[d]");
    }

    #[test]
    fn the_one_in_use_is_left_when_they_part() {
        let mut halves = Halves::of(pane("a"));
        halves.cross();
        assert_eq!(row(&halves), "[a]");
        halves.put_beside(pane("b"));
        assert_eq!(halves.part().unwrap().path(), Some("/a"));
        assert_eq!(row(&halves), "[b]");
        assert!(halves.part().is_none());
        halves.put_beside(pane("c"));
        halves.cross();
        assert_eq!(halves.part().unwrap().path(), Some("/c"));
        assert_eq!(row(&halves), "[b]");
    }

    #[test]
    fn a_pane_of_another_tab_turns_nothing() {
        let mut halves = Halves::of(pane("a"));
        halves.put_beside(pane("b"));
        halves.turn_to(pane("c").id());
        assert_eq!(row(&halves), "a[b]");
        halves.turn_to(halves.other().unwrap().id());
        assert_eq!(row(&halves), "[a]b");
    }
}
