// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The folders of fonts that every program reads, in their order (ADR 1313).
//!
//! The image's comes first. After it come those of the bundles that bring
//! fonts, by the bundles' IDs: bundled(8) keeps a link to each in
//! [`BUNDLES`], named by the ID. The folders of fonts that an administrator
//! adds for everyone, and then the person's own, follow when there is a
//! service that installs such fonts. Each folder has an index of its own
//! ([`INDEX`]), and a family that two of them have is the first one's.
//!
//! When a program lacks the letters of a font that is installed, look
//! whether its bundle has a link in [`BUNDLES`], and whether that leads to a
//! folder with an index.

use std::fs;
use std::path::{Component, Path, PathBuf};

/// Where the image keeps its fonts.
pub const IMAGE: &str = "/system/resources/fonts";

/// Where bundled keeps a link to the folder of each installed bundle that
/// brings fonts.
pub const BUNDLES: &str = "/applications/.fonts";

/// The most folders of bundles that a program reads: each costs it a small
/// file as it starts.
pub const BUNDLES_MAX: usize = 64;

/// The index's name in each folder of fonts.
pub const INDEX: &str = "index";

/// The folders of fonts on this computer, in the order a program takes them.
/// They are read once, as a program starts: a bundle that is installed later
/// is there at its next start.
#[must_use]
pub fn folders() -> Vec<PathBuf> {
    let mut folders = vec![PathBuf::from(IMAGE)];
    folders.extend(of_bundles(Path::new(BUNDLES)));
    folders
}

/// Where the links in `links` lead, by the links' names. What is no link to
/// a whole path is passed over, and so are those after the first
/// [`BUNDLES_MAX`], and `links` when it is not there, as on a computer with no
/// bundle of fonts.
#[must_use]
pub fn of_bundles(links: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(links) else { return Vec::new() };
    let mut names: Vec<_> = entries.filter_map(|entry| Some(entry.ok()?.file_name())).collect();
    names.sort();
    let leads = names.iter().filter_map(|name| fs::read_link(links.join(name)).ok());
    leads.filter(|folder| is_whole(folder)).take(BUNDLES_MAX).collect()
}

/// Whether `path` starts at the root and goes only down from there.
fn is_whole(path: &Path) -> bool {
    path.is_absolute() && !path.components().any(|part| part == Component::ParentDir)
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn the_bundles_folders_come_by_their_ids_and_only_whole_paths_are_taken() {
        let links = std::env::temp_dir().join(format!("font-folders-{}", std::process::id()));
        let _ = fs::remove_dir_all(&links);
        assert_eq!(of_bundles(&links), Vec::<PathBuf>::new());
        fs::create_dir_all(&links).unwrap();
        for (id, folder) in [
            ("org.example.more", "/applications/more/share/fonts"),
            ("com.example.fonts", "/applications/fonts/fonts"),
            ("org.example.near", "../near/fonts"),
            ("org.example.up", "/applications/../home/ada/fonts"),
        ] {
            symlink(folder, links.join(id)).unwrap();
        }
        fs::write(links.join("a-file"), "/applications/a/fonts").unwrap();
        let found = of_bundles(&links);
        let expected = ["/applications/fonts/fonts", "/applications/more/share/fonts"];
        assert_eq!(found, expected.map(PathBuf::from));
        for more in 0..BUNDLES_MAX {
            symlink("/applications/more", links.join(format!("org.example.x{more}"))).unwrap();
        }
        let found = of_bundles(&links);
        fs::remove_dir_all(&links).unwrap();
        assert_eq!(found.len(), BUNDLES_MAX);
        assert_eq!(found[0], Path::new(expected[0]));
    }

    #[test]
    fn the_images_folder_is_always_the_first() {
        assert_eq!(folders()[0], Path::new(IMAGE));
        assert_eq!(Path::new(crate::PATH), Path::new(IMAGE).join(INDEX));
    }
}
