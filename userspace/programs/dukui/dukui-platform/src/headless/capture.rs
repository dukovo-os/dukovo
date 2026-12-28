// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The captures of the screen that an app asked for, which a test answers:
//! what the window server would tell of one is pushed as
//! [`Event::Capture`](crate::Event::Capture), and what the app does with it
//! is read from its [`Asked::end`]. A color that the person was to point at
//! is answered with [`Event::ColorPicked`](crate::Event::ColorPicked).

use std::sync::Arc;

use super::{Headless, Server};
use crate::capture::pretend::{Asked, End};
use crate::capture::{Link, Wants};
use crate::{PlatformError, WindowId};

/// A color that the app had the person point at.
#[derive(Clone, Debug)]
pub struct ColorAsked {
    /// The number the app asked with.
    pub id: u32,
    /// The window it is for.
    pub window: WindowId,
    /// What the person was told that it is for.
    pub reason: String,
    /// The app's end of it.
    pub end: Arc<End>,
}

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

    /// The colors the app had the person point at since the window server
    /// came up, in order.
    pub fn colors(&self) -> &[ColorAsked] {
        &self.colors
    }

    pub(super) fn asked_color(
        &mut self,
        id: u32,
        window: WindowId,
        reason: &str,
    ) -> Result<Arc<dyn Link>, PlatformError> {
        if self.server != Server::Up {
            return Err(PlatformError::Gone);
        }
        let end = Arc::<End>::default();
        self.colors.push(ColorAsked { id, window, reason: reason.into(), end: Arc::clone(&end) });
        Ok(end)
    }
}
