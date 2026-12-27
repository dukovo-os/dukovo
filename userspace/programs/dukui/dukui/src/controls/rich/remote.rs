// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures of a text that are on the web, which show only when the
//! person asks for them: a picture from the web tells its server who reads,
//! and when.

use std::collections::HashSet;
use std::rc::Rc;

use crate::rich::{BlockKind, RichText};

/// What a [`rich_text`](crate::rich_text) does with the pictures that are on
/// the web, which tell their server that somebody reads the text, and when.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum RemotePictures {
    /// Tells of them by their descriptions.
    #[default]
    Never,
    /// Tells of them by their descriptions, with a button that loads all of
    /// this text. The answer is for the pictures that the text has then:
    /// another text asks again, and so does one more picture.
    ///
    /// DukUI cannot load a picture from the web yet, which is what the button
    /// says when it is pressed.
    Ask,
}

/// What stands under the description of a picture that is on the web.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Offer {
    pub(super) words: Rc<str>,
    /// Whether the words are on a button.
    pub(super) is_button: bool,
}

/// The message on the button, and the one in its place when it was pressed.
pub(super) const LOAD: &str = "dukui-rich-load-pictures";
pub(super) const CANNOT: &str = "dukui-rich-pictures-unavailable";

/// Whether `address` is on the web.
pub(super) fn is_remote(address: &str) -> bool {
    let has = |scheme: &str| {
        address.get(..scheme.len()).is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    };
    has("https:") || has("http:") || has("//")
}

/// The addresses of the pictures of `text` that are on the web.
fn remotes(text: &RichText) -> impl Iterator<Item = &str> {
    text.blocks().iter().filter_map(|block| match block.kind() {
        BlockKind::Picture(picture) => Some(picture.address()).filter(|it| is_remote(it)),
        _ => None,
    })
}

/// Whether `text` has a picture that is on the web.
pub(super) fn has_remote(text: &RichText) -> bool {
    remotes(text).next().is_some()
}

/// Whether an answer for `before` is one for `text` too: all that it would
/// load is in both.
pub(super) fn is_answered(before: &RichText, text: &RichText) -> bool {
    let known: HashSet<&str> = remotes(before).collect();
    remotes(text).all(|address| known.contains(address))
}
