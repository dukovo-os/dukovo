// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program hears of the machine's power, as every program does
//! (`dukovo_power_v1`, dukovo-power(7)).

use wayland_client::Proxy;
use window_protocols::client::Power;

use crate::{Client, Outcome};

pub use window_protocols::client::PowerTold;
pub use window_protocols::power::State as PowerState;

impl Client {
    /// Binds the power, which every program may.
    ///
    /// # Errors
    ///
    /// When the window server does not offer the power, or is gone.
    pub fn hear_power(&mut self) -> Outcome {
        let backend = self.connection.backend();
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.powers) else {
            return Err("the window server does not tell the machine's power".into());
        };
        self.power = Some(Power::bind(&backend, &registry.id(), global)?);
        self.sent()
    }

    /// What the window server told of the power since this was last asked,
    /// once the program has all the window server sent.
    ///
    /// # Errors
    ///
    /// When the program does not hear of the power, or the window server
    /// is gone.
    pub fn power_told(&mut self) -> Outcome<Vec<PowerTold>> {
        self.sent()?;
        let power = self.power.as_ref();
        Ok(power.ok_or("the program does not hear of the power")?.told())
    }

    /// Lets go of the power.
    ///
    /// # Errors
    ///
    /// When the program does not hear of the power, or the window server
    /// is gone.
    pub fn leave_power(&mut self) -> Outcome {
        self.power.take().ok_or("the program does not hear of the power")?.stop()?;
        self.sent()
    }
}
