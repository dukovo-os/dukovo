// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bar of the room on a drive, the same in the sidebar, on the drive's
//! card and in its properties.

use dukui::prelude::*;
use file_kit::drives::Drive;

/// How full `drive` is, amber when it is nearly full, or nothing while its
/// room is not known.
pub fn room<C: Commands>(drive: &Drive) -> Option<Element<C>> {
    let used = f64::from(drive.room?.used());
    let bar = meter(used, 0.0..=1.0);
    let bar = if drive.is_nearly_full() {
        // Past what is good, and one step from the best.
        bar.low(0.0).high(used * 0.99).optimum(used * 0.5)
    } else {
        bar
    };
    Some(bar.into_element().accessible_name(t!("atlas-room-used")).width(Length::Fill))
}
