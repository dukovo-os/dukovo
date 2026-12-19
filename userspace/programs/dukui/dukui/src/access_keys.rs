// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Access keys (section 12 of the design): the letter that presses a
//! button while Alt is held, which the button underlines in its label.
//!
//! [`assign`] gives each label of a window its key, so no two share one.
//! A translator's `.access-key` attribute on the command's message wins;
//! then each label takes its first letter or digit no other label has
//! taken. The host assigns the keys of the buttons a window shows each
//! time its view changes, and hands them to the environment the buttons
//! paint with; [`buttons`] finds the buttons. When a letter is underlined
//! wrongly or Alt plus it does nothing, compare the labels in
//! `WindowHost::access_keys` with the keys this module assigns them.

use std::ops::Range;

use crate::element::{Act, Kind, Node};

/// The key of one label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AccessKey {
    /// The letter or digit that, with Alt, presses the button, in lower
    /// case.
    pub(crate) key: char,
    /// The bytes of the label that the key underlines: none when the
    /// translator chose a key the label does not spell.
    pub(crate) underline: Option<Range<usize>>,
}

/// What [`assign`] reads of one label.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Label<'a> {
    /// The words the control shows.
    pub(crate) words: &'a str,
    /// The `.access-key` attribute of the label's message, if it has one.
    pub(crate) written: Option<&'a str>,
}

/// The access key of each of `labels`, in the same order: none for a
/// label that has no free letter or digit.
pub(crate) fn assign(labels: &[Label<'_>]) -> Vec<Option<AccessKey>> {
    let mut taken: Vec<char> = Vec::new();
    let mut keys: Vec<Option<AccessKey>> = vec![None; labels.len()];
    for (label, slot) in labels.iter().zip(&mut keys) {
        let Some(key) = label.written.and_then(|written| written.trim().chars().next()) else {
            continue;
        };
        let key = lower(key);
        if !taken.contains(&key) {
            taken.push(key);
            *slot = Some(AccessKey { key, underline: spelled(label.words, key) });
        }
    }
    for (label, slot) in labels.iter().zip(&mut keys) {
        if slot.is_some() {
            continue;
        }
        let free = label
            .words
            .char_indices()
            .find(|(_, letter)| letter.is_alphanumeric() && !taken.contains(&lower(*letter)));
        if let Some((start, letter)) = free {
            let key = lower(letter);
            taken.push(key);
            *slot = Some(AccessKey { key, underline: Some(start..start + letter.len_utf8()) });
        }
    }
    keys
}

/// `letter` in lower case, as keys are compared.
fn lower(letter: char) -> char {
    letter.to_lowercase().next().unwrap_or(letter)
}

/// The bytes of the first letter of `words` that is `key`, in either case.
fn spelled(words: &str, key: char) -> Option<Range<usize>> {
    words
        .char_indices()
        .find(|(_, letter)| lower(*letter) == key)
        .map(|(start, letter)| start..start + letter.len_utf8())
}

/// The buttons `view` holds, each with the path of its element, in view
/// order.
pub(crate) fn buttons(view: &Node) -> Vec<(Vec<usize>, Act)> {
    let mut found = Vec::new();
    collect(view, &mut Vec::new(), &mut found);
    found
}

fn collect(node: &Node, path: &mut Vec<usize>, into: &mut Vec<(Vec<usize>, Act)>) {
    if let Kind::Widget(kind) = &node.kind
        && kind.name() == "button"
        && let Some(act) = kind.command()
    {
        into.push((path.clone(), act.clone()));
    }
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        collect(child, path, into);
        path.pop();
    }
}

#[cfg(all(test, feature = "testing"))]
mod tests;
