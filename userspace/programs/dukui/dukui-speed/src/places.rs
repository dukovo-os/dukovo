// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the things are of the person whose desktop the rows run: below the
//! home folder of the window server, where `dukui-speed` puts them and
//! `speed-desktop` finds them. So no row reads what a person of the machine
//! has, nor changes it.

use std::path::{Path, PathBuf};

use desktopd::person::Places;

/// The person's home folder, new for each row.
#[must_use]
pub fn person(home: &Path) -> PathBuf {
    home.join("person")
}

/// The socket of the service that lists the person's apps.
#[must_use]
pub fn apps(home: &Path) -> PathBuf {
    home.join("apps.socket")
}

/// The socket at which the person's notifications are told.
#[must_use]
pub fn notifyd(home: &Path) -> PathBuf {
    home.join("notifyd.socket")
}

/// The socket the desktop of the measuring build tells its frames on.
#[must_use]
pub fn frames(home: &Path) -> PathBuf {
    home.join("frames.socket")
}

/// All of them, for the desktop of a window server whose home folder is
/// `home`. The rest is the system's.
#[must_use]
pub fn of_the_rows(home: &Path) -> Places {
    let person = person(home);
    // Nobody's choices for the machine make the numbers theirs.
    let settings = person.join("no-system-settings.json");
    let (bundled, notifyd) = (apps(home), Some(notifyd(home)));
    Places { settings, bundled, notifyd, ..Places::of_the_system(person) }
}
