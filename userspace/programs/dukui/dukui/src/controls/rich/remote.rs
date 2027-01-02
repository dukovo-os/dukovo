// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures of a text that are on the web, which show only when the
//! person asks for them: a picture from the web tells its server who reads,
//! and when.

use std::collections::HashSet;
use std::rc::Rc;

use crate::image::{Failure, ImageSource, WebFailure};
use crate::rich::{BlockKind, RichText};

/// What a [`rich_text`](crate::rich_text) does with the pictures that are on
/// the web, which tell their server that somebody reads the text, and when.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum RemotePictures {
    /// Tells of them by their descriptions.
    #[default]
    Never,
    /// Tells of them by their descriptions, and says under each that it is on
    /// the web and isn't loaded: for a text that the person writes, who would
    /// look for what is wrong with it.
    Explain,
    /// Tells of them by their descriptions, with a button that loads all of
    /// this text, as [`ImageSource::url`](crate::ImageSource::url) does. The
    /// answer is for the pictures that the text has then: another text asks
    /// again, and so does one more picture.
    ///
    /// Only the first 100 at `https` addresses are loaded. The others say that
    /// they are not.
    Ask,
}

/// The most pictures of one text that are loaded from the web: each may be
/// megabytes to fetch, and a few lines can name thousands.
const MOST: usize = 100;

/// What stands under the description of a picture that is on the web.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Offer {
    pub(super) words: Rc<str>,
    /// Whether the words are on a button.
    pub(super) is_button: bool,
}

/// The message on the button, and those in its place: while the pictures
/// come, on the button of one that did not, for one that is never loaded, and
/// for all where the app loads none.
pub(super) const LOAD: &str = "dukui-rich-load-pictures";
pub(super) const LOADING: &str = "dukui-rich-pictures-loading";
pub(super) const AGAIN: &str = "dukui-rich-picture-again";
pub(super) const NEVER: &str = "dukui-rich-picture-never";
pub(super) const ON_WEB: &str = "dukui-rich-picture-on-web";

/// Whether another try may load a picture that failed so.
pub(super) fn may_pass(failure: Failure) -> bool {
    matches!(failure, Failure::Unreadable | Failure::Web(WebFailure::Unreachable))
}

/// Whether `address` is on the web.
pub(super) fn is_remote(address: &str) -> bool {
    let has = |scheme: &str| {
        address.get(..scheme.len()).is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    };
    has("https:") || has("http:") || has("//")
}

/// The pictures of `text` that are on the web: the number of the block, the
/// description and the address of each.
pub(super) fn remotes(text: &RichText) -> impl Iterator<Item = (usize, &str, &str)> {
    text.blocks().iter().enumerate().filter_map(|(number, block)| match block.kind() {
        BlockKind::Picture(picture) if is_remote(picture.address()) => {
            Some((number, picture.description(), picture.address()))
        }
        _ => None,
    })
}

/// The pictures of `text` that are loaded when the person asks, as
/// [`remotes`] has them.
pub(super) fn loadable(text: &RichText) -> impl Iterator<Item = (usize, &str, ImageSource)> {
    let is_secure =
        |address: &str| address.get(..6).is_some_and(|start| start.eq_ignore_ascii_case("https:"));
    let pictures = remotes(text).filter(move |(.., address)| is_secure(address)).take(MOST);
    pictures.map(|(number, words, address)| (number, words, ImageSource::url(address)))
}

/// Whether an answer for `before` is one for `text` too: all that it would
/// load is in both.
pub(super) fn is_answered(before: &RichText, text: &RichText) -> bool {
    let known: HashSet<&str> = remotes(before).map(|(.., address)| address).collect();
    remotes(text).all(|(.., address)| known.contains(address))
}
