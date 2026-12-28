// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The captures of the screen that an app asked for, which a test answers:
//! what the window server would tell of one is pushed as
//! [`Event::Capture`](crate::Event::Capture), and what the app does with it
//! is read from its [`Asked::end`].

use std::sync::Arc;

use super::{Headless, Server};
use crate::PlatformError;
use crate::capture::pretend::{Asked, End};
use crate::capture::{Link, Wants};

impl Headless {
    /// The captures the app asked for since the window server came up, in
    /// order.
    pub fn captures(&self) -> &[Asked] {
        &self.captures
    }

    pub(super) fn asked_capture(
        &mut self,
        id: u32,
        wants: &Wants,
    ) -> Result<Arc<dyn Link>, PlatformError> {
        if self.server != Server::Up {
            return Err(PlatformError::Gone);
        }
        let end = Arc::<End>::default();
        self.captures.push(Asked { id, wants: wants.clone(), end: Arc::clone(&end) });
        Ok(end)
    }
}
