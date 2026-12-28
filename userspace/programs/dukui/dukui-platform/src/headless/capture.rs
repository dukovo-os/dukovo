// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The captures of the screen that an app asked for, which a test answers:
//! what the window server would tell of one is pushed as
//! [`Event::Capture`](crate::Event::Capture), and what the app does with it
//! is read from its [`Capturing`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use super::{Headless, Server};
use crate::PlatformError;
use crate::capture::{Link, Wants};

/// A capture that an app asked for.
#[derive(Clone, Debug)]
pub struct Capturing {
    /// The number the app asked with.
    pub id: u32,
    /// What it asked for.
    pub wants: Wants,
    end: Arc<End>,
}

impl Capturing {
    /// The frames the app gave back since this was asked last.
    #[must_use]
    pub fn take_released(&self) -> Vec<u32> {
        std::mem::take(&mut self.end.released.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Whether the app is done with it.
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        self.end.stopped.load(Ordering::Acquire)
    }
}

/// The app's end of one.
#[derive(Debug, Default)]
struct End {
    released: Mutex<Vec<u32>>,
    stopped: AtomicBool,
}

impl Link for End {
    fn release(&self, number: u32) {
        self.released.lock().unwrap_or_else(PoisonError::into_inner).push(number);
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
    }
}

impl Headless {
    /// The captures the app asked for since the window server came up, in
    /// order.
    pub fn captures(&self) -> &[Capturing] {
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
        self.captures.push(Capturing { id, wants: wants.clone(), end: Arc::clone(&end) });
        Ok(end)
    }
}
