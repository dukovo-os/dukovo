// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which parts of a line a trimmed line keeps (fact 4 of the DukUI
//! design: Parley has no ellipsis, so DukUI trims).
//!
//! A line is trimmed by atoms, never inside one: an atom is a grapheme
//! cluster, as Parley gives them, or the clusters one ligature joins, so
//! no letter loses its marks and no ligature is drawn for letters that
//! are gone. Spaces next to the ellipsis go too, as they would only push
//! it away from the words.

use crate::style::Truncate;

/// An atom of a line, in the text's order.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Atom {
    /// How far it advances the pen.
    pub(crate) advance: f32,
    /// A space or a line break, which an ellipsis does not stand next to.
    pub(crate) space: bool,
}

/// The atoms a trimmed line keeps: those before `prefix` and those from
/// `suffix` on; the ellipsis stands between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Kept {
    pub(crate) prefix: usize,
    pub(crate) suffix: usize,
}

impl Kept {
    pub(crate) fn keeps(self, atom: usize) -> bool {
        atom < self.prefix || atom >= self.suffix
    }
}

/// The atoms of `atoms` that fit in `room` beside an ellipsis, trimmed at
/// `truncate`'s end.
pub(crate) fn trim(atoms: &[Atom], room: f32, truncate: Truncate) -> Kept {
    let all = atoms.len();
    match truncate {
        Truncate::End => {
            let prefix = fitting(atoms.iter(), room).0;
            Kept { prefix: before_spaces(atoms, prefix), suffix: all }
        }
        Truncate::Start => {
            let taken = fitting(atoms.iter().rev(), room).0;
            Kept { prefix: 0, suffix: after_spaces(atoms, all - taken) }
        }
        Truncate::Middle => {
            let (mut prefix, front) = fitting(atoms.iter(), room / 2.0);
            let (taken, back) = fitting(atoms[prefix..].iter().rev(), room - front);
            let suffix = all - taken;
            // What the end did not take, the start may.
            prefix += fitting(atoms[prefix..suffix].iter(), room - front - back).0;
            Kept { prefix: before_spaces(atoms, prefix), suffix: after_spaces(atoms, suffix) }
        }
    }
}

/// How many of `atoms`, taken in turn, fit in `room`, and their advance.
fn fitting<'a>(atoms: impl Iterator<Item = &'a Atom>, room: f32) -> (usize, f32) {
    let mut used = 0.0;
    let mut count = 0;
    for atom in atoms {
        if used + atom.advance > room {
            break;
        }
        used += atom.advance;
        count += 1;
    }
    (count, used)
}

/// `end`, moved back over the spaces before it.
fn before_spaces(atoms: &[Atom], mut end: usize) -> usize {
    while end > 0 && atoms[end - 1].space {
        end -= 1;
    }
    end
}

/// `start`, moved on over the spaces from it.
fn after_spaces(atoms: &[Atom], mut start: usize) -> usize {
    while start < atoms.len() && atoms[start].space {
        start += 1;
    }
    start
}

#[cfg(test)]
mod tests {
    use super::{Atom, Kept, trim};
    use crate::style::Truncate;

    /// Atoms one unit wide, a space for each ' ' of `text`.
    fn atoms(text: &str) -> Vec<Atom> {
        text.chars().map(|c| Atom { advance: 1.0, space: c == ' ' }).collect()
    }

    fn kept(text: &str, room: f32, truncate: Truncate) -> String {
        let kept = trim(&atoms(text), room, truncate);
        let shown: String = text.chars().take(kept.prefix).collect();
        let end: String = text.chars().skip(kept.suffix).collect();
        format!("{shown}|{end}")
    }

    #[test]
    fn the_end_keeps_what_fits_and_no_space_before_the_ellipsis() {
        assert_eq!(kept("Quarterly report", 10.0, Truncate::End), "Quarterly|");
        assert_eq!(kept("Quarterly report", 11.0, Truncate::End), "Quarterly r|");
        assert_eq!(kept("abc", 99.0, Truncate::End), "abc|");
    }

    #[test]
    fn the_start_keeps_the_end() {
        assert_eq!(kept("/home/alice/notes.txt", 9.0, Truncate::Start), "|notes.txt");
        assert_eq!(kept("a long name", 5.0, Truncate::Start), "|name");
    }

    #[test]
    fn the_middle_keeps_both_ends_about_evenly() {
        assert_eq!(
            kept("Quarterly report draft 3.pdf", 22.0, Truncate::Middle),
            "Quarterly r|draft 3.pdf"
        );
        assert_eq!(kept("abcdefghij", 5.0, Truncate::Middle), "ab|hij");
    }

    #[test]
    fn no_room_keeps_nothing() {
        for truncate in [Truncate::End, Truncate::Middle, Truncate::Start] {
            let kept = trim(&atoms("abc"), -1.0, truncate);
            assert!((0..3).all(|atom| !kept.keeps(atom)), "{truncate:?}: {kept:?}");
        }
        assert_eq!(trim(&[], 5.0, Truncate::Middle), Kept { prefix: 0, suffix: 0 });
    }

    #[test]
    fn wide_atoms_are_kept_whole_or_not_at_all() {
        let atoms = [
            Atom { advance: 1.0, space: false },
            Atom { advance: 3.0, space: false },
            Atom { advance: 1.0, space: false },
        ];
        assert_eq!(trim(&atoms, 3.5, Truncate::End).prefix, 1);
        assert_eq!(trim(&atoms, 4.0, Truncate::End).prefix, 2);
    }
}
