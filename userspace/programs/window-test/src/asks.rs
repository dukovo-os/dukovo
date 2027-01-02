// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a program has the window server ask the person: a test program in
//! the place of actionsd(8) asks for their AI clients
//! (`dukovo_consent_v1`, ADR 1048), an app for actionsd to come to it
//! (`dukovo_app_actions_v1`), for a shortcut that works in every window
//! (`dukovo_global_shortcuts_v1`, ADR 1087), for a permission
//! (`dukovo_permissions_v1`, ADR 1270), for a picture of a screen or a
//! window (`dukovo_capture_v1`, ADR 1274), to add launchers to the menus
//! (`dukovo_launchers_v1`, ADR 1408), and for a Terminal in its window, whose
//! side is here too (ADR 1476).

use wayland_client::Proxy;
use wayland_client::backend::ObjectId;
use window_protocols::client::{
    AppActions, Captures, Consent, GlobalShortcuts, Launchers, PaneTerminal, Permissions,
    TerminalPanes,
};

use super::{Client, Outcome};

impl Client {
    /// Binds actionsd's object. What the object asks for, the window
    /// server has done once [`Client::caught_up`] returns, and what it
    /// was told by then is there.
    ///
    /// # Errors
    ///
    /// When the window server does not offer the program
    /// `dukovo_consent_v1`, as it offers it to none but the actionsd it
    /// started itself, or it is gone.
    pub fn asks_the_person(&mut self) -> Outcome<Consent> {
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.consent) else {
            return Err("the window server offers no dukovo_consent_v1".to_owned());
        };
        let consent = Consent::bind(&self.connection.backend(), &registry.id(), global)?;
        self.caught_up()?;
        Ok(consent)
    }

    /// Binds the object an app asks for actionsd through.
    ///
    /// # Errors
    ///
    /// When the window server does not offer `dukovo_app_actions_v1`, or it
    /// is gone.
    pub fn app_actions(&mut self) -> Outcome<AppActions> {
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.app_actions) else {
            return Err("the window server offers no dukovo_app_actions_v1".to_owned());
        };
        let actions = AppActions::bind(&self.connection.backend(), &registry.id(), global)?;
        self.caught_up()?;
        Ok(actions)
    }

    /// Binds the object an app proposes shortcuts through.
    ///
    /// # Errors
    ///
    /// When the window server does not offer the program
    /// `dukovo_global_shortcuts_v1`, or it is gone.
    pub fn proposes_shortcuts(&mut self) -> Outcome<GlobalShortcuts> {
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.shortcuts) else {
            return Err("the window server offers no dukovo_global_shortcuts_v1".to_owned());
        };
        let backend = self.connection.backend();
        let shortcuts = GlobalShortcuts::bind(&backend, &registry.id(), global)?;
        self.caught_up()?;
        Ok(shortcuts)
    }

    /// Binds the object an app adds launchers through.
    ///
    /// # Errors
    ///
    /// When the window server does not offer `dukovo_launchers_v1`, or it is
    /// gone.
    pub fn adds_launchers(&mut self) -> Outcome<Launchers> {
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.launchers) else {
            return Err("the window server offers no dukovo_launchers_v1".to_owned());
        };
        Ok(Launchers::bind(&self.connection.backend(), &registry.id(), global)?)
    }

    /// Binds the object an app asks for permissions through.
    ///
    /// # Errors
    ///
    /// When the window server does not offer `dukovo_permissions_v1`, or it
    /// is gone.
    pub fn asks_for_permissions(&mut self) -> Outcome<Permissions> {
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.permissions) else {
            return Err("the window server offers no dukovo_permissions_v1".to_owned());
        };
        let backend = self.connection.backend();
        let permissions = Permissions::bind(&backend, &registry.id(), global)?;
        self.caught_up()?;
        Ok(permissions)
    }

    /// Binds the object an app captures through.
    ///
    /// # Errors
    ///
    /// When the window server does not offer `dukovo_capture_v1`, or it is
    /// gone.
    pub fn captures(&mut self) -> Outcome<Captures> {
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.captures) else {
            return Err("the window server offers no dukovo_capture_v1".to_owned());
        };
        let captures = Captures::bind(&self.connection.backend(), &registry.id(), global)?;
        self.caught_up()?;
        Ok(captures)
    }

    /// Binds the object an app has Terminals in its window by.
    ///
    /// # Errors
    ///
    /// When the window server does not offer `dukovo_terminal_panes_v1`, as
    /// to a program that is no app, or it is gone.
    pub fn has_terminals(&mut self) -> Outcome<TerminalPanes> {
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.terminal_panes) else {
            return Err("the window server offers no dukovo_terminal_panes_v1".to_owned());
        };
        Ok(TerminalPanes::bind(&self.connection.backend(), &registry.id(), global)?)
    }

    /// Binds the object of the Terminal in an app's window.
    ///
    /// # Errors
    ///
    /// When the window server does not offer `dukovo_pane_terminal_v1`, as to
    /// every program but the one it had started, or it is gone.
    pub fn is_in_a_pane(&mut self) -> Outcome<PaneTerminal> {
        let (Some(registry), Some(global)) = (&self.told.registry, self.told.pane_terminal) else {
            return Err("the window server offers no dukovo_pane_terminal_v1".to_owned());
        };
        let terminal = PaneTerminal::bind(&self.connection.backend(), &registry.id(), global)?;
        self.caught_up()?;
        Ok(terminal)
    }

    /// The xdg toplevel of the program's window.
    ///
    /// # Errors
    ///
    /// When the program has no window.
    pub fn window_toplevel(&self) -> Outcome<ObjectId> {
        Ok(self.window()?.toplevel.id())
    }

    /// The surface of the program's window, for a request of it that this
    /// program does not make itself.
    ///
    /// # Errors
    ///
    /// When the program has no window.
    pub fn window_surface(&self) -> Outcome<ObjectId> {
        Ok(self.window()?.surface.id())
    }
}
