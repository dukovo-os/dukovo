// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Other names for the accounts of a recording: `account-1`, `account-2` and
//! so on, the same one wherever an account is named.

use std::collections::BTreeSet;

/// The names of accounts and what stands for each, the longest first: one may
/// be in another.
pub(super) struct Names(Vec<(String, String)>);

impl Names {
    pub(super) fn new(names: BTreeSet<String>) -> Names {
        let mut names: Vec<(String, String)> = names
            .into_iter()
            .enumerate()
            .map(|(at, name)| {
                let other = format!("account-{}", at + 1);
                let other = if name.contains('@') { format!("{other}@example.org") } else { other };
                (name, other)
            })
            .collect();
        names.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
        Names(names)
    }

    pub(super) fn replaced(&self, text: &str) -> String {
        let mut clean = String::with_capacity(text.len());
        let mut rest = text;
        // What is before `rest`, so that no name begins inside a word.
        let mut before = None;
        while let Some(first) = rest.chars().next() {
            let found = self.0.iter().find(|(name, _)| begins_with(before, rest, name));
            let (end, last) = match found {
                Some((name, other)) => {
                    clean.push_str(other);
                    (name.len(), name.chars().last())
                }
                None => {
                    clean.push(first);
                    (first.len_utf8(), Some(first))
                }
            };
            before = last;
            rest = &rest[end..];
        }
        clean
    }

    /// A name that is still in `text`.
    pub(super) fn left_in(&self, text: &str) -> Option<&str> {
        let places = || {
            std::iter::once((None, text))
                .chain(text.char_indices().map(|(at, c)| (Some(c), &text[at + c.len_utf8()..])))
        };
        let left = |name: &str| places().any(|(before, rest)| begins_with(before, rest, name));
        self.0.iter().map(|(name, _)| name.as_str()).find(|name| left(name))
    }
}

/// Whether `name` stands at the start of `rest` as a word of its own, behind
/// the character `before`. Servers take a name in letters of either case.
fn begins_with(before: Option<char>, rest: &str, name: &str) -> bool {
    let in_word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    !name.is_empty()
        && !in_word(before)
        && rest.get(..name.len()).is_some_and(|start| start.eq_ignore_ascii_case(name))
        && !in_word(rest[name.len()..].chars().next())
}
