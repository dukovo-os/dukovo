// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sign-in of a test app (section 23.2 of the design): what
//! `cx.authenticate` asked, and the person's answer.

use super::TestApp;
use crate::{Secret, Text, Url};

/// Holds a sign-in that waits for the person.
#[derive(Clone, Debug)]
pub struct PendingAuthentication {
    url: Url,
    callback: String,
    private: bool,
}

impl PendingAuthentication {
    /// The provider's page.
    #[must_use]
    pub fn url(&self) -> &Url {
        &self.url
    }

    /// The address the provider sends the person back to.
    #[must_use]
    pub fn callback(&self) -> &str {
        &self.callback
    }

    /// Whether `.private()` asked for a session that shares no cookies.
    #[must_use]
    pub fn is_private(&self) -> bool {
        self.private
    }
}

impl TestApp {
    /// The sign-in that waits, if one does.
    pub fn pending_authentication(&mut self) -> Option<PendingAuthentication> {
        self.settle_work();
        let waiting = self.engine_mut().host.runtime().signing_in()?;
        let call = &waiting.call;
        Some(PendingAuthentication {
            url: call.url.clone(),
            callback: call.callback.clone(),
            private: call.private,
        })
    }

    /// Ends the sign-in as the person does: `Ok` with the address the
    /// provider sent them to, or `Err` with why there is none, as when they
    /// close the session.
    ///
    /// # Panics
    ///
    /// When no sign-in waits, or the address does not begin with its
    /// callback.
    pub fn answer_authenticate(&mut self, answer: Result<&str, Text>) {
        let Some(pending) = self.pending_authentication() else {
            panic!("no sign-in waits for an answer");
        };
        if let Ok(address) = &answer {
            assert!(
                address.starts_with(&pending.callback),
                "a sign-in ends at its callback, {}, not at {address}",
                pending.callback
            );
        }
        let runtime = self.engine_mut().host.runtime_mut();
        runtime.answer_sign_in(answer.map(Secret::new));
        self.settle_work();
    }
}
