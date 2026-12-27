// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app started by itself on a developer's computer, where there is no
//! Dukovo desktop to run on.

use super::App;
#[cfg(not(all(feature = "window", debug_assertions, not(target_os = "macos"))))]
use crate::error::Error;
use crate::error::Result;

/// Shows the app in a window of this system's.
///
/// # Errors
///
/// When there is no desktop, and when the app has no window.
#[cfg(all(feature = "window", debug_assertions, not(target_os = "macos")))]
pub(super) fn run(app: App, _waits: bool) -> Result {
    crate::preview::native::run(app)
}

/// Says where the app runs.
///
/// # Errors
///
/// Always.
#[cfg(not(all(feature = "window", debug_assertions, not(target_os = "macos"))))]
#[expect(clippy::needless_pass_by_value, reason = "the desktop runs what it is given")]
pub(super) fn run(app: App, _waits: bool) -> Result {
    Err(Error::new(
        format!("{} cannot start: it is an app for Dukovo's desktop", app.id),
        "`dukovo run` starts it on a Dukovo computer, and `dukovo preview` shows it here",
    ))
}
