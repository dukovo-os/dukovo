// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A picture of the person's as what is behind their windows, which is a
//! key of desktop.json(5) that the desktop follows.

use std::path::Path;

use dukui::{Text, t};
use serde_json::json;
use settings_file::desktop::{Desktop, PERSONAL, SYSTEM};
use settings_file::{change, with};

use crate::kinds::Kind;
use crate::places::Places;

/// The kinds of pictures that the desktop shows behind the windows.
const KINDS: [&str; 5] = ["image/png", "image/jpeg", "image/gif", "image/webp", "image/svg+xml"];

/// Whether a file of the kind `kind` can be behind the windows.
#[must_use]
pub fn can_be(kind: Kind) -> bool {
    matches!(kind, Kind::Known(known) if KINDS.contains(&known.name()))
}

/// Has the desktop show the picture at `path` behind the windows from now
/// on. One screen or desktop that has a picture of its own keeps it. This
/// waits for the disk.
///
/// # Errors
///
/// Why it stays as it is, in words for the person.
pub fn set(path: &str, places: &Places) -> Result<(), Text> {
    write(path, Path::new(SYSTEM), &Path::new(places.home()).join(PERSONAL))
}

fn write(path: &str, system: &Path, person: &Path) -> Result<(), Text> {
    let (desktop, _) = Desktop::read(system, None);
    if desktop.is_fixed("wallpaper.picture") || desktop.is_fixed("wallpaper.slide_minutes") {
        return Err(t!("file-kit-wallpaper-fixed"));
    }
    let written = change(person, |before| {
        let picture = with(before, &["wallpaper"], "picture", &json!(path))?;
        // A slide show would go on to its next picture.
        with(Some(&picture), &["wallpaper"], "slide_minutes", &json!(0)).map(Some)
    });
    written.map(|_| ()).map_err(|why| t!("file-kit-wallpaper-unwritten", why = why))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{can_be, write};
    use crate::kinds;
    use crate::list::What;
    use crate::scratch::Scratch;

    fn files(scratch: &Scratch) -> [PathBuf; 2] {
        ["system.json", "person.json"].map(|name| scratch.path(name).into())
    }

    #[test]
    fn a_picture_that_the_desktop_reads_can_be_behind_the_windows() {
        let kind = |name| kinds::of(name, What::File, None);
        assert!(can_be(kind("coast.jpg")) && can_be(kind("coast.PNG")));
        assert!(!can_be(kind("coast.tiff")) && !can_be(kind("plan.txt")) && !can_be(kind("coast")));
    }

    #[test]
    fn the_picture_is_written_beside_what_is_there_and_ends_a_slide_show() {
        let scratch = Scratch::new();
        let [system, person] = files(&scratch);
        scratch.write("person.json", r#"{"theme": "dark", "wallpaper": {"slide_minutes": 5}}"#);
        write("/users/dana/pictures/coast.jpg", &system, &person).unwrap();
        let text = std::fs::read_to_string(&person).unwrap();
        let after: serde_json::Value = serde_json::from_str(&text).unwrap();
        let wallpaper =
            serde_json::json!({"slide_minutes": 0, "picture": "/users/dana/pictures/coast.jpg"});
        assert_eq!(after, serde_json::json!({"theme": "dark", "wallpaper": wallpaper}));
    }

    #[test]
    fn what_the_administrator_fixed_stays() {
        let scratch = Scratch::new();
        let [system, person] = files(&scratch);
        scratch.write("system.json", r#"{"fixed": ["wallpaper.picture"]}"#);
        assert!(write("/users/dana/pictures/coast.jpg", &system, &person).is_err());
        assert!(!person.exists());
    }
}
