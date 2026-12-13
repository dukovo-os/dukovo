// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the unit tests share.

use std::time::{Duration, Instant};

/// Whether `done` says so within ten seconds, asked every millisecond.
///
/// A test that drops one end of a connection and then looks for the
/// hang-up at the other waits with this: another test's child holds a
/// copy of every descriptor from its fork to its exec, so for that
/// moment the dropped end is still open.
pub fn soon(mut done: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
