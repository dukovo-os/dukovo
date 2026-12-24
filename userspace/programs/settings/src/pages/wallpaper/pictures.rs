// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the page has to know of the pictures there are: which the slide
//! show takes, by the rules that desktopd(8) reads a folder by, and which
//! have a side for the light theme.

use std::fs;
use std::io;
use std::path::Path;

use settings_file::desktop::Picture;

/// The endings of the files that the slide show takes.
const EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "svg"];

/// The most bytes of a picture's file that the slide show takes.
const FILE_MOST: u64 = 64 * 1024 * 1024;

/// The most entries of a folder that are looked at, which is as far as the
/// slide show looks.
const ENTRIES_MOST: usize = 10_000;

/// Whether the file at `path` is one that the slide show takes: a picture
/// by its ending, no larger than it reads, and not a link.
fn taken(path: &Path) -> bool {
    let ending = path.extension().and_then(|end| end.to_str());
    ending.is_some_and(|end| EXTENSIONS.iter().any(|it| it.eq_ignore_ascii_case(end)))
        && fs::symlink_metadata(path).is_ok_and(|file| file.is_file() && file.len() <= FILE_MOST)
}

/// Whether `picture` is one of a slide show of `folder`, or without one of
/// the system's pictures in `system`.
pub(super) fn in_set(folder: Option<&Path>, system: &Path, picture: &Picture) -> bool {
    match (folder, picture) {
        (None, Picture::Named(name)) => {
            !name.contains(['/', '.']) && taken(&system.join(format!("{name}.svg")))
        }
        (Some(folder), Picture::File(path)) => path.parent() == Some(folder) && taken(path),
        _ => false,
    }
}

/// Whether there is a picture in `folder`.
///
/// # Errors
///
/// Why the folder is not read.
pub(super) fn holds_one(folder: &Path) -> io::Result<bool> {
    for entry in fs::read_dir(folder)?.take(ENTRIES_MOST) {
        if taken(&entry?.path()) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether `picture` looks another way in the light theme than in the dark
/// one. Twilight has Daybreak for its light side.
pub(super) fn has_two_sides(system: &Path, picture: &Picture) -> bool {
    match picture {
        Picture::Named(name) => {
            name == "twilight" || system.join(format!("{name}.light.svg")).is_file()
        }
        Picture::File(_) | Picture::Color(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    use super::*;

    /// A folder of the test's own with the files `names`.
    fn folder(name: &str, names: &[&str]) -> PathBuf {
        let at = std::env::temp_dir().join(format!("settings-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&at);
        fs::create_dir_all(&at).unwrap();
        for name in names {
            fs::write(at.join(name), "x").unwrap();
        }
        at
    }

    #[test]
    fn the_set_of_a_slide_show_is_the_pictures_right_in_its_folder() {
        let at = folder("set", &["a.PNG", "notes.txt", "tide.svg", "tide.light.svg"]);
        symlink(at.join("a.PNG"), at.join("link.png")).unwrap();
        let file = |name: &str| Picture::File(at.join(name));
        assert!(in_set(Some(&at), &at, &file("a.PNG")));
        for other in [file("notes.txt"), file("link.png"), file("gone.png"), file("sub/a.png")] {
            assert!(!in_set(Some(&at), &at, &other), "{other:?}");
        }
        assert!(!in_set(Some(&at), &at, &Picture::Named("tide".into())));
        assert!(in_set(None, &at, &Picture::Named("tide".into())));
        assert!(!in_set(None, &at, &Picture::Named("tide.light".into())));
        assert!(!in_set(None, &at, &file("tide.svg")));
        assert!(!in_set(None, &at, &Picture::Color(0)));
        assert!(holds_one(&at).unwrap());
        assert!(!holds_one(&folder("none", &["notes.txt"])).unwrap());
        assert!(holds_one(&at.join("gone")).is_err());
        assert!(has_two_sides(&at, &Picture::Named("tide".into())));
        assert!(has_two_sides(&at, &Picture::Named("twilight".into())));
        assert!(!has_two_sides(&at, &Picture::Named("ember".into())));
        fs::remove_dir_all(&at).unwrap();
    }
}
