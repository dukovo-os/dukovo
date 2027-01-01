// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How many lines one text has that another has not, for the prompt that
//! asks to write one over the other (ADR 1351).
//!
//! The way from the one to the other with the fewest lines taken out and
//! put in is looked for as diff(1) does (E. Myers, "An O(ND) Difference
//! Algorithm"). Both texts are anyone's, so there is an end to the search
//! ([`APART_MAX`], [`STEPS_MAX`]): past it, all lines from the first that
//! differs to the last count, which never says less than there is.

use std::collections::HashMap;

/// The most lines that are taken out and put in before the search ends. It
/// keeps about the square of this many numbers.
const APART_MAX: usize = 1000;

/// The most lines that are compared.
const STEPS_MAX: usize = 50_000_000;

/// What becomes of the lines of a text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Changes {
    /// How many another one stands in for.
    pub changed: usize,
    /// How many come to them.
    pub added: usize,
    /// How many go.
    pub removed: usize,
}

impl Changes {
    /// Takes that `out` lines in a row went, and `new` came there.
    fn add(&mut self, out: usize, new: usize) {
        let changed = out.min(new);
        self.changed += changed;
        self.removed += out - changed;
        self.added += new - changed;
    }

    /// It in words, or none when no line is another.
    pub(super) fn words(self) -> Option<String> {
        let counts = [(self.changed, "changed"), (self.added, "added"), (self.removed, "removed")];
        let mut words = String::new();
        for (count, done) in counts.into_iter().filter(|(count, _)| *count > 0) {
            words += &match (words.is_empty(), count) {
                (true, 1) => format!("1 line {done}"),
                (true, _) => format!("{count} lines {done}"),
                (false, _) => format!(", {count} {done}"),
            };
        }
        (!words.is_empty()).then_some(words)
    }
}

/// What becomes of the lines of `old` when `new` takes its place. What ends
/// a line is part of it.
pub(super) fn changes(old: &[u8], new: &[u8]) -> Changes {
    let mut known: HashMap<&[u8], usize> = HashMap::new();
    let mut numbered = |text| -> Vec<usize> {
        let lines = <[u8]>::split_inclusive(text, |&byte| byte == b'\n');
        lines
            .map(|line| {
                let next = known.len();
                *known.entry(line).or_insert(next)
            })
            .collect()
    };
    let (old, new) = (numbered(old), numbered(new));
    let begin = old.iter().zip(&new).take_while(|(old, new)| old == new).count();
    let (old, new) = (&old[begin..], &new[begin..]);
    let end = old.iter().rev().zip(new.iter().rev()).take_while(|(old, new)| old == new).count();
    let (old, new) = (&old[..old.len() - end], &new[..new.len() - end]);
    apart(old, new).unwrap_or_else(|| {
        let mut all = Changes::default();
        all.add(old.len(), new.len());
        all
    })
}

/// The same for lines by their numbers; none when they are too far apart.
fn apart(old: &[usize], new: &[usize]) -> Option<Changes> {
    let most = APART_MAX.min(old.len() + new.len());
    // For each diagonal `k`, how far into `old` the furthest way goes that
    // ends on it: `old` less `new` is `k`, and `middle` is 0.
    let middle = most + 1;
    let mut far = vec![0usize; 2 * most + 3];
    let mut before = Vec::new();
    let mut steps = 0;
    for apart in 0..=most {
        before.push(far[middle - apart..=middle + apart].to_vec());
        for k in (0..=apart).map(|step| middle + 2 * step - apart) {
            let mut x = if is_down(&far, k, middle, apart) { far[k + 1] } else { far[k - 1] + 1 };
            // One that went past the end of `new` has nowhere to go on.
            let mut y = (x + middle).checked_sub(k).unwrap_or(new.len() + 1);
            while x < old.len() && y < new.len() && old[x] == new[y] {
                (x, y, steps) = (x + 1, y + 1, steps + 1);
            }
            far[k] = x;
            if x >= old.len() && y >= new.len() {
                return Some(walked_back(&before, old.len(), new.len()));
            }
        }
        if steps > STEPS_MAX {
            return None;
        }
    }
    None
}

/// Whether the way on diagonal `k` comes from the one above, by a line that
/// is put in.
fn is_down(far: &[usize], k: usize, middle: usize, apart: usize) -> bool {
    k + apart == middle || k != middle + apart && far[k - 1] < far[k + 1]
}

/// Goes back along the way that was found, by how far each came `before`
/// each step, and counts the lines between two that stay.
fn walked_back(before: &[Vec<usize>], old: usize, new: usize) -> Changes {
    let (mut x, mut y) = (old, new);
    let mut changes = Changes::default();
    let (mut out, mut came) = (0, 0);
    for (apart, far) in before.iter().enumerate().skip(1).rev() {
        // `far` has diagonal -apart first.
        let k = x + apart - y;
        let down = is_down(far, k, apart, apart);
        let at = if down { far[k + 1] } else { far[k - 1] };
        let to = if down { at } else { at + 1 };
        if x > to {
            // Lines that stay lie between this change and the one after it.
            changes.add(std::mem::take(&mut out), std::mem::take(&mut came));
        }
        y = to + apart - k;
        if down {
            (came, y) = (came + 1, y - 1);
        } else {
            out += 1;
        }
        x = at;
    }
    changes.add(out, came);
    changes
}

#[cfg(test)]
mod tests {
    use super::{Changes, changes};

    fn of(old: &str, new: &str) -> (usize, usize, usize) {
        let Changes { changed, added, removed } = changes(old.as_bytes(), new.as_bytes());
        (changed, added, removed)
    }

    #[test]
    fn lines_are_counted_as_a_person_would() {
        for (old, new, counts) in [
            ("a\nb\nc\n", "a\nb\nc\n", (0, 0, 0)),
            ("a\nb\nc\n", "a\nB\nc\n", (1, 0, 0)),
            ("a\nb\nc\n", "a\nb\nx\nc\n", (0, 1, 0)),
            ("a\nb\nc\n", "a\nc\n", (0, 0, 1)),
            ("a\nb\nc\nd\ne\n", "A\nb\nc\nD\ne\nf\n", (2, 1, 0)),
            ("", "a\nb\n", (0, 2, 0)),
            ("a\nb\n", "", (0, 0, 2)),
            ("a\nb\nc\nd\n", "x\nb\nd\ny\n", (1, 1, 1)),
            // The end of a line counts, and the last one's too.
            ("a\nb\n", "a\r\nb\r\n", (2, 0, 0)),
            ("a\nb\n", "a\nb", (1, 0, 0)),
        ] {
            assert_eq!(of(old, new), counts, "{old:?} {new:?}");
        }
    }

    #[test]
    fn no_way_is_shorter_than_the_one_that_is_counted() {
        // The fewest lines taken out and put in, by the table of all ways.
        fn fewest(old: &[u8], new: &[u8]) -> usize {
            let mut row: Vec<usize> = (0..=new.len()).collect();
            for (x, a) in old.iter().enumerate() {
                let mut corner = std::mem::replace(&mut row[0], x + 1);
                for (y, b) in new.iter().enumerate() {
                    let above = row[y + 1];
                    row[y + 1] = if a == b { corner } else { above.min(row[y]) + 1 };
                    corner = above;
                }
            }
            row[new.len()]
        }
        let mut seed = 0x9e37_79b9_u32;
        let mut text = |most: u32| -> Vec<u8> {
            let mut next = || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                seed >> 16
            };
            (0..next() % most).map(|_| b'a' + (next() % 3) as u8).collect()
        };
        let lines = |text: &[u8]| -> Vec<u8> { text.iter().flat_map(|&c| [c, b'\n']).collect() };
        for _ in 0..3000 {
            let (old, new) = (text(12), text(12));
            let Changes { changed, added, removed } = changes(&lines(&old), &lines(&new));
            assert_eq!(2 * changed + added + removed, fewest(&old, &new), "{old:?} {new:?}");
            assert_eq!(old.len() + added, new.len() + removed);
        }
    }

    #[test]
    fn texts_that_have_nothing_in_common_are_told_soon() {
        let many = |from: usize| -> String {
            let lines: Vec<String> = (from..from + 200_000).map(|line| line.to_string()).collect();
            lines.join("\n")
        };
        assert_eq!(of(&many(0), &many(1_000_000)), (200_000, 0, 0));
        // Many ways of the same length, each a long one.
        let same = "a\n".repeat(500_000);
        let (one, other) = (format!("x\n{same}b\n"), format!("{same}{same}c\n"));
        let begun = std::time::Instant::now();
        assert!(of(&one, &other).1 >= 499_999);
        assert!(begun.elapsed().as_secs() < 20, "{:?}", begun.elapsed());
    }

    #[test]
    fn the_words_say_what_there_is() {
        let words = |changed, added, removed| Changes { changed, added, removed }.words();
        assert_eq!(words(2, 1, 0).unwrap(), "2 lines changed, 1 added");
        assert_eq!(words(0, 1, 3).unwrap(), "1 line added, 3 removed");
        assert_eq!(words(1, 0, 0).unwrap(), "1 line changed");
        assert_eq!(words(0, 0, 0), None);
    }
}
