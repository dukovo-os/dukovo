// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program has a screen show a number (`dukovo_screens_v1`), as
//! Settings does.

use wayland_client::Proxy;
use window_protocols::client::ScreenNumbers;

use crate::{Client, Outcome};

impl Client {
    /// Has the screen named `screen` show `number`, with an object that
    /// is bound for this and let go again.
    ///
    /// # Errors
    ///
    /// When the window server does not offer the numbers, or is gone, or
    /// the name is longer than the protocol allows.
    pub fn show_number(&mut self, screen: &str, number: u32) -> Outcome {
        let backend = self.connection.backend();
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.screen_numbers) else {
            return Err("the window server does not show numbers on the screens".into());
        };
        let numbers = ScreenNumbers::bind(&backend, &registry.id(), global)?;
        numbers.show_number(screen, number)?;
        numbers.stop()?;
        self.sent()
    }
}
