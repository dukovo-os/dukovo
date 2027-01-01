// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The requests to confirm the person, from `cx.verify_person` until the
//! window server answers. Where a request is answered with no prompt, the
//! log says why.

use super::Runtime;
use crate::ids::InstanceId;
use crate::log;
use crate::verify::{Verified, VerifyAsk};

/// The most requests that wait at once; the window server shows one.
const WAITING_MOST: usize = 8;

/// The requests of one app.
#[derive(Default)]
pub(crate) struct Verifying {
    /// The number of the last request that was sent.
    last: u32,
    /// Those made and not yet sent, each with its window.
    asks: Vec<(InstanceId, VerifyAsk)>,
    /// Those sent, by the number each was sent with.
    sent: Vec<(u32, VerifyAsk)>,
}

impl Runtime {
    /// Takes the request `ask` of the window `window`. One of a chain that
    /// is not the person's own is answered `Canceled` and never shows.
    pub(crate) fn take_verify(&mut self, window: InstanceId, ask: VerifyAsk) {
        let waiting = self.verifying.asks.len() + self.verifying.sent.len();
        if !ask.chain.origin().is_person() || self.is_from_outside(&ask.chain) {
            log::info(format_args!(
                "cx.verify_person runs only for the person's own command; it is answered Canceled"
            ));
            self.answer_verify(ask, Verified::Canceled);
        } else if waiting >= WAITING_MOST {
            log::info(format_args!(
                "{WAITING_MOST} requests of cx.verify_person wait for their answer; one more is \
                 answered Canceled"
            ));
            self.answer_verify(ask, Verified::Canceled);
        } else {
            self.verifying.asks.push((window, ask));
        }
    }

    /// The requests of the window `window` to send, in order.
    pub(crate) fn take_verify_asks(&mut self, window: InstanceId) -> Vec<VerifyAsk> {
        let (asked, kept) = std::mem::take(&mut self.verifying.asks)
            .into_iter()
            .partition(|(asking, _)| *asking == window);
        self.verifying.asks = kept;
        asked.into_iter().map(|(_, ask)| ask).collect()
    }

    /// The number the next request is sent with.
    pub(crate) fn verify_number(&mut self) -> u32 {
        self.verifying.last = self.verifying.last.wrapping_add(1);
        self.verifying.last
    }

    /// The request `ask` was sent with `number`.
    pub(crate) fn verify_sent(&mut self, number: u32, ask: VerifyAsk) {
        self.verifying.sent.push((number, ask));
    }

    /// The window server answered the request `number`.
    pub(crate) fn verified(&mut self, number: u32, said: Verified) {
        let Some(at) = self.verifying.sent.iter().position(|(sent, _)| *sent == number) else {
            return;
        };
        let (_, ask) = self.verifying.sent.remove(at);
        self.answer_verify(ask, said);
    }

    /// The window server ended: nobody answers what was sent to it, so
    /// each request that waits is answered `Canceled` and leaves its place.
    pub(crate) fn verifications_ended(&mut self) {
        let sent = std::mem::take(&mut self.verifying.sent).into_iter().map(|(_, ask)| ask);
        let unsent = std::mem::take(&mut self.verifying.asks).into_iter().map(|(_, ask)| ask);
        for ask in sent.chain(unsent).collect::<Vec<_>>() {
            self.answer_verify(ask, Verified::Canceled);
        }
    }

    /// The window `window` closed before its requests were sent: they are
    /// gone with it.
    pub(crate) fn drop_verify_asks(&mut self, window: InstanceId) {
        self.verifying.asks.retain(|(asking, _)| *asking != window);
    }

    /// Sends the command that `ask` makes of `said`, in the chain that asked.
    pub(crate) fn answer_verify(&mut self, ask: VerifyAsk, said: Verified) {
        let (to, command, chain) = ask.answer(said);
        self.send_in(to, command, chain);
    }
}
