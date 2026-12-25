// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The permissions that a command says its work relies on.

use dukui::command::uses;
use dukui::prelude::*;

#[expect(dead_code, reason = "no window sends these")]
mod assistant {
    use super::{Commands, uses};

    #[derive(Commands)]
    enum AssistantCommand {
        // ANCHOR: NETWORK_OUTBOUND
        /// Fetches the newest recipes.
        #[command(uses(uses::NETWORK_OUTBOUND))]
        Fetch,
        // ANCHOR_END: NETWORK_OUTBOUND
        // ANCHOR: NETWORK_LOCAL
        /// Finds the kitchen display on this network.
        #[command(uses(uses::NETWORK_LOCAL))]
        Find,
        // ANCHOR_END: NETWORK_LOCAL
        // ANCHOR: SHARE
        /// Shares the recipe.
        #[command(uses(uses::SHARE))]
        Share,
        // ANCHOR_END: SHARE
        // ANCHOR: PRINT
        /// Prints the recipe.
        #[command(uses(uses::PRINT))]
        Print,
        // ANCHOR_END: PRINT
        // ANCHOR: MAIL_SEND
        /// Mails the shopping list.
        #[command(uses(uses::MAIL_SEND))]
        Mail,
        // ANCHOR_END: MAIL_SEND
        // ANCHOR: MESSAGES_SEND
        /// Sends the shopping list as a message.
        #[command(uses(uses::MESSAGES_SEND))]
        Message,
        // ANCHOR_END: MESSAGES_SEND
        // ANCHOR: LINK_OPEN
        /// Opens the recipe's source.
        #[command(uses(uses::LINK_OPEN))]
        Source,
        // ANCHOR_END: LINK_OPEN
        // ANCHOR: DEVICE_CAMERA
        /// Takes a picture of the dish.
        #[command(uses(uses::DEVICE_CAMERA))]
        Photograph,
        // ANCHOR_END: DEVICE_CAMERA
        // ANCHOR: DEVICE_MICROPHONE
        /// Records a note by voice.
        #[command(uses(uses::DEVICE_MICROPHONE))]
        Record,
        // ANCHOR_END: DEVICE_MICROPHONE
        // ANCHOR: LOCATION
        /// Lists shops near the person.
        #[command(uses(uses::LOCATION))]
        Shops,
        // ANCHOR_END: LOCATION
        // ANCHOR: SCREEN_CAPTURE
        /// Takes a picture of the window.
        #[command(uses(uses::SCREEN_CAPTURE))]
        Capture,
        // ANCHOR_END: SCREEN_CAPTURE
        // ANCHOR: SYSTEM_ELEVATE
        /// Sets the clock of the kitchen display.
        #[command(uses(uses::SYSTEM_ELEVATE))]
        SetClock,
        // ANCHOR_END: SYSTEM_ELEVATE
    }
}

// ANCHOR: SENDING
/// Whether a permission sends data out of the app.
fn sends(permission: &str) -> bool {
    uses::SENDING.contains(&permission)
}
// ANCHOR_END: SENDING

// ANCHOR: ALWAYS_ASKED
/// Whether every call by a script or a client is asked about.
fn always_asked(permission: &str) -> bool {
    uses::ALWAYS_ASKED.contains(&permission)
}
// ANCHOR_END: ALWAYS_ASKED

#[test]
fn a_camera_is_asked_about_and_a_mail_is_sent_out() {
    assert!(sends(uses::MAIL_SEND) && !sends(uses::DEVICE_CAMERA));
    assert!(always_asked(uses::DEVICE_CAMERA) && !always_asked(uses::PRINT));
}
