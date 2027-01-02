// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The emoji and symbols picker (section 14.6 of the design, "Emoji and
//! symbols").
//!
//! The picker is an overlay over the window's view, as the command
//! palette is, anchored beside the caret of the focused text control (or
//! beside the focused control, for `cx.pick_emoji`). `data` holds the
//! emoji and symbols and finds them by name; `picker` holds the query,
//! the cells it leaves and the choice; `layer` draws them. The window host
//! (`host/emoji.rs`) opens the picker, takes its keys and its pointer, and
//! carries out its answer: a commit to the focused control, or the command
//! `cx.pick_emoji`'s `make` builds.
//!
//! What the person picked lately and their skin tone are [`Remembered`] by
//! the app's runtime, for every window of the app, and kept between its
//! runs in a file of DukUI's own (`stored.rs`). A private window's picks
//! are not remembered. When the picker misses an emoji, start with
//! `data/emoji/en.txt`; when it opens in the wrong place, with
//! `WindowTree::focused_caret`.

mod data;
#[cfg(test)]
mod golden;
mod layer;
mod picker;
mod stored;
#[cfg(test)]
mod tests;

use std::fmt;
use std::sync::Arc;

use crate::Commands;
use crate::chain::Chain;
use crate::command::AnyCommand;
use crate::ids::Address;
use crate::stored::store::FileId;

pub(crate) use data::{Tone, data};
pub(crate) use layer::{ANCHOR_GAP, Glyph, ListLine, overlay};
pub(crate) use picker::{COLUMNS, Cell, LINES, Move, Picker, Row, Section};

/// How many recent picks are kept: two lines of the list.
const RECENT_MOST: usize = 2 * COLUMNS;

/// What the person picked lately and their skin tone.
#[derive(Debug, Default)]
pub(crate) struct Remembered {
    /// The picks, the latest first.
    recent: Vec<String>,
    tone: Tone,
    /// The file that keeps them, once the app read it.
    file: Option<FileId>,
}

impl Remembered {
    /// The recent picks, the latest first.
    pub(crate) fn recent(&self) -> &[String] {
        &self.recent
    }

    /// The skin tone the person chose.
    pub(crate) fn tone(&self) -> Tone {
        self.tone
    }

    /// Keeps `text` as the latest pick; the oldest is forgotten past
    /// [`RECENT_MOST`].
    pub(crate) fn picked(&mut self, text: &str) {
        self.recent.retain(|kept| kept != text);
        self.recent.insert(0, text.to_owned());
        self.recent.truncate(RECENT_MOST);
    }

    /// Keeps `tone` as the person's choice.
    pub(crate) fn set_tone(&mut self, tone: Tone) {
        self.tone = tone;
    }
}

/// What `cx.pick_emoji` asked for: who gets the answer, and how to make it.
pub(crate) struct Pick {
    to: Address,
    chain: Arc<Chain>,
    make: Box<dyn FnOnce(Option<String>) -> Box<dyn AnyCommand>>,
}

impl Pick {
    /// A pick asked by the chain `chain` for the owner at `to`, whose
    /// answer is the command `make` builds.
    pub(crate) fn new<C: Commands>(
        to: Address,
        chain: Arc<Chain>,
        make: impl FnOnce(Option<String>) -> C + 'static,
    ) -> Pick {
        Pick { to, chain, make: Box::new(move |text| Box::new(make(text))) }
    }

    /// The chain that asked.
    pub(crate) fn chain(&self) -> &Arc<Chain> {
        &self.chain
    }

    /// The owner the answer goes to, and the answer: the command built from
    /// `text`, the emoji picked, or from none when the picker closed. The
    /// last is the chain that asked.
    pub(crate) fn answer(self, text: Option<String>) -> (Address, Box<dyn AnyCommand>, Arc<Chain>) {
        (self.to, self.chain.making(|| (self.make)(text)), self.chain)
    }
}

impl fmt::Debug for Pick {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pick").field("to", &self.to).finish_non_exhaustive()
    }
}
