// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Bringing the app's windows forward: `xdg-activation-v1`.
//!
//! A window comes forward by a token, which the window server judges: one
//! with the serial of a key or button event of the last second gives the
//! window the keyboard, and any other shows it behind the window the
//! person works in (ADR 1040). The app asks for a token for each window
//! and names it once the window server gave it. For a window that opens,
//! the token is asked for before the window's first commit: the window
//! server answers in order, so the token is there, and named, before the
//! window is configured and drawn, and the window never shows in front
//! first.
//!
//! Without the global the window server shows a window where it likes.

use std::sync::mpsc::{self, Receiver, Sender};

use wayland_client::protocol::wl_surface;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::xdg::activation::v1::client::{xdg_activation_token_v1, xdg_activation_v1};

use super::Told;
use crate::{Claim, WindowId};

impl Told {
    /// Has `surface`, the window `id`'s, come forward on behalf of whom
    /// `claim` says. Returns whether the window server takes such
    /// requests.
    pub(super) fn bring_forward(
        &self,
        id: WindowId,
        surface: &wl_surface::WlSurface,
        claim: Claim,
        handle: &QueueHandle<Told>,
    ) -> bool {
        let Some(activation) = &self.activation else { return false };
        let serial = match claim {
            Claim::Token(token) => {
                activation.activate(token, surface);
                return true;
            }
            // With any serial at all the token says that it answers the
            // person: it does also after an act of theirs that reached
            // the app as no key or button event, as a global shortcut.
            Claim::Person => Some(self.primary.last_input().unwrap_or(0)),
            Claim::Nobody => None,
        };
        self.asks_for_token(activation, serial, Wants::Window(id), handle);
        true
    }

    /// Asks for a token of the person's last press, for another program, as
    /// [`crate::Platform::press_token`] says.
    pub(super) fn press_token(&self, handle: &QueueHandle<Told>) -> Option<Receiver<String>> {
        let activation = self.activation.as_ref()?;
        let (gives, given) = mpsc::channel();
        let serial = Some(self.primary.last_input().unwrap_or(0));
        self.asks_for_token(activation, serial, Wants::Another(gives), handle);
        Some(given)
    }

    fn asks_for_token(
        &self,
        activation: &xdg_activation_v1::XdgActivationV1,
        serial: Option<u32>,
        wants: Wants,
        handle: &QueueHandle<Told>,
    ) {
        let token = activation.get_activation_token(handle, wants);
        if let Some((serial, seat)) = serial.zip(self.seat.as_ref()) {
            token.set_serial(serial, seat);
        }
        token.commit();
    }
}

/// Whom a token is for that was asked for.
#[derive(Debug)]
pub(super) enum Wants {
    /// This window of the app's, which it brings forward.
    Window(WindowId),
    /// Another program: it goes along with what that is asked to open.
    Another(Sender<String>),
}

impl Dispatch<xdg_activation_token_v1::XdgActivationTokenV1, Wants> for Told {
    fn event(
        told: &mut Told,
        object: &xdg_activation_token_v1::XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        wants: &Wants,
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        let xdg_activation_token_v1::Event::Done { token } = event else { return };
        object.destroy();
        let window = match wants {
            Wants::Window(window) => window,
            // Who asked may have given up waiting.
            Wants::Another(gives) => return drop(gives.send(token)),
        };
        // A window closed since comes forward no more.
        if let Some((activation, window)) = told.activation.as_ref().zip(told.windows.get(window)) {
            activation.activate(token, &window.surface);
        }
    }
}

delegate_noop!(Told: xdg_activation_v1::XdgActivationV1);
