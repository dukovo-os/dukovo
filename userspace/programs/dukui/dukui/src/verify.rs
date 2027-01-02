// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Confirming that the person at the machine is the one signed in (section
//! 20.4 of the design).
//!
//! `cx.verify_person(request, make)` has the system ask on its own screen
//! for what the person set up, such as their password; the app sees only
//! the [`Verified`] that comes of it. The window server shows the prompt
//! only for a window that has the keyboard, within two seconds of a key or
//! a button the person pressed in it: where the answer is
//! [`Verified::Unavailable`], its reason says which of these was not so.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use crate::Text;
use crate::chain::Chain;
use crate::command::{AnyCommand, Commands};
use crate::ids::Address;

/// The longest a yes of the person's may be taken for the next request.
const WITHIN_MOST: Duration = Duration::from_mins(5);

/// The most bytes of a reason the window server shows.
const REASON_MOST: usize = 200;

/// Whether the person confirmed it is them.
#[derive(Clone, Debug, PartialEq)]
pub enum Verified {
    /// They did.
    Yes,
    /// They closed the prompt, or what asked was not the person's own
    /// command.
    Canceled,
    /// Nobody could be asked, for this reason.
    Unavailable(Text),
}

/// What `cx.verify_person` asks: the reason the prompt shows, and how old
/// a yes may be.
#[derive(Clone, Debug)]
pub struct VerifyRequest {
    reason: Text,
    within: Duration,
}

impl VerifyRequest {
    /// A request whose prompt says `reason`: what the app is about to do,
    /// in a sentence.
    #[must_use]
    pub fn new(reason: impl Into<Text>) -> VerifyRequest {
        VerifyRequest { reason: reason.into(), within: Duration::ZERO }
    }

    /// Takes a yes the person gave this app within `time`, up to five
    /// minutes, so that they are not asked again. Without it they are
    /// asked every time.
    #[must_use]
    pub fn within(mut self, time: Duration) -> VerifyRequest {
        self.within = time.min(WITHIN_MOST);
        self
    }
}

/// A request on its way: who gets the answer, and how to make it.
pub(crate) struct VerifyAsk {
    pub(crate) to: Address,
    pub(crate) chain: Arc<Chain>,
    reason: Text,
    within: Duration,
    make: Box<dyn FnOnce(Verified) -> Box<dyn AnyCommand>>,
}

impl VerifyAsk {
    pub(crate) fn new<C: Commands>(
        to: Address,
        chain: Arc<Chain>,
        request: VerifyRequest,
        make: impl FnOnce(Verified) -> C + 'static,
    ) -> VerifyAsk {
        let VerifyRequest { reason, within } = request;
        VerifyAsk { to, chain, reason, within, make: Box::new(move |said| Box::new(make(said))) }
    }

    pub(crate) fn reason(&self) -> &Text {
        &self.reason
    }

    /// The time a yes may be old, in milliseconds.
    pub(crate) fn within_ms(&self) -> u32 {
        u32::try_from(self.within.as_millis()).unwrap_or(u32::MAX)
    }

    /// The owner the answer goes to, the command built from `said`, and the
    /// chain that asked.
    pub(crate) fn answer(self, said: Verified) -> (Address, Box<dyn AnyCommand>, Arc<Chain>) {
        (self.to, self.chain.making(|| (self.make)(said)), self.chain)
    }
}

impl fmt::Debug for VerifyAsk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VerifyAsk").field("to", &self.to).finish_non_exhaustive()
    }
}

/// `reason` as it goes to the window server: one line of no more bytes
/// than it shows.
pub(crate) fn one_line(reason: &str) -> String {
    let mut line: String = reason.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    line.truncate(line.floor_char_boundary(REASON_MOST));
    line
}
