// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sign-in `cx.authenticate` asked for: whether it may open, over which
//! window, and where its answer goes. An app has one at a time.
//!
//! It goes the way of the desktop's chooser (`runtime/chooser/desktop.rs`):
//! the window server names the window that it opens over, docd is asked on a
//! thread of its own, and a window that closes takes its sign-in with it.

use std::fmt::Display;
use std::mem;
use std::sync::Arc;
use std::thread;

use file_work::apps::Refused;
use file_work::sign_in;

use super::{Address, Asking, InstanceId, Runtime};
use crate::chain::{Chain, DialogKind, WorkOf};
use crate::command::uses;
use crate::file::service::{NotDone, Open};
use crate::sign_in::SignInCall;
use crate::task::Event;
use crate::{Secret, Text, log};

/// A sign-in that waits for its answer.
pub(crate) struct SigningIn {
    pub(crate) call: SignInCall,
    owner: Address,
    chain: Arc<Chain>,
    /// The window it opens over, by its root: the one that asked, or for a
    /// model the one used last.
    window: Option<InstanceId>,
    stage: Stage,
    number: u64,
}

/// How far it is.
enum Stage {
    /// The window has no name for other programs yet, and whether it was
    /// asked for.
    Nameless { asked: bool },
    /// docd was asked. It is closed with this.
    Asked { _open: Open },
}

/// What came of a sign-in in the system's window.
pub(crate) struct SignedIn {
    number: u64,
    address: Result<Option<String>, NotDone>,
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
                    self.sign_ins_begun += 1;
                    self.signing_in = Some(SigningIn {
                        call,
                        owner,
                        chain: Arc::clone(chain),
                        window: self.window_of(owner).or_else(|| self.used.last().copied()),
                        stage: Stage::Nameless { asked: false },
                        number: self.sign_ins_begun,
                    });
                }
            }
        }
    }

    /// The window that the window server is to name for the sign-in that
    /// waits, which this says once. Without docd nobody can open one: an app
    /// that `runs` is told so, and a test answers its own.
    pub(crate) fn sign_in_wanted(&mut self, runs: bool) -> Option<InstanceId> {
        let waits = self.signing_in.as_mut()?;
        let Stage::Nameless { asked } = &mut waits.stage else { return None };
        if mem::replace(asked, true) {
            return None;
        }
        let window = waits.window;
        if self.clipboard.service().is_none() {
            if runs {
                self.sign_in_failed(&"there is no file service to ask");
            }
            return None;
        }
        if window.is_none() {
            self.sign_in_failed(&"the app has no window to open it over");
        }
        window
    }

    /// The window server is gone, and with it a name that was on its way.
    pub(super) fn sign_in_name_is_gone(&mut self) {
        if let Some(SigningIn { stage: Stage::Nameless { asked }, .. }) = &mut self.signing_in {
            *asked = false;
        }
    }

    /// The window server named `window`: `name`. The sign-in that waits for
    /// it opens.
    pub(crate) fn sign_in_over(&mut self, window: InstanceId, name: String) {
        let Some(service) = self.clipboard.service().cloned() else { return };
        let Some(waits) = self.signing_in.as_mut() else { return };
        if waits.window != Some(window) || !matches!(waits.stage, Stage::Nameless { .. }) {
            return;
        }
        let asked = sign_in::SignIn {
            address: waits.call.url.to_string(),
            callback: waits.call.callback.clone(),
            private: waits.call.private,
            window: name,
        };
        let (number, open) = (waits.number, Open::default());
        let (link, inbox) = (open.link(), Arc::clone(self.tasks.inbox()));
        waits.stage = Stage::Asked { _open: open };
        let ask = move || {
            let address = service.sign_in(asked, &link);
            inbox.push(Event::SignedIn(SignedIn { number, address }));
        };
        if let Err(error) = thread::Builder::new().name("dukui-sign-in".to_owned()).spawn(ask) {
            self.sign_in_failed(&format_args!("no thread to wait for it: {error}"));
        }
    }

    /// The system's window of a sign-in closed, or did not open.
    pub(super) fn signed_in(&mut self, SignedIn { number, address }: SignedIn) {
        if self.signing_in.as_ref().is_none_or(|waits| waits.number != number) {
            return;
        }
        match address {
            Ok(address) => {
                let canceled = || Text::message("dukui-sign-in-canceled");
                self.answer_sign_in(address.map(Secret::new).ok_or_else(canceled));
            }
            // Another program of the app's has one open.
            Err(NotDone::Refused(Refused::Busy)) => {
                self.answer_sign_in(Err(Text::message("dukui-sign-in-busy")));
            }
            Err(why @ NotDone::Refused(Refused::NotYours)) => {
                let callback = self.signing_in.as_ref().map(|waits| waits.call.callback.clone());
                log::info(format_args!(
                    "cx.authenticate: the scheme of the callback {callback:?} is neither the \
                     app's ID nor one that its manifest says it opens"
                ));
                self.sign_in_failed(&why);
            }
            Err(why) => self.sign_in_failed(&why),
        }
    }

    /// No window opens for the sign-in that waits, for the reason `why`.
    pub(crate) fn sign_in_failed(&mut self, why: &dyn Display) {
        log::info(format_args!("no window to sign in opened: {why}"));
        self.answer_sign_in(Err(Text::message("dukui-sign-in-no-window")));
    }

    /// `window` closed, and with it the sign-in over it. A model, which
    /// stays, hears of it.
    pub(super) fn sign_in_closed(&mut self, window: InstanceId) {
        let Some(waits) = &self.signing_in else { return };
        if waits.window != Some(window) {
            return;
        }
        if matches!(waits.owner, Address::Model(_)) {
            self.answer_sign_in(Err(Text::message("dukui-sign-in-canceled")));
        } else {
            self.signing_in = None;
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
    pub(crate) fn answer_sign_in(&mut self, answer: Result<Secret, Text>) -> bool {
        let Some(SigningIn { call, owner, chain, .. }) = self.signing_in.take() else {
            return false;
        };
        let command = chain.making(|| (call.answer)(answer));
        self.note_answer(Asking::SignIn, owner, &*command);
        self.send_answer(owner, command, chain);
        true
    }
}
