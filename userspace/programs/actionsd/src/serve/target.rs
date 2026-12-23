// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Naming one of several targets (design 43.4, step 4).
//!
//! A client names a target by role and number, "list 2 in window 1", which
//! is never the app's number for the part. The text is kept with the call:
//! the app is called without a target, and when it answers that several
//! could take the call, the one whose role and window make that same text
//! is the one, and the call goes again with its number. The text holds the
//! window, which the first call already names, so the app looks in the
//! window the client meant. If the app finds only one part there, it runs
//! the command on it and asks nothing, as it does for a call that names no
//! target.
//!
//! A form's answer names a target by a token instead, the window and a
//! keyed digest of the app's number, so that the sealed state holds the
//! number itself in a form the client can neither read nor make.

use std::fmt::Write as _;

use dukui_actions_protocol::Target;
use sha2::{Digest, Sha256};

use super::arguments::quoted;
use super::result::clean;

/// The most targets listed in words.
const LISTED_MOST: usize = 50;

/// Which target a call is to reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Wanted {
    /// By the text of the list an ambiguous answer gives.
    Named(String),
    /// By the token of a form's answer.
    Token(String),
}

/// What a client calls `target`.
pub(super) fn name(target: &Target) -> String {
    format!("{} in window {}", clean(&target.role), target.window)
}

/// The token a form offers for `target`, keyed by `salt`.
pub(super) fn token(salt: &[u8], target: &Target) -> String {
    let mut hash = Sha256::new();
    hash.update(salt);
    hash.update(target.number.to_le_bytes());
    let mut token = format!("{}.", target.window);
    for byte in &hash.finalize()[..8] {
        // Writing to a string does not fail.
        let _ = write!(token, "{byte:02x}");
    }
    token
}

/// The window that the text of a `_target`, or a form's token, names.
pub(super) fn window(wanted: &Wanted) -> Option<u32> {
    match wanted {
        Wanted::Named(text) => text.rsplit_once(" in window ")?.1.parse().ok(),
        Wanted::Token(token) => token.split_once('.')?.0.parse().ok(),
    }
}

/// The words for a `_target` that is not written as the list writes one.
pub(super) fn unreadable(text: &str) -> String {
    format!(
        "`_target` is written as an ambiguous answer names a part, such as \"list 2 in window \
         1\", not {}.",
        quoted(text)
    )
}

/// The target of `targets` that `wanted` means.
pub(super) fn found<'a>(wanted: &Wanted, salt: &[u8], targets: &'a [Target]) -> Option<&'a Target> {
    targets.iter().find(|target| match wanted {
        Wanted::Named(text) => name(target) == *text,
        Wanted::Token(offered) => token(salt, target) == *offered,
    })
}

/// The words that list `targets` for a client that takes no form.
pub(super) fn listed(targets: &[Target]) -> String {
    let names: Vec<String> =
        targets.iter().take(LISTED_MOST).map(|one| format!("\"{}\"", name(one))).collect();
    let more = if targets.len() > LISTED_MOST { " and others" } else { "" };
    format!(
        "Several parts of windows can take this: name one in `_target`: {}{more}.",
        names.join(", ")
    )
}
