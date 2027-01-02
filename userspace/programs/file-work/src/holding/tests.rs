// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use super::{Holding, LINKS_MAX, LOOKS_MAX, top_of};

/// A folder that goes with its test, which has the home `home` in it.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let made = MADE.fetch_add(1, Ordering::Relaxed);
        let name = format!("holding-{}-{made}", std::process::id());
        let scratch = Scratch(std::env::temp_dir().canonicalize().unwrap().join(name));
        fs::create_dir_all(scratch.0.join("home")).unwrap();
        scratch
    }

    fn folder(&self, name: &str) {
        fs::create_dir_all(self.0.join(name)).unwrap();
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const NAMES: [&str; 2] = ["album.list", ".album"];

#[test]
fn a_folder_has_the_entry_that_it_or_one_above_it_holds_up_to_the_home() {
    let scratch = Scratch::new();
    scratch.folder("home/sea/2026/july");
    scratch.folder("home/other");
    // Only that it is there counts, also as a link that leads nowhere.
    symlink("nowhere", scratch.path("home/sea/album.list")).unwrap();
    let home = scratch.path("home");
    let has = |folder: &str| Holding::new(NAMES, &home).has(&scratch.path(folder));
    assert!(has("home/sea"));
    assert!(has("home/sea/2026/july"));
    assert!(!has("home/other"));
    assert!(!has("home/gone"));
    scratch.folder(".album");
    assert!(!has("home/other"), "what is above the home does not count");
    scratch.folder("home/.album");
    assert!(has("home/other"), "the home itself does");
}

#[test]
fn what_lies_above_is_told_by_where_a_folder_is_and_not_by_the_link_to_it() {
    let scratch = Scratch::new();
    scratch.folder("home/sea/july");
    scratch.folder("home/sea/.album");
    scratch.folder("home/plain");
    scratch.folder("home/links/.album");
    symlink("../sea/july", scratch.path("home/links/to-july")).unwrap();
    symlink(scratch.path("home/plain"), scratch.path("home/links/to-plain")).unwrap();
    let home = scratch.path("home");
    let has = |folder: &str| Holding::new(NAMES, &home).has(&scratch.path(folder));
    assert!(has("home/links/to-july"));
    assert!(!has("home/links/to-plain"), "the folder with the link is not above it");
}

#[test]
fn links_in_a_circle_come_to_an_end() {
    let scratch = Scratch::new();
    symlink("b", scratch.path("home/a")).unwrap();
    symlink("a", scratch.path("home/b")).unwrap();
    let home = scratch.path("home");
    let mut holding = Holding::new(NAMES, &home);
    assert!(!holding.has(&scratch.path("home/a")));
    let way = scratch.path("home").matches('/').count();
    assert_eq!(holding.looks, way + LINKS_MAX + 1);
}

#[test]
fn another_computer_and_a_phone_are_not_asked_also_not_through_a_link() {
    let scratch = Scratch::new();
    symlink("/network/nas:/films", scratch.path("home/films")).unwrap();
    let home = scratch.path("home");
    let looks = |folder: &str| {
        let mut holding = Holding::new(NAMES, &home);
        assert!(!holding.has(folder), "{folder}");
        holding.looks
    };
    assert_eq!(looks("/network/nas:/films/2026"), 0);
    assert_eq!(looks("/phones/Pixel 9/DCIM"), 0);
    // Each part of the way to the link, and the link.
    let link = scratch.path("home/films");
    assert_eq!(looks(&format!("{link}/2026")), link.matches('/').count());
}

#[test]
fn a_folder_is_looked_at_once_and_many_folders_come_to_an_end() {
    let scratch = Scratch::new();
    scratch.folder("home/sea/.album");
    let home = scratch.path("home");
    let mut holding = Holding::new(NAMES, &home);
    assert!(holding.has(&scratch.path("home/sea")));
    let looks = holding.looks;
    assert!(holding.has(&scratch.path("home/sea")));
    assert_eq!(holding.looks, looks);
    for folder in 0..LOOKS_MAX {
        assert!(!holding.has(&scratch.path(&format!("home/{folder}"))));
    }
    scratch.folder("home/sea/july");
    assert!(!holding.has(&scratch.path("home/sea/july")), "no look is left");
}

#[test]
fn nothing_is_looked_at_for_no_names() {
    let mut holding = Holding::new([], "/users/dana");
    assert!(!holding.has("/users/dana"));
    assert_eq!(holding.looks, 0);
}

#[test]
fn the_highest_folder_is_the_home_or_the_drive() {
    let top = |real| top_of(real, "/users/dana");
    assert_eq!(top("/users/dana/sea/july"), "/users/dana");
    assert_eq!(top("/users/sam/sea"), "/users/sam");
    assert_eq!(top("/volumes/Photos/sea/july"), "/volumes/Photos");
    assert_eq!(top("/volumes/Photos"), "/volumes/Photos");
    assert_eq!(top("/volumes"), "/");
    assert_eq!(top("/shared/everyone/sea"), "/");
}
