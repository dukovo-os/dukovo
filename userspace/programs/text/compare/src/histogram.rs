// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which lines two texts have in common, chosen as Git's `histogram` does:
//! the longest run of equal lines that holds the rarest line stays, then the
//! same is asked of what lies before it and after it.
//!
//! The idea is that of JGit's `HistogramDiffIndex` by Shawn Pearce, from which
//! Git has its own: count each line of the old stretch, grow a run around each
//! pair of equal lines, and keep the run that is longer or holds a rarer line.
//! The code is written anew for lines that have numbers. Which places it looks
//! at, in which order, and which of two runs it keeps are as there (`find`,
//! `longest_of_the_rarest` and `grown`), since any other choice marks other
//! lines.
//!
//! The search is this crate's own, as a merge has to come out as Git's does
//! to the line, and the histogram of `imara-diff` 0.2 differs from Git's
//! where a line repeats: it counts no line of the equal ends of two files,
//! and passes over some of a line's other places. Where the rarest line of a
//! stretch is found more than [`OFTEN`] times there, Git leaves it to Myers'
//! search, and so does this, with that of `imara-diff`.
//!
//! # No text takes too long
//!
//! The search reads a stretch again for each run it finds, which for a text
//! with every second line changed grows with the square. So it counts the
//! lines it looks at, and after [`WORK_LEAST`] and [`WORK_FOR_LINE`] for each
//! line leaves the rest to Myers' search too. After an eighth of that it
//! looks how far it came, and leaves the rest at once if it would not get to
//! the end (`gets_nowhere`). Myers' search grows with the square
//! for texts of a few lines that come again and again, in spite of its own
//! heuristics, so it gets no more than [`MYERS_MAX`] lines at once: a longer
//! stretch is cut first, at the lines that both texts have exactly once, and
//! where there are none into pieces of one length. Only texts of many
//! thousand lines come so far. The changes found are right there as well, if
//! not always the ones Git shows.

use std::ops::Range;

use imara_diff::{Algorithm, Diff, Token};

/// A line found more often than this in a stretch says little about what
/// belongs together.
const OFTEN: u32 = 64;

/// The lines looked at before the search gives up, for texts of any length:
/// about a fifth of a second.
const WORK_LEAST: u64 = 24_000_000;

/// The lines looked at for each line of both texts before the search gives
/// up. Halving the texts again and again looks at 30 for a billion lines.
const WORK_FOR_LINE: u64 = 48;

/// The lines of both texts that Myers' search gets at once, which keep it
/// busy for 40 ms at most.
const MYERS_MAX: usize = 16 * 1024;

/// The end of a list of a line's places.
const NONE: u32 = u32::MAX;

/// Which lines changed, by number, in the old and in the new text.
pub(crate) struct Changed {
    pub old: Vec<bool>,
    pub new: Vec<bool>,
}

/// Finds the changed lines of two texts whose lines were given numbers below
/// `numbers`, equal lines the same one.
pub(crate) fn changed(old: &[Token], new: &[Token], numbers: u32) -> Changed {
    let mut search = Search::new(old, new, numbers);
    search.run();
    search.changed
}

/// A stretch of both texts, or a run of lines they share.
#[derive(Clone)]
struct Stretch {
    old: Range<usize>,
    new: Range<usize>,
}

impl Stretch {
    fn len(&self) -> usize {
        self.old.len() + self.new.len()
    }
}

enum Found {
    Run(Stretch),
    NothingShared,
    /// What the two share is found too often to choose by, or the work is
    /// used up.
    GaveUp,
}

struct Search<'a> {
    old: &'a [Token],
    new: &'a [Token],
    /// By a line's number: its first place in the stretch of the old text.
    first: Vec<u32>,
    /// By a line's number: how often the stretch of the old text has it.
    count: Vec<u32>,
    /// By a line of the old text: the next place of an equal one.
    next: Vec<u32>,
    /// By a line's number: its place in a stretch of the new text and how
    /// often it is there. Empty until a stretch is cut.
    in_new: Vec<(u32, u32)>,
    /// The lines that may still be looked at.
    work: u64,
    /// Whether it gave up before that was used up.
    gave_up: bool,
    numbers: u32,
    changed: Changed,
}

impl<'a> Search<'a> {
    fn new(old: &'a [Token], new: &'a [Token], numbers: u32) -> Self {
        Self {
            old,
            new,
            first: vec![NONE; numbers as usize],
            count: vec![0; numbers as usize],
            next: vec![NONE; old.len()],
            in_new: Vec::new(),
            work: WORK_LEAST + WORK_FOR_LINE * (old.len() as u64 + new.len() as u64),
            gave_up: false,
            numbers,
            changed: Changed { old: vec![false; old.len()], new: vec![false; new.len()] },
        }
    }

    fn run(&mut self) {
        let whole = Stretch { old: 0..self.old.len(), new: 0..self.new.len() };
        let (all, mut look_at) = (whole.len(), Some(self.work - self.work / 8));
        let mut left = vec![whole];
        while let Some(stretch) = left.pop() {
            if look_at.is_some_and(|work| self.work <= work) {
                look_at = None;
                let open = stretch.len() + left.iter().map(Stretch::len).sum::<usize>();
                self.gave_up = gets_nowhere(all, open);
            }
            if stretch.old.is_empty() || stretch.new.is_empty() {
                self.all_changed(&stretch);
                continue;
            }
            match self.find(&stretch) {
                Found::NothingShared => self.all_changed(&stretch),
                Found::GaveUp => self.find_quickly(stretch),
                Found::Run(run) => {
                    left.push(Stretch {
                        old: run.old.end..stretch.old.end,
                        new: run.new.end..stretch.new.end,
                    });
                    left.push(Stretch {
                        old: stretch.old.start..run.old.start,
                        new: stretch.new.start..run.new.start,
                    });
                }
            }
        }
    }

    fn all_changed(&mut self, stretch: &Stretch) {
        self.changed.old[stretch.old.clone()].fill(true);
        self.changed.new[stretch.new.clone()].fill(true);
    }

    /// Finds the changes of a stretch of any length in a time that grows with
    /// it.
    fn find_quickly(&mut self, mut stretch: Stretch) {
        let same = |(old, new): &(&Token, &Token)| old == new;
        let (old, new) = (&self.old[stretch.old.clone()], &self.new[stretch.new.clone()]);
        let start = old.iter().zip(new).take_while(same).count();
        let most = old.len().min(new.len()) - start;
        let end = old.iter().rev().zip(new.iter().rev()).take(most).take_while(same).count();
        stretch.old = stretch.old.start + start..stretch.old.end - end;
        stretch.new = stretch.new.start + start..stretch.new.end - end;
        if stretch.len() <= MYERS_MAX {
            return self.leave_to_myers(&stretch);
        }
        let (mut old, mut new) = (stretch.old.start, stretch.new.start);
        let ends = (stretch.old.end, stretch.new.end);
        for (old_line, new_line) in self.only_once(&stretch).into_iter().chain([ends]) {
            let between = Stretch { old: old..old_line, new: new..new_line };
            let count = between.len().div_ceil(MYERS_MAX);
            for piece in 0..count {
                let part = |range: &Range<usize>| {
                    let at = |piece: usize| range.start + range.len() * piece / count;
                    at(piece)..at(piece + 1)
                };
                self.leave_to_myers(&Stretch { old: part(&between.old), new: part(&between.new) });
            }
            (old, new) = (old_line + 1, new_line + 1);
        }
    }

    /// The longest chain of lines that each text has exactly once in a
    /// stretch, in the same order in both.
    fn only_once(&mut self, stretch: &Stretch) -> Vec<(usize, usize)> {
        self.in_new.resize(self.numbers as usize, (0, 0));
        for line in stretch.new.clone() {
            let (place, count) = &mut self.in_new[self.new[line].0 as usize];
            (*place, *count) = (line as u32, *count + 1);
        }
        for line in stretch.old.clone() {
            self.count[self.old[line].0 as usize] += 1;
        }
        let pairs: Vec<(usize, usize)> = stretch
            .old
            .clone()
            .filter_map(|line| {
                let number = self.old[line].0 as usize;
                let (place, count) = self.in_new[number];
                (self.count[number] == 1 && count == 1).then_some((line, place as usize))
            })
            .collect();
        for line in stretch.new.clone() {
            self.in_new[self.new[line].0 as usize] = (0, 0);
        }
        for line in stretch.old.clone() {
            self.count[self.old[line].0 as usize] = 0;
        }
        longest_rising(&pairs)
    }

    /// Myers' search sets aside room for every number up to the highest it
    /// sees, so the lines of the stretch get numbers of their own.
    fn leave_to_myers(&mut self, stretch: &Stretch) {
        let lines = [&self.old[stretch.old.clone()], &self.new[stretch.new.clone()]];
        let mut numbers = 0;
        let [old, new] = lines.map(|lines| {
            let number = |line: &Token| {
                let number = &mut self.count[line.0 as usize];
                if *number == 0 {
                    numbers += 1;
                    *number = numbers;
                }
                Token(*number - 1)
            };
            lines.iter().map(number).collect::<Vec<_>>()
        });
        for line in lines.into_iter().flatten() {
            self.count[line.0 as usize] = 0;
        }
        let mut diff = Diff::default();
        diff.compute_with(Algorithm::Myers, &old, &new, numbers);
        for (at, line) in stretch.old.clone().enumerate() {
            self.changed.old[line] = diff.is_removed(at as u32);
        }
        for (at, line) in stretch.new.clone().enumerate() {
            self.changed.new[line] = diff.is_added(at as u32);
        }
    }

    /// The run of equal lines that stays in a stretch of both texts.
    fn find(&mut self, stretch: &Stretch) -> Found {
        let lines = stretch.len() as u64;
        if self.gave_up || self.work < lines {
            return Found::GaveUp;
        }
        self.work -= lines;
        for line in stretch.old.clone().rev() {
            let number = self.old[line].0 as usize;
            self.next[line] = self.first[number];
            self.first[number] = line as u32;
            self.count[number] += 1;
        }
        let found = self.longest_of_the_rarest(stretch);
        for line in stretch.old.clone() {
            let number = self.old[line].0 as usize;
            self.first[number] = NONE;
            self.count[number] = 0;
        }
        found
    }

    fn longest_of_the_rarest(&mut self, stretch: &Stretch) -> Found {
        let mut best: Option<Stretch> = None;
        let mut best_count = OFTEN + 1;
        let mut shared = false;
        let mut line = stretch.new.start;
        while line < stretch.new.end {
            let number = self.new[line].0 as usize;
            let mut after = line + 1;
            shared |= self.count[number] > 0;
            if (1..=best_count).contains(&self.count[number]) {
                let mut place = self.first[number];
                while place != NONE {
                    let (run, rarest) = self.grown(stretch, place as usize, line);
                    self.work = self.work.saturating_sub(run.old.len() as u64);
                    if self.work == 0 {
                        return Found::GaveUp;
                    }
                    after = after.max(run.new.end);
                    let old_end = run.old.end as u32;
                    let longest = best.as_ref().map_or(1, |best| best.old.len());
                    if run.old.len() > longest || rarest < best_count {
                        best_count = rarest;
                        best = Some(run);
                    }
                    place = self.next[place as usize];
                    while place != NONE && place < old_end {
                        place = self.next[place as usize];
                    }
                }
            }
            line = after;
        }
        match best {
            Some(run) if best_count <= OFTEN => Found::Run(run),
            _ if shared => Found::GaveUp,
            _ => Found::NothingShared,
        }
    }

    /// The equal lines around one equal pair, and how often the rarest of
    /// them is found.
    fn grown(&self, stretch: &Stretch, old: usize, new: usize) -> (Stretch, u32) {
        let mut run = Stretch { old: old..old + 1, new: new..new + 1 };
        let mut rarest = self.count[self.old[old].0 as usize];
        while run.old.start > stretch.old.start
            && run.new.start > stretch.new.start
            && self.old[run.old.start - 1] == self.new[run.new.start - 1]
        {
            run.old.start -= 1;
            run.new.start -= 1;
            rarest = rarest.min(self.count[self.old[run.old.start].0 as usize]);
        }
        while run.old.end < stretch.old.end
            && run.new.end < stretch.new.end
            && self.old[run.old.end] == self.new[run.new.end]
        {
            rarest = rarest.min(self.count[self.old[run.old.end].0 as usize]);
            run.old.end += 1;
            run.new.end += 1;
        }
        (run, rarest)
    }
}

/// Whether a search that has `open` of `all` lines before it after an eighth
/// of its work would not come to the end with the rest. Each run that it finds
/// costs a look at every open line, so with runs of one length the work done
/// is to all the work as `all² - open²` is to `all²`. One that just ends has
/// settled a fifteenth of the lines by then: under half of that is no chance.
fn gets_nowhere(all: usize, open: usize) -> bool {
    all - open < all / 32
}

/// The longest chain of pairs whose second numbers rise as the first do.
fn longest_rising(pairs: &[(usize, usize)]) -> Vec<(usize, usize)> {
    // The pair that ends the best chain of each length, and the one before
    // each pair in its chain.
    let mut ends: Vec<usize> = Vec::new();
    let mut before = vec![usize::MAX; pairs.len()];
    for (at, pair) in pairs.iter().enumerate() {
        let length = ends.partition_point(|end| pairs[*end].1 < pair.1);
        if length > 0 {
            before[at] = ends[length - 1];
        }
        match ends.get_mut(length) {
            Some(end) => *end = at,
            None => ends.push(at),
        }
    }
    let mut chain = Vec::with_capacity(ends.len());
    let mut at = ends.last().copied();
    while let Some(pair) = at {
        chain.push(pairs[pair]);
        at = Some(before[pair]).filter(|before| *before != usize::MAX);
    }
    chain.reverse();
    chain
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is left unchanged of each text, which has to be the same.
    fn unchanged(old: &[u32], new: &[u32], numbers: u32) -> usize {
        let tokens = |text: &[u32]| text.iter().map(|line| Token(*line)).collect::<Vec<_>>();
        let (old, new) = (tokens(old), tokens(new));
        let changed = changed(&old, &new, numbers);
        let left = |lines: &[Token], changed: &[bool]| -> Vec<Token> {
            lines.iter().zip(changed).filter(|(_, changed)| !**changed).map(|(l, _)| *l).collect()
        };
        let kept = left(&old, &changed.old);
        assert_eq!(kept, left(&new, &changed.new));
        kept.len()
    }

    #[test]
    fn a_long_text_of_few_lines_is_cut_into_pieces() {
        let old: Vec<u32> = (0..60_000).map(|at| at % 3).collect();
        let new: Vec<u32> = (0..80_000).map(|at| [2, 0, 1, 1][at % 4]).collect();
        assert!(unchanged(&old, &new, 3) > 50_000);
    }

    #[test]
    fn a_long_text_is_cut_at_the_lines_it_has_once() {
        // Between two lines found once are two hundred that come again, and the
        // new text has one of those more each time.
        let text = |more: u32| -> Vec<u32> {
            (0..300)
                .flat_map(|part| {
                    let again = (0..200 + more).map(|line| line % 2);
                    std::iter::once(2 + part).chain(again)
                })
                .collect()
        };
        let (old, new) = (text(0), text(1));
        assert_eq!(unchanged(&old, &new, 302), old.len());
    }

    /// Every fifth line is another, so each run that is found has four lines.
    #[test]
    fn a_search_that_would_not_come_to_the_end_gives_up_early() {
        for (lines, gives_up) in [(10_000, false), (100_000, true)] {
            let old: Vec<Token> = (0..lines).map(Token).collect();
            let new: Vec<Token> =
                (0..lines).map(|at| Token(if at % 5 == 2 { lines + at } else { at })).collect();
            let mut search = Search::new(&old, &new, 2 * lines);
            let most = search.work;
            search.run();
            assert_eq!(search.gave_up, gives_up, "{lines} lines");
            if gives_up {
                assert!(search.work > most / 4 * 3, "{} of {most} was left", search.work);
            }
            for changed in [&search.changed.old, &search.changed.new] {
                assert!(changed.iter().enumerate().all(|(at, is)| *is == (at % 5 == 2)));
            }
        }
    }

    #[test]
    fn the_longest_rising_chain_is_found() {
        let pairs = [(0, 5), (1, 1), (2, 2), (3, 9), (4, 3), (5, 4), (6, 0)];
        assert_eq!(longest_rising(&pairs), [(1, 1), (2, 2), (4, 3), (5, 4)]);
        assert_eq!(longest_rising(&[]), []);
    }
}
