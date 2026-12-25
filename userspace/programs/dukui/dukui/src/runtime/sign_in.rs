// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sign-in `cx.authenticate` asked for: whether it may open, and where
//! its answer goes. An app has one at a time.

use std::sync::Arc;

use super::{Address, Asking, Runtime};
use crate::chain::{Chain, DialogKind, WorkOf};
use crate::command::uses;
use crate::sign_in::SignInCall;
use crate::{Text, log};

/// A sign-in that waits for its answer.
pub(crate) struct SigningIn {
    pub(crate) call: SignInCall,
    owner: Address,
    chain: Arc<Chain>,
}

impl Runtime {
    /// Takes what `owner` asked in `chain`. One that may not open is
    /// answered at once, in the same chain, which keeps what it met.
    pub(super) fn take_sign_ins(
        &mut self,
        owner: Address,
        chain: &Arc<Chain>,
        work: Option<WorkOf>,
        calls: Vec<SignInCall>,
    ) {
        for call in calls {
            let refusal = if self.is_from_outside(chain) {
                chain.note_canceled(DialogKind::SignIn);
                log::info(format_args!(
                    "cx.authenticate in a chain begun by {:?} with {}, or one that met a client's \
                     or a page's mark, opens no sign-in; it is answered as canceled",
                    chain.origin(),
                    chain.first()
                ));
                Some("dukui-sign-in-canceled")
            } else if self.signing_in.is_some() {
                Some("dukui-sign-in-busy")
            } else {
                None
            };
            match refusal {
                Some(message) => {
                    let answer = Err(Text::message(message));
                    let command = chain.making(|| (call.answer)(answer));
                    self.send_in(owner, command, Arc::clone(chain));
                }
                None => {
                    if let Some(work) = work {
                        chain.note_use(work, uses::NETWORK_OUTBOUND);
                    }
                    self.signing_in = Some(SigningIn { call, owner, chain: Arc::clone(chain) });
                }
            }
        }
    }

    /// The sign-in that waits, if one does.
    #[cfg(feature = "testing")]
    pub(crate) fn signing_in(&self) -> Option<&SigningIn> {
        self.signing_in.as_ref()
    }

    /// Who asked for the sign-in that waits, and in which chain, which waits
    /// no more.
    pub(super) fn take_signing_in(&mut self) -> Option<(Address, Arc<Chain>)> {
        self.signing_in.take().map(|asked| (asked.owner, asked.chain))
    }

    /// Ends the sign-in that waits with `answer`, which the person gave, or
    /// the system for them. Returns whether one waited.
    pub(crate) fn answer_sign_in(&mut self, answer: Result<String, Text>) -> bool {
        let Some(SigningIn { call, owner, chain }) = self.signing_in.take() else { return false };
        let command = chain.making(|| (call.answer)(answer));
        self.note_answer(Asking::SignIn, owner, &*command);
        self.send_answer(owner, command, chain);
        true
    }
}
