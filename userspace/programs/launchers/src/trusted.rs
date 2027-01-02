// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What of a person's home the desktop runs or goes by (ADR 1214): a command
//! that one of these names starts outside every sandbox. Whatever hands an
//! app a part of the home, `bundle run` or docd(8), keeps these from being
//! changed by it, by whatever way they are reached.

use settings_file::{desktop, windows};

use crate::own;

/// Where desktopd keeps what it remembers, below a home: the lines that the
/// Run box offers, and what ran when the person signed out.
pub const DESKTOP_STATE: &str = ".local/state/desktopd";

/// Where windowd keeps what its next start goes by, below a home: the note of
/// the screens that a trial puts back, and the note of a desktop that did not
/// come up. The first is written beside itself and renamed, so the folder is
/// the place and not the file.
pub const WINDOWS_STATE: &str = ".local/state/windowd";

/// The folder below a home that people's apps' data was in once (ADR 1099).
/// bundled(8) takes a folder there for the data of the app of its name as that
/// app first runs, so an app that made one would choose what the other starts
/// with.
pub const APP_DATA: &str = "app-data";

/// The settings files, below a home. A new version of one is written beside
/// it.
pub const SETTINGS: [&str; 2] = [desktop::PERSONAL, windows::PERSONAL];

/// The folders of files, below a home. A file in one may be a link. Beside
/// them nothing puts anything into [`APP_DATA`].
pub const FOLDERS: [&str; 3] = [own::PERSONAL, DESKTOP_STATE, WINDOWS_STATE];
