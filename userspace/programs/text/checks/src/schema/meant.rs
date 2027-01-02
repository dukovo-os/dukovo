// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Values as sentences show them, whether two are the same, and which name a
//! person who wrote another one likely meant.

use std::fmt::Write as _;

use crate::tree::{NodeId, Tree, Value};
use crate::what::excerpt;

/// The longest name that is compared with the schema's for what was meant.
const MEANT_MAX: usize = 64;

/// The most bytes that a value takes written out to be compared. Aliases of
/// YAML multiply, and written out they would fill any memory.
const COMPARED_MAX: usize = 64 * 1024;

/// A plain value as a person writes it.
pub(super) fn written(tree: &Tree, value: NodeId) -> String {
    match &tree.nodes[value].value {
        Value::Null => "null".to_string(),
        Value::Bool(truth) => truth.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(string) => format!("\"{}\"", excerpt(string)),
        Value::Date => "a date".to_string(),
        Value::Array(_) => "[…]".to_string(),
        Value::Object(_) => "{…}".to_string(),
    }
}

/// The name among `names` that `found` is a slip of, if one is close enough:
/// a letter off in a short name, two or three in a longer one. `over` is
/// asked before each and ends the search.
pub(super) fn nearest<'n>(
    found: &str,
    names: impl Iterator<Item = &'n str>,
    mut over: impl FnMut() -> bool,
) -> Option<&'n str> {
    let length = found.chars().count();
    if length == 0 || length > MEANT_MAX {
        return None;
    }
    // Something of the name has to be left, or `b` would be a slip of `a`.
    let most = (length / 3).clamp(1, 3).min(length - 1);
    names
        .take_while(|_| !over())
        .filter(|name| name.len() <= 4 * MEANT_MAX && *name != found)
        .map(|name| (distance(found, name), name))
        .filter(|&(distance, _)| distance <= most)
        .min_by_key(|&(distance, _)| distance)
        .map(|(_, name)| name)
}

/// The fewest letters added, taken out, changed or swapped with their
/// neighbor that turn `one` into `other`, case aside.
fn distance(one: &str, other: &str) -> usize {
    let one: Vec<char> = one.chars().flat_map(char::to_lowercase).collect();
    let other: Vec<char> = other.chars().flat_map(char::to_lowercase).collect();
    let mut two_back = vec![0; other.len() + 1];
    let mut back: Vec<usize> = (0..=other.len()).collect();
    for i in 1..=one.len() {
        let mut row = vec![i; other.len() + 1];
        for j in 1..=other.len() {
            let changed = back[j - 1] + usize::from(one[i - 1] != other[j - 1]);
            row[j] = changed.min(back[j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && one[i - 1] == other[j - 2] && one[i - 2] == other[j - 1] {
                row[j] = row[j].min(two_back[j - 2] + 1);
            }
        }
        two_back = std::mem::replace(&mut back, row);
    }
    back[other.len()]
}

/// `value` written out, so that two values are the same where these are: keys
/// in one order and each string with its length. `text` is the file's, by
/// which dates are told apart. None where that would grow too large or
/// something in it only the file's program can tell.
pub(super) fn whole(tree: &Tree, value: NodeId, text: &str) -> Option<String> {
    enum Part<'a> {
        Value(NodeId),
        Key(&'a str),
        End,
    }
    let mut out = String::new();
    let mut waiting = vec![Part::Value(value)];
    while let Some(part) = waiting.pop() {
        if out.len() + waiting.len() > COMPARED_MAX {
            return None;
        }
        let id = match part {
            Part::Value(id) => id,
            Part::Key(key) => {
                write!(out, "{}:{key}", key.len()).ok()?;
                continue;
            }
            Part::End => {
                out.push(')');
                continue;
            }
        };
        if tree.unknown.contains(&id) {
            return None;
        }
        let node = &tree.nodes[id];
        match &node.value {
            Value::Null => out.push('n'),
            Value::Bool(truth) => out.push(if *truth { 't' } else { 'f' }),
            Value::Number(number) => write!(out, "#{number};").ok()?,
            Value::String(string) => write!(out, "\"{}:{string}", string.len()).ok()?,
            Value::Date => write!(out, "d{};", &text[node.range.clone()]).ok()?,
            Value::Array(items) => {
                out.push('[');
                waiting.push(Part::End);
                waiting.extend(items.iter().rev().map(|&item| Part::Value(item)));
            }
            Value::Object(members) => {
                out.push('{');
                waiting.push(Part::End);
                let mut members: Vec<_> = members.iter().collect();
                members.sort_by(|one, other| other.key.cmp(&one.key));
                for member in members {
                    waiting.push(Part::Value(member.value));
                    waiting.push(Part::Key(&member.key));
                }
            }
        }
    }
    Some(out)
}
