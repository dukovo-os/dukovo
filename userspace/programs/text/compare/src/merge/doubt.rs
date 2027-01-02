// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What two changes that get on well in the text may still be: one thing that
//! both sides did, each in its own way, or lines that both put in at one
//! point. Joined, the first would be there twice, and the second in an order
//! that nobody chose. So no rule takes them, though the answer "both" does.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use super::join::Joining;
use super::regions::{By, Cluster};
use super::texts::Texts;
use super::{Ranges, Side, alike};
use crate::compare::Change;
use crate::lines::{Lines, has_letters};
use crate::pairs::{number_of, pairs};

/// Whether a place that was joined is better left to the person.
pub(super) fn is_doubtful(texts: &Texts, place: &Ranges, joining: &Joining) -> bool {
    let meet = |pair: &[Cluster]| meet_at_one_point(texts, place, &pair[0], &pair[1]);
    let text_of = |side: Side| texts.of(side).text(place.of(side));
    joining.done_twice
        || joining.clusters.windows(2).any(meet)
        || is_done_twice(&joining.text, [Side::One, Side::Other].map(text_of), |name| {
            texts.names_before().contains(&name)
        })
}

/// Whether the two sides of a line that were joined did the same thing in it.
pub(super) fn is_done_twice_in(line: &[u8], [before, one, other]: [&[u8]; 3]) -> bool {
    let known: HashSet<u64> = names(before).collect();
    is_done_twice(line, [one, other], |name| known.contains(&name))
}

/// Whether at least half of the names that are new on one side are new on the
/// other as well, and `joined` has them more often than either: an argument
/// that both added to a call, a name that both import. Of a few words that two
/// paragraphs share there are always more that they do not.
fn is_done_twice(joined: &[u8], sides: [&[u8]; 2], is_known: impl Fn(u64) -> bool) -> bool {
    let counted = |text: &[u8]| {
        let mut counts: HashMap<u64, usize> = HashMap::new();
        for name in names(text) {
            *counts.entry(name).or_insert(0) += 1;
        }
        counts
    };
    let joined = counted(joined);
    let [one, other] = sides.map(|side| {
        let mut new = counted(side);
        new.retain(|name, _| !is_known(*name));
        new
    });
    let is_twice = |(name, times): (&u64, &usize)| {
        let most = other.get(name).map(|others| *others.max(times));
        most.is_some_and(|most| joined.get(name).is_some_and(|times| *times > most))
    };
    let twice = one.iter().filter(|name| is_twice(*name)).count();
    twice > 0 && twice * 2 >= one.len().min(other.len())
}

/// The names and words in a text, each by a number. A letter alone says
/// little of what was done.
pub(super) fn names(text: &[u8]) -> impl Iterator<Item = u64> + '_ {
    let in_name = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'_' || !byte.is_ascii();
    text.split(move |byte| !in_name(byte))
        .filter(|name| name.len() > 1 && has_letters(name))
        .map(number_of)
}

/// Whether two changes beside each other both put lines in between the same
/// two lines from before, though one or both changed such a line as well.
fn meet_at_one_point(texts: &Texts, place: &Ranges, above: &Cluster, below: &Cluster) -> bool {
    above.lines.base.end == below.lines.base.start
        && puts_lines_in(texts, place, above, |paired, new| Some(paired.last()? + 1..new.end))
        && puts_lines_in(texts, place, below, |paired, new| Some(new.start..*paired.first()?))
}

/// Whether a change put lines in at one end of those that it changed: lines
/// that stand by themselves, in the range that `beyond` makes of the lines
/// that were there before and of all the new ones.
fn puts_lines_in(
    texts: &Texts,
    place: &Ranges,
    Cluster { by, lines }: &Cluster,
    beyond: impl Fn(&[u32], &Range<u32>) -> Option<Range<u32>>,
) -> bool {
    let side = match by {
        By::One => Side::One,
        By::Other => Side::Other,
        By::Both => return false,
    };
    if lines.base.is_empty() {
        return true;
    }
    let text = texts.of(side);
    let new = lines.of(side);
    let [before, after] =
        [Side::Base, side].map(|side| Lines::new(texts.of(side).text(place.of(side))));
    let change = Change { old: lines.base.clone(), new: new.clone() };
    let paired: Vec<u32> =
        pairs(&change, &before, &after).into_iter().map(|(_, line)| line).collect();
    let Some(added) = beyond(&paired, &new) else { return false };
    let start = place.of(side).start;
    let added = start + added.start..start + added.end;
    text.iter(added.clone()).any(has_letters) && alike::stands_alone(text, &added)
}
