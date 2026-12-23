// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app started by itself on a developer's computer, where there is no
//! Dukovo desktop to run on.

use super::App;
use crate::error::{Error, Result};

/// Says where the app runs.
///
/// # Errors
///
/// Always.
#[expect(clippy::needless_pass_by_value, reason = "the desktop runs what it is given")]
pub(super) fn run(app: App) -> Result {
    Err(Error::new(
        format!("{} cannot start: it is an app for Dukovo's desktop", app.id),
        "`dukovo run` starts it on a Dukovo computer, and `dukovo preview` shows it here",
    ))
}
