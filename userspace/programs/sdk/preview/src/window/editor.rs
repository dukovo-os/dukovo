// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Opening a place in the code in the person's own editor, and the words
//! for it when that cannot be.

use std::process::ExitStatus;

use dukui::prelude::*;
use window_parts::editor::{self, Trouble};

pub use window_parts::editor::Spot;

/// Opens `spot` in the person's editor. With none, says why. `failed` is told
/// the program and how it ended, if it ends without having opened the file.
pub fn open(
    spot: &Spot,
    failed: impl FnOnce(String, ExitStatus) + Send + 'static,
) -> Result<(), Text> {
    editor::open(spot, failed).map_err(|trouble| match trouble {
        Trouble::NoEditor => t!("editor-none"),
        Trouble::NeedsTerminal(program) => t!("editor-in-a-terminal", program = program),
        Trouble::NotStarted { program, reason } => {
            t!("editor-not-started", program = program, reason = reason)
        }
    })
}
