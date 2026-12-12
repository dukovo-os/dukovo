// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program hears the person's look, as every program does
//! (`dukovo_look_v1`, dukovo-look(7)), and keeps what it heard.

use wayland_client::Proxy;
use window_protocols::client::Look;

use crate::{Client, Outcome};

pub use window_protocols::client::{LookSaid, WindowColor};

impl Client {
    /// Binds the look, which every program may.
    ///
    /// # Errors
    ///
    /// When the window server does not offer the look, or is gone.
    pub fn hear_look(&mut self) -> Outcome {
        let backend = self.connection.backend();
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.looks) else {
            return Err("the window server does not tell the person's look".into());
        };
        self.look = Some(Look::bind(&backend, &registry.id(), global)?);
        self.sent()
    }

    /// The look object.
    fn look(&self) -> Outcome<&Look> {
        self.look.as_ref().ok_or_else(|| "the program does not hear the look".into())
    }

    /// What the window server said of the look, as of the last batch
    /// that ended in `done`, once the program has all the window
    /// server sent.
    ///
    /// # Errors
    ///
    /// When the program does not hear the look, or the window server
    /// is gone.
    pub fn look_said(&mut self) -> Outcome<LookSaid> {
        self.sent()?;
        Ok(self.look()?.said())
    }

    /// The file of tokens the window server last sent, read: the first
    /// bytes of it that the event named.
    ///
    /// # Errors
    ///
    /// When the program does not hear the look, the file cannot be
    /// read, or the window server is gone.
    pub fn look_tokens(&mut self) -> Outcome<Option<Vec<u8>>> {
        self.sent()?;
        self.look()?.tokens().map_err(|why| format!("the file of tokens: {why}"))
    }

    /// Stops hearing the look.
    ///
    /// # Errors
    ///
    /// When the program does not hear the look, or the window server
    /// is gone.
    pub fn look_no_more(&mut self) -> Outcome {
        self.look.take().ok_or("the program does not hear the look")?.stop()?;
        self.sent()
    }
}
