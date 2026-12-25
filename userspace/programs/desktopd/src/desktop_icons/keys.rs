// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the keys do on the desktop. The arrows go by the grid, whose first
//! column is where reading starts, so that the caller swaps the arrows to
//! the sides in a language read from the right.

use std::time::{Duration, Instant};

use super::{Deed, Icon, Surface};

/// How long letters that are typed count as one word.
const WORD: Duration = Duration::from_secs(1);

/// The most letters of a word: no name is told apart by more.
const LETTERS_MOST: usize = 64;

/// An arrow, on the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrow {
    /// Toward the column before.
    Back,
    /// Toward the column after.
    Ahead,
    /// Up.
    Up,
    /// Down.
    Down,
}

/// A key the desktop takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    /// An arrow.
    Arrow(Arrow),
    /// Ctrl and an arrow: the keyboard goes and the choice stays.
    Walk(Arrow),
    /// Alt and an arrow, as DukUI's lists move a row.
    Move(Arrow),
    /// Ctrl+Z.
    Undo,
    /// Home.
    Home,
    /// End.
    End,
    /// Letters that were typed.
    Letters(String),
    /// Space, with Ctrl or without.
    Choose,
    /// Ctrl+A.
    All,
    /// Enter.
    Open,
    /// F2.
    Rename,
    /// Delete.
    Delete,
    /// Alt+Enter.
    Details,
}

/// The letters typed a moment ago.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Typed(Option<(String, Instant)>);

/// The order of the grid: down the first column, then the next.
fn order(icon: &Icon) -> (f64, f64) {
    (icon.placed.at.column(), icon.placed.at.row())
}

/// The order of the grid, which the icons are read, chosen in a run and
/// counted in.
#[must_use]
pub fn by_order(a: &Icon, b: &Icon) -> std::cmp::Ordering {
    let (a, b) = (order(a), order(b));
    a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
}

/// The first icon of the grid.
#[must_use]
pub fn first(icons: &[Icon]) -> Option<String> {
    icons.iter().min_by(|a, b| by_order(a, b)).map(|icon| icon.launcher().to_owned())
}

/// The icon that `arrow` leads to from `from`, if there is one that way:
/// the nearest, in which being out of line counts twice.
fn toward<'a>(icons: &'a [Icon], from: &Icon, arrow: Arrow) -> Option<&'a Icon> {
    let (column, row) = order(from);
    let ways = icons.iter().filter_map(|icon| {
        let (across, down) = (icon.placed.at.column() - column, icon.placed.at.row() - row);
        let (ahead, aside) = match arrow {
            Arrow::Back => (-across, down),
            Arrow::Ahead => (across, down),
            Arrow::Up => (-down, across),
            Arrow::Down => (down, across),
        };
        (ahead > 0.0).then_some((ahead + 2.0 * aside.abs(), icon))
    });
    ways.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, icon)| icon)
}

/// The icon whose name starts with `word`, looked for from the icon at
/// `from` in the grid's order, which itself counts only if `stays`.
fn named<'a>(icons: &'a [Icon], word: &str, from: Option<&str>, stays: bool) -> Option<&'a Icon> {
    let mut ordered: Vec<&Icon> = icons.iter().collect();
    ordered.sort_by(|a, b| by_order(a, b));
    let at = from.and_then(|id| ordered.iter().position(|icon| icon.launcher() == id));
    if let Some(at) = at {
        ordered.rotate_left(at + usize::from(!stays));
    }
    ordered.into_iter().find(|icon| icon.name.to_lowercase().starts_with(word))
}

impl Surface {
    /// The keyboard goes to `launcher`, which is chosen alone, or with the
    /// run to it while `extends`.
    fn go(&mut self, launcher: String, extends: bool, icons: &[Icon]) {
        if extends {
            self.run_to(&launcher, false, icons);
            self.focus = Some(launcher);
        } else {
            self.only(&launcher);
        }
    }

    /// Does what `key` asks at `now`, with Shift held if `shift`: what is
    /// not the model's own to do.
    pub fn key(&mut self, key: &Key, shift: bool, icons: &[Icon], now: Instant) -> Option<Deed> {
        let focused = self.focus.as_deref();
        let focused = focused.and_then(|id| icons.iter().find(|icon| icon.launcher() == id));
        let id = |icon: &Icon| icon.launcher().to_owned();
        match key {
            Key::Arrow(arrow) => {
                let to = focused.and_then(|from| toward(icons, from, *arrow)).map(id);
                if let Some(to) = to.or_else(|| focused.is_none().then(|| first(icons)).flatten()) {
                    self.go(to, shift, icons);
                }
            }
            Key::Home | Key::End => {
                let found = if *key == Key::Home {
                    icons.iter().min_by(|a, b| by_order(a, b))
                } else {
                    icons.iter().max_by(|a, b| by_order(a, b))
                };
                if let Some(to) = found.map(id) {
                    self.go(to, shift, icons);
                }
            }
            Key::Letters(letters) => self.jump(letters, icons, now),
            Key::Choose => {
                if let Some(icon) = focused
                    && !self.chosen.remove(icon.launcher())
                {
                    self.chosen.insert(id(icon));
                }
            }
            Key::All => self.chosen.extend(icons.iter().map(id)),
            Key::Walk(arrow) => {
                let to = focused.and_then(|from| toward(icons, from, *arrow)).map(id);
                if let Some(to) = to.or_else(|| focused.is_none().then(|| first(icons)).flatten()) {
                    self.focus = Some(to);
                }
            }
            Key::Move(arrow) => {
                // The one with the keyboard goes alone unless it is chosen.
                let on = focused.map(id)?;
                let moved = if self.is_chosen(&on) { self.chosen(icons) } else { vec![on] };
                return Some(Deed::Move(*arrow, moved));
            }
            Key::Undo => return Some(Deed::Undo),
            Key::Open | Key::Delete | Key::Rename | Key::Details => {
                return self.act(key, focused.map(id), icons);
            }
        }
        None
    }

    /// A key that does something with the chosen icons, or with the one
    /// the keyboard is on when none is.
    fn act(&self, key: &Key, focused: Option<String>, icons: &[Icon]) -> Option<Deed> {
        let mut chosen = self.chosen(icons);
        if chosen.is_empty() {
            chosen.extend(focused.clone());
        }
        let one = || focused.filter(|id| chosen.contains(id)).or_else(|| chosen.first().cloned());
        match key {
            _ if chosen.is_empty() => None,
            Key::Open => Some(Deed::Open(chosen)),
            Key::Delete => Some(Deed::Remove(chosen)),
            // These are of one icon.
            Key::Rename if chosen.len() == 1 => one().map(Deed::Rename),
            Key::Details if chosen.len() == 1 => one().map(Deed::Details),
            _ => None,
        }
    }

    /// Jumps to a name that starts with what was typed in the last moment.
    fn jump(&mut self, letters: &str, icons: &[Icon], now: Instant) {
        let before =
            self.typed.0.take().filter(|(_, then)| now.saturating_duration_since(*then) <= WORD);
        let mut word = before.map_or_else(String::new, |(word, _)| word);
        let fresh = word.is_empty();
        word.extend(letters.chars().flat_map(char::to_lowercase));
        word = word.chars().take(LETTERS_MOST).collect();
        // A new word goes on from the icon; a longer one may stay on it.
        if let Some(to) = named(icons, &word, self.focus.as_deref(), !fresh) {
            let to = to.launcher().to_owned();
            self.only(&to);
        }
        self.typed.0 = Some((word, now));
    }
}
