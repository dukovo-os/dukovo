// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The program: one process with all the windows of a person, however often
//! `text-editor` is started.

use dukui::prelude::*;

use crate::clients::Desk;
use crate::kept::Kept;
use crate::papers::Papers;
use crate::prefs::Prefs;
use crate::prefs_window::PrefsWindow;
use crate::system::System;
use crate::window::Editor;

/// The editor's name among the apps.
const ID: &str = "org.dukovo.text";

/// Runs the editor until its last window is closed, or with `waits` until
/// those of the files on its command line are.
///
/// # Errors
///
/// When there is no desktop to open a window on.
pub fn launch(waits: bool) -> dukui::Result {
    if waits { app().launch_and_wait() } else { app().launch() }
}

/// The editor.
#[must_use]
pub fn app() -> App {
    app_of(System::of_computer())
}

/// The editor on `system`, which tests play.
#[must_use]
pub fn app_of(system: System) -> App {
    App::new(ID)
        .stored::<Kept>()
        .stored::<Prefs>()
        .model_with(move || Papers::new(Shared::of_app(), system))
        .model_with(|| Desk::new(Shared::of_app()))
        .documents(|doc| Editor::new(doc).window())
        .preferences(PrefsWindow::window)
}
