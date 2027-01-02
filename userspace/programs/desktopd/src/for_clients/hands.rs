// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! All that a client's call has the desktop ask of the window server: to do
//! the acts that the person said yes to, named by their serial alone. The
//! commands for clients ask it of nothing else.

use std::num::NonZeroU32;

use dukui::prelude::*;
use dukui::shell::ShellRequest;

use super::ForClients;

/// Has the window server do the acts under `serial`.
pub(super) fn act(serial: NonZeroU32, cx: &mut ModelCx<ForClients>) {
    cx.ask_shell(ShellRequest::Act(serial.get()));
}
