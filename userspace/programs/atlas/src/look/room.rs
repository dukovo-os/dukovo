// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bar of the room on a drive or a phone, the same in the sidebar, on
//! its card and in its properties.

use dukui::prelude::*;
use file_kit::drives::{Drive, Room};

/// How full `drive` is, amber when it is nearly full, or nothing while its
/// room is not known.
pub fn room<C: Commands>(drive: &Drive) -> Option<Element<C>> {
    Some(used(drive.room?, drive.is_nearly_full()))
}

/// How much of `room` is used, amber if that `warns`.
pub fn used<C: Commands>(room: Room, warns: bool) -> Element<C> {
    let used = f64::from(room.used());
    let bar = meter(used, 0.0..=1.0);
    let bar = if warns {
        // Past what is good, and one step from the best.
        bar.low(0.0).high(used * 0.99).optimum(used * 0.5)
    } else {
        bar
    };
    bar.into_element().accessible_name(t!("atlas-room-used")).width(Length::Fill)
}
