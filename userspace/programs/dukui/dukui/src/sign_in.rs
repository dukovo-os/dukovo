// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cx.authenticate` (section 22.9 of the design, "Signing in"): a sign-in
//! with another party's account, in a session the system owns, so the app
//! never sees the page. The app gets back the address the provider sent the
//! person to, or why there is none.
//!
//! The runtime holds the request (`runtime/sign_in.rs`), and docd(8) has
//! the desktop open the system's own window for it over the app's
//! (ADR 1406). That is the person's own dialog: it never opens for a client
//! or a web page. A test answers with `app.answer_authenticate`.

use std::marker::PhantomData;

use crate::{Component, Cx, Model, ModelCx, Secret, Text, Url};

/// What a sign-in's answer becomes: the address the person was sent back
/// to, or why the sign-in did not finish.
pub(crate) type Answer<C> = Box<dyn FnOnce(Result<Secret, Text>) -> C>;

/// A sign-in asked for.
pub(crate) struct SignInCall {
    pub(crate) url: Url,
    pub(crate) callback: String,
    pub(crate) private: bool,
    /// The command the answer makes, erased to the runtime's.
    pub(crate) answer: Answer<Box<dyn crate::command::AnyCommand>>,
}

/// A sign-in just asked for, which may be made private.
pub struct Authentication<'a> {
    call: &'a mut SignInCall,
    command: PhantomData<&'a ()>,
}

impl Authentication<'_> {
    /// Opens a session that keeps no cookies and shares none, for signing
    /// in as another account than the browser's.
    pub fn private(self) {
        self.call.private = true;
    }
}

macro_rules! calls {
    ($owner:ident, $bound:ident) => {
        impl<T: $bound> $owner<T> {
            /// Signs the person in at `url`, the provider's page, in a
            /// session the system owns, and sends the command `make` builds
            /// from the address the provider sends them back to, which
            /// begins with `callback`, or from why there is none. The
            /// command names `network.outbound` in its `uses`.
            ///
            /// `callback` is an address by the app's ID as its scheme, such
            /// as `org.example.course:/signed-in`, or by a scheme that its
            /// manifest says it opens. The answer is a [`Secret`], as the
            /// code in it signs in as the person. It is what the provider
            /// says and no proof of who signed in: check its `state`, and
            /// trade its code for a token with the proof key you began with
            /// (PKCE).
            ///
            /// The session is the person's own: in a chain begun by a
            /// client or a web page it never opens, and `make` gets `Err`
            /// at once. Its answer begins a new chain of the person's when
            /// their own command asked, and otherwise goes on in the chain
            /// that asked.
            pub fn authenticate(
                &mut self,
                url: Url,
                callback: impl Into<String>,
                make: impl FnOnce(Result<Secret, Text>) -> T::Command + 'static,
            ) -> Authentication<'_> {
                let index = self.core.sign_ins.len();
                self.core.sign_ins.push(SignInCall {
                    url,
                    callback: callback.into(),
                    private: false,
                    answer: Box::new(move |answer| Box::new(make(answer))),
                });
                Authentication { call: &mut self.core.sign_ins[index], command: PhantomData }
            }
        }
    };
}

calls!(Cx, Component);
calls!(ModelCx, Model);
