// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The system's notices that something in the followed folders changed.
//!
//! A notice says no more than that a look is worth it. Dukovo and Linux give
//! them by inotify, macOS and Windows by what the `notify` crate asks there.
//! A folder on another computer's disk gives none of what that computer
//! changes ([`is_elsewhere`]), nor does one the system has no notices left
//! for: such a project is looked at each second.

use std::path::Path;

#[cfg(any(target_os = "linux", target_os = "radix"))]
#[path = "notices/inotify.rs"]
mod system;
#[cfg(not(any(target_os = "linux", target_os = "radix")))]
#[path = "notices/others.rs"]
mod system;

pub(crate) use system::Notices;

/// The kinds of file systems that lie on another computer, or outside of
/// the virtual machine this one is, as the systems' tables of mounts call
/// them. WSL has Windows' drives as `9p`.
const ELSEWHERE: [&str; 20] = [
    "9p",
    "afpfs",
    "afs",
    "ceph",
    "cifs",
    "davfs",
    "drvfs",
    "fuse.rclone",
    "fuse.sshfs",
    "fuse.vmhgfs-fuse",
    "macfuse",
    "nfs",
    "nfs4",
    "prl_fs",
    "smb",
    "smb3",
    "smbfs",
    "vboxsf",
    "virtiofs",
    "webdav",
];

/// Whether the file system of `folder` is on another computer, whose
/// changes give no notices here.
pub(crate) fn is_elsewhere(folder: &Path) -> bool {
    let folder = folder.canonicalize().unwrap_or_else(|_| folder.to_path_buf());
    kind_of(&folder).is_some_and(|kind| ELSEWHERE.contains(&kind.as_str()))
}

/// The kind of the file system `folder` is on, from the table of mounts.
#[cfg(any(target_os = "linux", target_os = "radix"))]
fn kind_of(folder: &Path) -> Option<String> {
    let table = if cfg!(target_os = "radix") { "/processes/mounts" } else { "/proc/self/mounts" };
    kind_in(&std::fs::read_to_string(table).ok()?, folder)
}

/// The kind of the file system `folder` is on, in the text of a table of
/// mounts: what is mounted, where, and its kind, with a space written as
/// `\040`. The last line that fits counts, as it lies over the ones before.
#[cfg(any(target_os = "linux", target_os = "radix"))]
fn kind_in(table: &str, folder: &Path) -> Option<String> {
    let mut found: Option<(usize, &str)> = None;
    for line in table.lines() {
        let mut fields = line.split(' ').skip(1);
        let (Some(at), Some(kind)) = (fields.next(), fields.next()) else { continue };
        let at = at.replace("\\040", " ");
        if folder.starts_with(&at) && found.is_none_or(|(length, _)| at.len() >= length) {
            found = Some((at.len(), kind));
        }
    }
    found.map(|(_, kind)| kind.to_string())
}

/// The kind of the file system `folder` is on.
#[cfg(target_os = "macos")]
fn kind_of(folder: &Path) -> Option<String> {
    let name = rustix::fs::statfs(folder).ok()?.f_fstypename;
    let name: Vec<u8> = name.iter().map(|c| c.cast_unsigned()).take_while(|c| *c != 0).collect();
    String::from_utf8(name).ok()
}

/// The kind of the file system `folder` is on: a drive of another computer
/// has a path that names the computer, also where it has a letter here.
#[cfg(windows)]
fn kind_of(folder: &Path) -> Option<String> {
    use std::path::{Component, Prefix};
    match folder.components().next()? {
        Component::Prefix(prefix) => match prefix.kind() {
            Prefix::UNC(..) | Prefix::VerbatimUNC(..) => Some("smb".into()),
            _ => None,
        },
        _ => None,
    }
}

/// The kind of the file system `folder` is on, which is not known here.
#[cfg(not(any(target_os = "linux", target_os = "radix", target_os = "macos", windows)))]
fn kind_of(_: &Path) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;
    use crate::testing::Scratch;

    /// A notice comes within this time on the slowest computer that tests.
    const COMES: Duration = Duration::from_secs(20);

    #[test]
    fn each_kind_of_change_in_a_followed_folder_gives_a_notice() {
        let folder = Scratch::new("notices");
        folder.write("src/main.rs", "one");
        let (sender, heard) = mpsc::channel();
        let mut notices = Notices::new(&[], move || {
            let _ = sender.send(());
        })
        .unwrap();
        let folders: BTreeSet<_> = [folder.path().into(), folder.path().join("src")].into();
        assert!(notices.follow(&folders).unwrap());
        assert!(!notices.follow(&folders).unwrap(), "nothing more is followed");
        let at = |name: &str| folder.path().join(name);
        let changes: [&dyn Fn(); 4] = [
            &|| folder.write("src/main.rs", "two"),
            &|| folder.write("src/more.rs", ""),
            &|| fs::rename(at("src/more.rs"), at("src/less.rs")).unwrap(),
            &|| fs::remove_file(at("src/less.rs")).unwrap(),
        ];
        for (number, change) in changes.iter().enumerate() {
            change();
            heard.recv_timeout(COMES).unwrap_or_else(|_| panic!("change {number}"));
            // One change may give several.
            while heard.recv_timeout(Duration::from_millis(300)).is_ok() {}
        }
    }

    #[test]
    fn a_folder_that_is_passed_over_gives_no_notice() {
        let folder = Scratch::new("notices-not");
        folder.write("target/a.o", "one");
        let (sender, heard) = mpsc::channel();
        let not = [folder.path().join("target")];
        let mut notices = Notices::new(&not, move || {
            let _ = sender.send(());
        })
        .unwrap();
        notices.follow(&[folder.path().into()].into()).unwrap();
        // macOS may tell of the folder that was made just before this, however
        // late: that comes once, and what a write gives comes each time.
        let is_silent = || heard.recv_timeout(Duration::from_millis(300)).is_err();
        let passes_over = (0..5).any(|_| {
            while !is_silent() {}
            folder.write("target/a.o", "two");
            folder.write("target/b.o", "two");
            is_silent()
        });
        assert!(passes_over);
        folder.write("main.rs", "");
        heard.recv_timeout(COMES).unwrap();
    }

    #[cfg(any(target_os = "linux", target_os = "radix"))]
    #[test]
    fn a_folder_that_was_moved_is_followed_where_it_is() {
        let folder = Scratch::new("notices-moved");
        folder.write("a/main.rs", "one");
        let (sender, heard) = mpsc::channel();
        let mut notices = Notices::new(&[], move || {
            let _ = sender.send(());
        })
        .unwrap();
        notices.follow(&[folder.path().into(), folder.path().join("a")].into()).unwrap();
        fs::rename(folder.path().join("a"), folder.path().join("b")).unwrap();
        notices.follow(&[folder.path().into(), folder.path().join("b")].into()).unwrap();
        while heard.recv_timeout(Duration::from_millis(300)).is_ok() {}
        folder.write("b/main.rs", "two");
        heard.recv_timeout(COMES).unwrap();
    }

    #[cfg(any(target_os = "linux", target_os = "radix"))]
    #[test]
    fn the_mount_nearest_to_a_folder_says_what_kind_it_is_on() {
        let table = "/dev/vda1 / ext4 rw 0 0\nnas:/home /home nfs4 rw 0 0\n\
                     /dev/sdb1 /home/alex/a\\040disk btrfs rw 0 0\nC: /mnt/c 9p rw 0 0\nbad\n";
        let kind = |folder: &str| kind_in(table, Path::new(folder)).unwrap();
        assert_eq!(kind("/srv/notes"), "ext4");
        assert_eq!(kind("/home/alex/notes"), "nfs4");
        assert_eq!(kind("/home/alex/a disk/notes"), "btrfs");
        assert_eq!(kind("/homes"), "ext4");
        assert!(ELSEWHERE.contains(&kind("/mnt/c/notes").as_str()));
        assert!(!is_elsewhere(&std::env::temp_dir()));
        assert!(ELSEWHERE.is_sorted());
    }
}
