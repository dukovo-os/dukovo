// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-FileCopyrightText: 2022 Pascal Kuthe
// SPDX-License-Identifier: Apache-2.0

//! Where a change begins when it could begin at several lines. A function
//! added after one that ends alike can be marked from its own first line or
//! from the brace before it: the change slides. It is put where Git puts it:
//! beside a change of the other text if it can reach one, else where the
//! indents say that a part of the text ends, if that is asked for, else as far
//! down as it goes. Changes that meet while they slide become one.
//!
//! After `postprocess.rs` and `slider_heuristic.rs` of `imara-diff` 0.2, which
//! take changes of their own crate alone and weigh the last line of a text
//! in another way than Git.

use imara_diff::Token;

use crate::histogram::Changed;
use crate::lines::{Lines, is_space};

/// How far up a change is tried, in lines.
const TRIED_MAX: usize = 100;

/// Blank lines counted around a place.
const BLANKS_MAX: i32 = 20;

/// The widest indent told apart.
const INDENT_MAX: i32 = 200;

/// The bytes read for a line's indent. A line of more spaces than this is
/// as good as blank.
const INDENT_READ: usize = 4096;

/// The indent of a line that is blank, or of no line.
const BLANK: i32 = -1;

/// Slides the changes of both texts. Their lines are for the indents; without
/// them changes go as far down as they can.
pub(crate) fn slide(
    changed: &mut Changed,
    old: &[Token],
    new: &[Token],
    texts: Option<(&Lines<'_>, &Lines<'_>)>,
) {
    slide_one(&mut changed.old, &changed.new, old, texts.map(|(old, _)| old));
    slide_one(&mut changed.new, &changed.old, new, texts.map(|(_, new)| new));
}

/// The lines between two unchanged ones, or at an end of the text: a change,
/// or nothing. The groups of both texts match one to one, as the unchanged
/// lines do.
struct Group {
    start: usize,
    end: usize,
}

impl Group {
    fn first(changed: &[bool]) -> Self {
        Self { start: 0, end: run_end(changed, 0) }
    }

    fn is_empty(&self) -> bool {
        self.start == self.end
    }

    fn move_on(&mut self, changed: &[bool]) -> bool {
        if self.end == changed.len() {
            return false;
        }
        self.start = self.end + 1;
        self.end = run_end(changed, self.start);
        true
    }

    fn move_back(&mut self, changed: &[bool]) {
        self.end = self.start - 1;
        self.start = run_start(changed, self.end);
    }

    /// Moves the change up a line, and takes in one that it meets.
    fn up(&mut self, changed: &mut [bool], lines: &[Token]) -> bool {
        if self.start == 0 || lines[self.start - 1] != lines[self.end - 1] {
            return false;
        }
        changed[self.start - 1] = true;
        changed[self.end - 1] = false;
        self.start = run_start(changed, self.start - 1);
        self.end -= 1;
        true
    }

    /// Moves the change down a line, and takes in one that it meets.
    fn down(&mut self, changed: &mut [bool], lines: &[Token]) -> bool {
        if self.end == lines.len() || lines[self.start] != lines[self.end] {
            return false;
        }
        changed[self.start] = false;
        changed[self.end] = true;
        self.start += 1;
        self.end = run_end(changed, self.end + 1);
        true
    }
}

fn run_end(changed: &[bool], from: usize) -> usize {
    from + changed[from..].iter().take_while(|changed| **changed).count()
}

fn run_start(changed: &[bool], to: usize) -> usize {
    to - changed[..to].iter().rev().take_while(|changed| **changed).count()
}

fn slide_one(changed: &mut [bool], others: &[bool], lines: &[Token], text: Option<&Lines<'_>>) {
    let mut group = Group::first(changed);
    let mut other = Group::first(others);
    loop {
        if !group.is_empty() {
            slide_group(&mut group, &mut other, changed, others, lines, text);
        }
        if !group.move_on(changed) {
            return;
        }
        other.move_on(others);
    }
}

fn slide_group(
    group: &mut Group,
    other: &mut Group,
    changed: &mut [bool],
    others: &[bool],
    lines: &[Token],
    text: Option<&Lines<'_>>,
) {
    let (highest, size, beside_other) = loop {
        let size = group.end - group.start;
        while group.up(changed, lines) {
            other.move_back(others);
        }
        let highest = group.end;
        let mut beside_other = !other.is_empty();
        while group.down(changed, lines) {
            other.move_on(others);
            beside_other |= !other.is_empty();
        }
        if group.end - group.start == size {
            break (highest, size, beside_other);
        }
    };
    if group.end == highest {
        return;
    }
    if beside_other {
        while other.is_empty() && group.up(changed, lines) {
            other.move_back(others);
        }
    } else if let Some(text) = text {
        let from = highest.max(group.end - size - 1).max(group.end.saturating_sub(TRIED_MAX));
        let indent = |at: usize| {
            if at < lines.len() { indent_width(text.line(at as u32)) } else { BLANK }
        };
        let best = best_end(from..=group.end, size, lines.len(), &indent);
        while group.end > best && group.up(changed, lines) {
            other.move_back(others);
        }
    }
}

/// The end that suits a change of `size` lines best. The lowest wins a tie.
fn best_end(
    ends: std::ops::RangeInclusive<usize>,
    size: usize,
    lines: usize,
    indent: &dyn Fn(usize) -> i32,
) -> usize {
    let mut best = (*ends.start(), None::<Cut>);
    for end in ends {
        let cut = Cut::at(end, lines, indent).with(&Cut::at(end - size, lines, indent));
        if best.1.as_ref().is_none_or(|best| cut.suits_as_well_as(best)) {
            best = (end, Some(cut));
        }
    }
    best.0
}

/// How badly a text is cut at a place: the numbers are those Git's authors
/// found by asking people where they would cut.
struct Cut {
    indent: i32,
    penalty: i32,
}

impl Cut {
    /// A cut before line `at` of `lines`.
    fn at(at: usize, lines: usize, indent: &dyn Fn(usize) -> i32) -> Self {
        let here = indent(at);
        let (blanks_before, before) = nearest(&mut (0..at).rev(), indent);
        let (blanks_after, after) = nearest(&mut (at + 1..lines), indent);
        let blanks_here = if here == BLANK { 1 + blanks_after } else { 0 };
        let blanks = blanks_before + blanks_here;
        let beside_blanks = blanks != 0;

        let mut penalty = -30 * blanks + 6 * blanks_here;
        if before == BLANK && blanks_before == 0 {
            penalty += 1;
        }
        if at >= lines {
            penalty += 21;
        }
        let effective = if here == BLANK { after } else { here };
        if effective != BLANK && before != BLANK {
            penalty += match effective.cmp(&before) {
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater if beside_blanks => 10,
                std::cmp::Ordering::Greater => -4,
                std::cmp::Ordering::Less if beside_blanks => 17,
                std::cmp::Ordering::Less if after != BLANK && after > effective => 24,
                std::cmp::Ordering::Less => 23,
            };
        }
        Self { indent: effective, penalty }
    }

    fn with(self, other: &Self) -> Self {
        Self { indent: self.indent + other.indent, penalty: self.penalty + other.penalty }
    }

    fn suits_as_well_as(&self, best: &Self) -> bool {
        60 * (self.indent - best.indent).signum() + self.penalty - best.penalty <= 0
    }
}

/// The blank lines up to the nearest other one, and the indent of that.
fn nearest(places: &mut dyn Iterator<Item = usize>, indent: &dyn Fn(usize) -> i32) -> (i32, i32) {
    let mut blanks = 0;
    for place in places {
        let found = indent(place);
        if found != BLANK {
            return (blanks, found);
        }
        blanks += 1;
        if blanks == BLANKS_MAX {
            return (blanks, 0);
        }
    }
    (blanks, BLANK)
}

fn indent_width(line: &[u8]) -> i32 {
    let mut width = 0;
    for &byte in line.iter().take(INDENT_READ) {
        match byte {
            b' ' => width += 1,
            b'\t' => width += 8 - width % 8,
            _ if is_space(byte) => {}
            _ => return width,
        }
        if width >= INDENT_MAX {
            return INDENT_MAX;
        }
    }
    BLANK
}
