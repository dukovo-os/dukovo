// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Carries the app's question for a permission to the window server, and
//! what that says of the permissions to the app (ADR 1270).

use dukui_platform::Platform;
use dukui_platform::permissions::Permission;
use window_protocols::permissions::REASON_MOST;

use super::{AppHost, Common, WindowHost};
use crate::log;
use crate::permission::PermissionKind;

impl WindowHost {
    /// Sends the question that the runtime has for the person, if any, with
    /// the app's reason in their language.
    pub(super) fn ask_permission<P: Platform>(&mut self, app: &mut Common<P>) {
        // One that is not sent is done with, and the next follows it.
        while let Some((kind, reason)) = app.runtime.permission_to_ask() {
            let reason = quoted(&self.tree.env().text(&reason));
            if reason.is_empty() {
                app.runtime.permission_put_off();
                log::bug(format_args!("{kind:?} is asked for with an empty reason"));
            } else if let Err(error) = app.platform.ask_permission(kind.name(), &reason) {
                log::info(format_args!("nobody can be asked for {kind:?}: {error}"));
                app.runtime.permission_put_off();
            }
        }
    }
}

impl<P: Platform> AppHost<P> {
    /// Takes in what the platform told of a permission. The window server
    /// may know more of them than the app does.
    pub(super) fn permission_told(&mut self, told: Permission) {
        let runtime = &mut self.app.runtime;
        match told {
            Permission::Stands { permission, state } => {
                if let Some(kind) = PermissionKind::of_name(&permission) {
                    runtime.permission_stands(kind, state);
                }
            }
            Permission::Answered { permission, outcome } => {
                if let Some(kind) = PermissionKind::of_name(&permission) {
                    runtime.permission_came_to(kind, outcome);
                }
            }
        }
    }
}

/// `reason` as the window server takes it: one line that shows, of no more
/// bytes than it quotes.
fn quoted(reason: &str) -> String {
    let mut line = consent::plain(reason);
    line.truncate(line.floor_char_boundary(REASON_MOST));
    line.trim().to_owned()
}
