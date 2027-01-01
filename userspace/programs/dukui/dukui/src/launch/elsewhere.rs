// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One process for the app, on macOS and Windows: an app is only shown
//! there to its developer, so each start of it is one of its own, and
//! nothing connects to it.

use std::convert::Infallible;

use dukui_platform::Waker;

use super::Request;

/// What brings later launches and the service for AI clients, of which
/// there is none.
pub(crate) struct Serving(Infallible);

/// The request of a later launch.
pub(crate) struct HandedOver {
    pub(crate) request: Request,
    never: Infallible,
}

impl HandedOver {
    pub(crate) fn taken(self) -> Request {
        match self.never {}
    }
}

/// A launch that waits, of which there is none.
pub(crate) struct Waiting(Infallible);

impl HandedOver {
    pub(crate) fn taken_and_waits(self) -> Waiting {
        match self.never {}
    }
}

impl Serving {
    pub(crate) fn wake_with(&self, _waker: Waker) {
        match self.0 {}
    }

    pub(crate) fn take(&self) -> Vec<HandedOver> {
        match self.0 {}
    }
}
