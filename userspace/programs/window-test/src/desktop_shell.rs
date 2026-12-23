// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A test program in the place of desktopd(8), which draws the desktop's
//! panels and is told of the windows and the keys (`dukovo_shell_v1`,
//! ADR 1202).

use wayland_client::Proxy;
use wayland_client::backend::ObjectId;
use window_protocols::client::Shell;

use super::{Client, Outcome};

impl Client {
    /// Binds desktopd's object. What the object asks for, the window server
    /// has done once [`Client::caught_up`] returns, and what it was told by
    /// then is there.
    ///
    /// # Errors
    ///
    /// When the window server does not offer the program
    /// `dukovo_shell_manager_v1`, as it offers it to none but the desktopd
    /// it started itself, or it is gone.
    pub fn is_the_desktop(&mut self) -> Outcome<Shell> {
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.desk) else {
            return Err("the window server offers no dukovo_shell_manager_v1".to_owned());
        };
        let shell = Shell::bind(&self.connection.backend(), &registry.id(), global)?;
        self.caught_up()?;
        Ok(shell)
    }

    /// The program's objects of the screens, in the order they came.
    pub fn outputs(&self) -> Vec<ObjectId> {
        self.told.outputs.iter().map(|(_, output)| output.id()).collect()
    }

    /// Gives the window the application ID `application`.
    ///
    /// # Errors
    ///
    /// When there is no window, or the window server is gone.
    pub fn call_itself(&mut self, application: &str) -> Outcome {
        self.window()?.toplevel.set_app_id(application.into());
        self.sent()
    }
}
