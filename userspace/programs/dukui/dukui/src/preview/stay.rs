// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The folders an app has while it is previewed: one for its own files, and
//! a home with a few of a person's, which its choosers show. Both are made
//! as it starts and go as it ends, so that nothing it does reaches the
//! developer's files. Those of an app that was stopped, as with Ctrl+C, go
//! as the next one starts. Where the window that shows it names their folder
//! (`DUKUI_PREVIEW_HOME`), they are the window's: the app's next build finds
//! them as this one leaves them.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

/// The files of the home, each with what is in it.
const FILES: [(&str, &str); 9] = [
    ("Documents/Letter to the landlord.txt", "Dear Ms. Okafor,\n\nThe tap drips again.\n"),
    ("Documents/Budget.csv", "Month,Rent,Food\nJanuary,900,310\nFebruary,900,285\n"),
    ("Documents/Trips/Packing list.md", "# Packing list\n\n- Boots\n- Lamp\n- Map\n"),
    ("Documents/Trips/Lake.md", "# Lake\n\nLeave Friday after four.\n"),
    ("Documents/Recipes/Bread.md", "# Bread\n\nFlour, water, salt, and a day.\n"),
    ("Downloads/Ticket.html", "<!doctype html>\n<title>Ticket</title>\n<p>Seat 14A\n"),
    ("Development/hello/main.rs", "fn main() {\n    println!(\"Hello\");\n}\n"),
    ("Pictures/Sun.svg", SUN),
    ("Pictures/Night/Moon.svg", MOON),
];

const SUN: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 96 64\">\
    <rect width=\"96\" height=\"64\" fill=\"#8ec7ff\"/>\
    <circle cx=\"66\" cy=\"22\" r=\"11\" fill=\"#ffd35a\"/>\
    <path d=\"M0 64V44q24-14 48 0t48-4v24z\" fill=\"#3f8f57\"/></svg>\n";

const MOON: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 96 64\">\
    <rect width=\"96\" height=\"64\" fill=\"#0b1530\"/>\
    <circle cx=\"30\" cy=\"20\" r=\"9\" fill=\"#e9eefc\"/>\
    <path d=\"M0 64V50q24-10 48 0t48-2v16z\" fill=\"#1c2f57\"/></svg>\n";

/// The empty folders of the home.
const FOLDERS: [&str; 3] = ["Desktop", "Music", "Videos"];

/// The start of the name of a process's own folder. Digits follow.
const NAMED: &str = "dukovo-preview-";

/// The file of such a folder that its process holds locked while it runs.
const HELD: &str = "held";

/// The folders, which go with this unless they are the window's.
#[derive(Debug)]
pub(super) struct Stay {
    root: PathBuf,
    /// The lock on this process's own folder.
    held: Option<File>,
}

impl Stay {
    /// The folders below the one that is `given`, as they are or made there,
    /// or else ones for this process alone.
    ///
    /// # Errors
    ///
    /// When they cannot be made.
    pub(super) fn new(given: Option<PathBuf>) -> io::Result<Stay> {
        let Some(root) = given else { return Stay::of_its_own() };
        let stay = Stay { root, held: None };
        // The home is made last.
        if !stay.home().is_dir() {
            stay.furnish()?;
        }
        Ok(stay)
    }

    fn of_its_own() -> io::Result<Stay> {
        let within = std::env::temp_dir();
        let number = u64::from_le_bytes(sysapi::random::bytes()?);
        let root = within.join(format!("{NAMED}{number:016x}"));
        create_private(&root)?;
        // It has its name once it is locked, so that nobody takes it for one
        // that was left.
        let making = root.join("making");
        let held = File::create_new(&making)?;
        held.lock()?;
        fs::rename(making, root.join(HELD))?;
        remove_left(&within, &root);
        let stay = Stay { root, held: Some(held) };
        stay.furnish()?;
        Ok(stay)
    }

    /// Makes the folders, and the files of the home.
    fn furnish(&self) -> io::Result<()> {
        fs::create_dir_all(self.data())?;
        let home = self.root.join("moving-in");
        for folder in FOLDERS {
            fs::create_dir_all(home.join(folder))?;
        }
        for (name, holds) in FILES {
            let path = home.join(name);
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder)?;
            }
            fs::write(path, holds)?;
        }
        fs::rename(home, self.home())
    }

    /// The folder of the app's own files.
    pub(super) fn data(&self) -> PathBuf {
        self.root.join("data")
    }

    /// The person's home.
    pub(super) fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    /// The folder they are below.
    pub(super) fn root(&self) -> &Path {
        &self.root
    }
}

/// Makes the folder `root`, which its owner alone may look into, for every
/// account shares the folder it is in. One that is there already is not this
/// process's to use.
#[cfg_attr(not(unix), expect(unused_mut, reason = "Windows gives each account a folder"))]
fn create_private(root: &Path) -> io::Result<()> {
    let mut make = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(root)
}

impl Drop for Stay {
    fn drop(&mut self) {
        // Windows removes no file that is open.
        if self.held.take().is_none() {
            return;
        }
        if let Err(error) = fs::remove_dir_all(&self.root) {
            let root: &Path = &self.root;
            crate::log::info(format_args!("{} stays: {error}", root.display()));
        }
    }
}

/// Removes from `within` the folders of processes that ended without doing
/// so. `own` is this process's.
fn remove_left(within: &Path, own: &Path) {
    let Ok(entries) = fs::read_dir(within) else { return };
    for entry in entries.flatten() {
        let root = entry.path();
        let is_named = entry.file_name().to_str().is_some_and(|name| name.starts_with(NAMED));
        if is_named && root != own && is_left(&root, own) {
            // Another may be at it too, or it stays for the next.
            let _ = fs::remove_dir_all(root);
        }
    }
}

/// Whether nobody holds the folder `root`, and it is of the person who has
/// `own`.
fn is_left(root: &Path, own: &Path) -> bool {
    let is_file = |file: &Path| fs::symlink_metadata(file).is_ok_and(|meta| meta.is_file());
    let held = root.join(HELD);
    is_of_same(root, own)
        && is_file(&held)
        && File::open(held).is_ok_and(|held| held.try_lock().is_ok())
}

/// Whether one person has the folders `one` and `other`. The temporary
/// folder of a Unix is everybody's.
#[cfg(unix)]
fn is_of_same(one: &Path, other: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;

    let owner = |path: &Path| {
        let folder = fs::symlink_metadata(path).ok().filter(fs::Metadata::is_dir)?;
        Some(folder.uid())
    };
    owner(one).is_some_and(|uid| owner(other) == Some(uid))
}

/// The temporary folder is the person's own.
#[cfg(not(unix))]
fn is_of_same(_: &Path, _: &Path) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stay_has_a_home_with_files_and_leaves_nothing() {
        let stay = Stay::new(None).unwrap();
        let root = stay.root().to_path_buf();
        assert!(stay.data().is_dir());
        assert!(stay.home().join("Documents/Trips/Packing list.md").is_file());
        assert!(stay.home().join("Music").is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&root).unwrap().permissions().mode() & 0o777, 0o700);
        }
        fs::write(stay.data().join("notes.toml"), "").unwrap();
        drop(stay);
        assert!(!root.exists());
    }

    #[test]
    fn two_stays_share_nothing() {
        let (one, other) = (Stay::new(None).unwrap(), Stay::new(None).unwrap());
        assert_ne!(one.root(), other.root());
    }

    #[test]
    fn what_a_stopped_app_left_goes_as_the_next_starts() {
        let (running, mut stopped) = (Stay::new(None).unwrap(), Stay::new(None).unwrap());
        // The system lets go of the lock of a process that is gone.
        drop(stopped.held.take());
        let other = std::env::temp_dir().join(format!("{NAMED}of-another-{}", std::process::id()));
        fs::create_dir(&other).unwrap();
        let next = Stay::new(None).unwrap();
        assert!(!stopped.root().exists());
        assert!(running.home().is_dir() && next.home().is_dir());
        assert!(other.is_dir(), "it may have been made only now");
        fs::remove_dir(other).unwrap();
    }

    #[test]
    fn the_folders_of_a_window_are_there_for_the_next_build() {
        let folder = std::env::temp_dir().join(format!("dukui-stay-{}", std::process::id()));
        let stay = Stay::new(Some(folder.clone())).unwrap();
        fs::write(stay.data().join("notes.toml"), "kept").unwrap();
        fs::remove_file(stay.home().join("Pictures/Sun.svg")).unwrap();
        drop(stay);
        let next = Stay::new(Some(folder.clone())).unwrap();
        assert_eq!(fs::read_to_string(next.data().join("notes.toml")).unwrap(), "kept");
        assert!(!next.home().join("Pictures/Sun.svg").exists(), "it was thrown away");
        assert!(next.home().join("Documents/Recipes/Bread.md").exists());
        fs::remove_dir_all(folder).unwrap();
    }
}
