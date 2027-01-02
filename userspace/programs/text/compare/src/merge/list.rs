// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`Rule::List`](super::Rule::List): what two sides added to one list, one
//! below the other. Two lines with one key, or that import one name, are not
//! for a rule to choose from.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use super::join::Joined;
use super::structure::{List, Structure, Structures};
use super::texts::{Text, Texts};
use super::{Ranges, Side};
use crate::lines::{is_blank, is_space};

/// The items of the longest list that is joined. For each place in a list all
/// its items are read, so that a list of every line of a long text would take
/// a time that grows with the square.
const ITEMS_MAX: usize = 4096;

/// An item of a list on lines of its own.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Item<'a> {
    indent: &'a [u8],
    text: &'a [u8],
    key: &'a [u8],
    /// The item without what is above its key.
    from_key: &'a [u8],
}

/// The items of a list that a place has in one text.
struct Held<'a> {
    list: &'a List,
    all: &'a [u8],
    items: Vec<Item<'a>>,
    /// The number of the first of them in the list.
    first: usize,
    /// Whether the last of them is the list's last.
    at_end: bool,
    /// Whether a separator follows the last of them.
    separated: bool,
}

impl<'a> Held<'a> {
    /// Nothing, where the lines hold anything but whole items of one list
    /// without an order, each on lines of its own.
    fn of(text: &'a Text, structure: &'a Structure, lines: &Range<u32>) -> Option<Self> {
        let all = text.all();
        let range = text.bytes(lines);
        let start = range.start + all[range.clone()].iter().position(|byte| !is_space(*byte))?;
        let holds = |list: &&List| {
            list.range.contains(&start)
                && (range.end <= list.range.end
                    || is_between(&all[list.range.end..range.end], &list.separator))
        };
        let list = structure.lists.iter().filter(holds).min_by_key(|list| list.range.len())?;
        if list.ordered || list.items.len() > ITEMS_MAX {
            return None;
        }
        let mut items = Vec::new();
        let mut line_start = range.start;
        let (mut first, mut at_end, mut separated) = (None, false, false);
        let inside =
            |(_, item): &(usize, &Range<usize>)| item.start < range.end && item.end > range.start;
        let mut inside = list.items.iter().enumerate().filter(inside).peekable();
        while let Some((number, item)) = inside.next() {
            let indent = all.get(line_start..item.start)?;
            let below = inside.peek().map_or(range.end, |(_, next)| next.start);
            let after = all.get(item.end..below)?;
            let own_lines = after.iter().filter(|byte| **byte == b'\n').count() <= 1
                && (inside.peek().is_none() || after.contains(&b'\n'));
            if !is_blank(indent) || indent.contains(&b'\n') || !own_lines {
                return None;
            }
            if !is_between(after, &list.separator) {
                return None;
            }
            let key = key_of(list, number, all)?;
            let key_start = list.keys.get(number).map_or(item.start, |key| key.start);
            let from_key = all.get(key_start..item.end)?;
            first.get_or_insert(number);
            items.push(Item { indent, text: all.get(item.clone())?, key, from_key });
            at_end = number + 1 == list.items.len();
            separated = !is_blank(after);
            line_start =
                item.end + after.iter().position(|byte| *byte == b'\n').map_or(0, |at| at + 1);
        }
        Some(Self { list, all, items, first: first?, at_end, separated })
    }

    /// The keys of the items of the whole list.
    fn list_keys(&self) -> impl Iterator<Item = &'a [u8]> + '_ {
        (0..self.list.items.len()).filter_map(|number| key_of(self.list, number, self.all))
    }

    /// Whether the items `added` of those that this side added, which come
    /// behind `passed` from before, are in the order of their keys, with the
    /// one above them and the one below. A blank line ends such an order, as
    /// between the groups of `use` lines.
    fn is_in_order(&self, passed: usize, added: &Range<usize>) -> bool {
        let start = self.first + passed + added.start;
        let end = self.first + passed + added.end;
        let follows = |number: usize| {
            let above = number.checked_sub(1).and_then(|above| self.list.items.get(above));
            let between = above.zip(self.list.items.get(number));
            let between = between.and_then(|(above, item)| self.all.get(above.end..item.start));
            between.is_some_and(|text| text.iter().filter(|byte| **byte == b'\n').count() < 2)
        };
        let from = start - usize::from(follows(start));
        let to = end + usize::from(follows(end));
        (from..to).filter_map(|number| key_of(self.list, number, self.all)).is_sorted()
    }

    /// What this side added to the items `before`, by how many of those come
    /// first. Nothing, if it took one out, set one further in or put them in
    /// another order.
    fn added(&self, before: &[Item<'_>]) -> Option<Vec<(usize, Item<'a>)>> {
        let mut passed = 0;
        let mut added = Vec::new();
        for item in &self.items {
            if before.get(passed) == Some(item) {
                passed += 1;
            } else {
                added.push((passed, *item));
            }
        }
        (passed == before.len()).then_some(added)
    }
}

/// Whether bytes are what may stand between two items: spaces and at most one
/// separator.
fn is_between(bytes: &[u8], separator: &str) -> bool {
    let text = bytes.trim_ascii();
    text.is_empty() || text == separator.as_bytes()
}

/// What tells an item of a list from the others, as the grammar says, without
/// quotes: `"near"` and `near` are one key of a table.
fn key_of<'a>(list: &List, number: usize, all: &'a [u8]) -> Option<&'a [u8]> {
    let key = match list.keys.get(number) {
        Some(key) => all.get(key.clone()),
        None => all.get(list.items[number].clone()).map(item_key),
    };
    key.map(|key| match key {
        [first @ (b'"' | b'\''), within @ .., last] if first == last => within,
        key => key,
    })
}

/// What tells an item from the others by its text alone: the key of `key = value`,
/// the path of `use path::{names}`, or all of it.
fn item_key(item: &[u8]) -> &[u8] {
    let quoted = item.first().filter(|first| matches!(first, b'"' | b'\''));
    if let Some(quote) = quoted
        && let Some(end) = item[1..].iter().position(|byte| byte == quote)
    {
        return &item[..end + 2];
    }
    let ends = |at: usize| match item[at] {
        b'=' | b'{' | b'(' => true,
        b':' => item.get(at + 1) != Some(&b':') && (at == 0 || item[at - 1] != b':'),
        _ => false,
    };
    let end = (0..item.len()).find(|at| ends(*at)).unwrap_or(item.len());
    let key = item[..end].trim_ascii_end();
    key.strip_suffix(b"::").unwrap_or(key)
}

/// What `key` begins with before each `::` and `.` in it.
fn shorter_keys(key: &[u8]) -> impl Iterator<Item = &[u8]> {
    let ends = |at: &usize| key[*at] == b'.' || key[*at..].starts_with(b"::");
    (1..key.len()).filter(ends).map(|end| &key[..end])
}

/// The names that an item imports, if it is one that does, as `use a::near;`
/// and `from a import near, far as away`: the last of each path. An item with a
/// value, as `near = 1`, is none.
fn names_given<'a>(item: &Item<'a>, in_lines: bool) -> Vec<&'a [u8]> {
    let is_path = item.key.windows(2).any(|signs| signs == b"::");
    let behind_key = item.from_key[item_key(item.from_key).len()..].trim_ascii_start();
    let has_value = behind_key.starts_with(b"=")
        || behind_key.starts_with(b":") && !behind_key.starts_with(b"::");
    if has_value || !(in_lines || is_path) {
        return Vec::new();
    }
    let in_name = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'_' || !byte.is_ascii();
    let names = item.from_key.chunk_by(|one, next| in_name(one) == in_name(next));
    let mut names = names.filter(|text| !text.trim_ascii().is_empty()).peekable();
    let mut given = Vec::new();
    while let Some(name) = names.next() {
        let ends = names.peek().is_none_or(|next| {
            matches!(next.trim_ascii_start().first(), Some(b',' | b';' | b'}' | b')'))
        });
        if in_name(&name[0]) && ends {
            given.push(name);
        }
    }
    given
}

/// How often each text is there.
fn counted<'t>(texts: impl Iterator<Item = &'t [u8]>) -> HashMap<&'t [u8], usize> {
    let mut counts = HashMap::new();
    for text in texts {
        *counts.entry(text).or_insert(0) += 1;
    }
    counts
}

/// The items that both sides added to one list, one below the other: in the
/// order of their keys where each side put its own in so, else the one side's
/// first.
pub(super) fn joined_list(
    texts: &Texts,
    place: &Ranges,
    structures: &Structures,
) -> Option<Vec<u8>> {
    let held = |side: Side| Held::of(texts.of(side), structures.of(side), &place.of(side));
    let (one, other) = (held(Side::One)?, held(Side::Other)?);
    let before = if is_blank(texts.of(Side::Base).text(place.base.clone())) {
        Vec::new()
    } else {
        held(Side::Base)?.items
    };
    if one.list.separator != other.list.separator || one.at_end != other.at_end {
        return None;
    }
    let (from_one, from_other) = (one.added(&before)?, other.added(&before)?);
    // An item that the other side has too would be there twice, and one with
    // the same key and another value is the person's to choose.
    let clash = |added: &[(usize, Item<'_>)], held: &Held<'_>, here: &[(usize, Item<'_>)]| {
        let twice = counted(here.iter().map(|(_, item)| item.text));
        let same_key = counted(held.list_keys());
        let count = |counts: &HashMap<&[u8], usize>, what| counts.get(what).copied().unwrap_or(0);
        added.iter().any(|(_, item)| count(&same_key, item.key) != count(&twice, item.text))
    };
    if clash(&from_one, &other, &from_other) || clash(&from_other, &one, &from_one) {
        return None;
    }
    // `a::b` and some names of `a` may give the same name.
    let goes_on = |added: &[(usize, Item<'_>)], here: &[(usize, Item<'_>)]| {
        let keys: HashSet<&[u8]> = here.iter().map(|(_, item)| item.key).collect();
        added.iter().any(|(_, item)| shorter_keys(item.key).any(|key| keys.contains(key)))
    };
    if goes_on(&from_one, &from_other) || goes_on(&from_other, &from_one) {
        return None;
    }
    // Two lines that import one name from two places: the last one counts, or
    // none.
    let in_lines = one.list.separator.is_empty();
    let [in_one, in_other] =
        [&from_one, &from_other].map(|added| counted(added.iter().map(|(_, item)| item.text)));
    let given = |added: &[(usize, Item<'_>)], here: &HashMap<&[u8], usize>| {
        let alone = added.iter().filter(|(_, item)| !here.contains_key(item.text));
        let names = alone.flat_map(|(_, item)| names_given(item, in_lines));
        names.map(<[u8]>::to_vec).collect::<HashSet<_>>()
    };
    if !given(&from_one, &in_other).is_disjoint(&given(&from_other, &in_one)) {
        return None;
    }
    let mut items: Vec<Item<'_>> = Vec::new();
    for at in 0..=before.len() {
        let here = |added: &[(usize, Item<'_>)]| {
            let end = |is_above: fn(usize, usize) -> bool| {
                added.partition_point(|(passed, _)| is_above(*passed, at))
            };
            end(|passed, at| passed < at)..end(|passed, at| passed <= at)
        };
        let (by_one, by_other) = (here(&from_one), here(&from_other));
        let in_order = one.is_in_order(at, &by_one) && other.is_in_order(at, &by_other);
        let start = items.len();
        items.extend(from_one[by_one].iter().map(|(_, item)| item));
        let is_new = |item: &&Item<'_>| !in_one.contains_key(item.text);
        items.extend(from_other[by_other].iter().map(|(_, item)| item).filter(is_new));
        if in_order {
            items[start..].sort_by_key(|item| item.key);
        }
        items.extend(before.get(at));
    }
    let separator = one.list.separator.as_bytes();
    let last_separated = !one.at_end || (one.separated && other.separated);
    let mut joined = Joined::new(texts.line_end);
    for (number, item) in items.iter().enumerate() {
        let separated = number + 1 < items.len() || last_separated;
        let separator = if separated { separator } else { b"" };
        joined.push(&[item.indent, item.text, separator, texts.line_end].concat());
    }
    Some(joined.finished(texts, place))
}
