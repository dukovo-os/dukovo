// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tokens by which a program brings its window forward
//! (xdg-activation-v1).

use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::xdg::activation::v1::client::{xdg_activation_token_v1, xdg_activation_v1};

use crate::{Client, Outcome, Told};

/// The object that gives the tokens, and the last one it gave.
#[derive(Debug, Default)]
pub(crate) struct Kept {
    pub(crate) manager: Option<xdg_activation_v1::XdgActivationV1>,
    given: Option<String>,
}

impl Client {
    /// Has the window server make a token, which answers the key or
    /// button event of `serial` ([`Client::input_serial`]), or no input
    /// of the person's.
    ///
    /// # Errors
    ///
    /// When the window server gives no tokens, or is gone or does not
    /// answer.
    pub fn token(&mut self, serial: Option<u32>) -> Outcome<String> {
        let handle = self.queue.handle();
        let token = self.activation()?.get_activation_token(&handle, ());
        if let Some(serial) = serial {
            let seat = self.told.seat.as_ref().ok_or("the window server offers no seat")?;
            token.set_serial(serial, seat);
        }
        token.commit();
        let given = self.awaited(|told| told.activation.given.take())?;
        token.destroy();
        Ok(given)
    }

    /// Asks for the window to come forward, by `token`.
    ///
    /// # Errors
    ///
    /// When there is no window, the window server takes no tokens, or it
    /// is gone.
    pub fn come_forward(&mut self, token: &str) -> Outcome {
        self.activation()?.activate(token.to_owned(), &self.window()?.surface);
        self.sent()
    }

    fn activation(&self) -> Outcome<&xdg_activation_v1::XdgActivationV1> {
        let manager = self.told.activation.manager.as_ref();
        Ok(manager.ok_or("the window server offers no xdg_activation_v1")?)
    }
}

impl Dispatch<xdg_activation_token_v1::XdgActivationTokenV1, ()> for Told {
    fn event(
        told: &mut Told,
        _token: &xdg_activation_token_v1::XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        _data: &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = event {
            told.activation.given = Some(token);
        }
    }
}

delegate_noop!(Told: xdg_activation_v1::XdgActivationV1);
