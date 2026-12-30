// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is attached where: which drive a folder is on, and whether that is
//! another computer, which is not asked anything without need.
//!
//! The list ([`file_work::mounts`]) is read without a word to any drive.

use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use file_work::is_in;
use sysapi::mounts::Mount;

use crate::places::VOLUMES;

/// The filesystems that are served by another computer, or by a program
/// that may be asking one.
const FAR: [&str; 7] = ["fuse", "nfs", "nfs4", "smb", "smb3", "cifs", "9p"];

/// The filesystems of drives, by their names on Radix and on Linux.
const ON_DRIVES: [&str; 11] =
    ["btrfs", "ext2", "ext3", "ext4", "fat", "vfat", "exfat", "ntfs", "ntfs3", "udf", "iso9660"];

/// The filesystems that find a file by the name alone that its folder lists.
/// Others find it whatever the capitals are, or by a short name that it has
/// beside its own; ext4 does so in the folders that ask for it.
const ONE_NAME: [&str; 2] = ["btrfs", "tmpfs"];

/// What is attached, as it was at one moment.
#[derive(Clone, Debug, Default)]
pub struct Mounts(Vec<Mount>);

impl Mounts {
    /// What is attached now.
    #[must_use]
    pub fn now() -> Mounts {
        Mounts(file_work::mounts::mounts())
    }

    /// Where the drive is attached that `path` is on, as its name says.
    pub(crate) fn top<'a>(&'a self, path: &str) -> &'a str {
        self.of(path).and_then(path_of).unwrap_or("/")
    }

    /// Whether `path` is on another computer.
    #[must_use]
    pub fn is_far(&self, path: &str) -> bool {
        self.of(path).is_some_and(is_far)
    }

    /// Whether what is in the folder at `path` is surely found by the names
    /// alone that the folder lists.
    #[must_use]
    pub fn has_one_name(&self, path: &str) -> bool {
        self.of(path).is_some_and(|mount| ONE_NAME.contains(&mount.kind.as_str()))
    }

    /// The names in `folder` at which something of another computer is
    /// attached, so that a look at them asks that one.
    pub(crate) fn far_in(&self, folder: &str) -> HashSet<String> {
        let tops = self.0.iter().filter_map(path_of).filter_map(file_work::split);
        let here = tops.filter(|(above, _)| *above == folder);
        here.filter(|(above, name)| self.is_far(&file_work::join(above, name)))
            .map(|(_, name)| name.to_owned())
            .collect()
    }

    /// The folders in `folder`, however deep, that are no part of what it
    /// holds: drives that were plugged in, other computers, and what the
    /// kernel serves. The parts that the main disk is made of are.
    pub(crate) fn apart_in(&self, folder: &str) -> HashSet<String> {
        let tops = self.0.iter().filter_map(|mount| Some((path_of(mount)?, mount)));
        let inside = tops.filter(|(top, _)| *top != folder && is_in(top, folder));
        let apart = inside.filter(|(top, mount)| {
            is_in(top, VOLUMES) || !ON_DRIVES.contains(&mount.kind.as_str())
        });
        apart.map(|(top, _)| top.to_owned()).collect()
    }

    /// The one with the longest path that `path` is in; of two at one place
    /// the later, which covers the other.
    fn of(&self, path: &str) -> Option<&Mount> {
        let holds = |mount: &&Mount| path_of(mount).is_some_and(|top| is_in(path, top));
        self.0.iter().filter(holds).max_by_key(|mount| mount.path.len())
    }
}

fn path_of(mount: &Mount) -> Option<&str> {
    mount.path.to_str()
}

fn is_far(mount: &Mount) -> bool {
    // Linux names a served filesystem `fuse.sshfs`.
    let kind = mount.kind.split('.').next().unwrap_or_default();
    FAR.contains(&kind)
}

/// Whether something is attached at `path`: it is on another filesystem than
/// the folder it is in.
pub(crate) fn is_attached_at(path: &Path) -> bool {
    let device = |path: &Path| std::fs::metadata(path).map(|status| status.dev());
    let Some(folder) = path.parent() else { return false };
    matches!((device(path), device(folder)), (Ok(a), Ok(b)) if a != b)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use sysapi::mounts::parse_mounts;

    use super::Mounts;

    fn mounts() -> Mounts {
        Mounts(parse_mounts(
            b"sda2 / btrfs rw\n\
              sdb1 /volumes/STICK fat rw owner=1000\n\
              nas:/home /network/nas nfs rw\n\
              sshfs /network/nas/beneath fuse.sshfs rw\n\
              sda3 /network/nas/local ext4 rw\n",
        ))
    }

    #[test]
    fn what_is_served_to_the_person_alone_is_far() {
        let mounts = Mounts::now();
        for path in ["/network/nas/media/Films", "/phones/Pixel 9/DCIM"] {
            assert!(mounts.is_far(path), "{path}");
        }
        assert_eq!(mounts.top("/network/nas/media"), "/network");
        assert!(["network", "phones"].iter().all(|name| mounts.far_in("/").contains(*name)));
        let apart = mounts.apart_in("/");
        assert!(["/network", "/phones"].iter().all(|path| apart.contains(*path)));
    }

    #[test]
    fn a_path_is_on_the_drive_with_the_longest_path_it_is_in() {
        let mounts = mounts();
        assert_eq!(mounts.top("/users/dana"), "/");
        assert_eq!(mounts.top("/volumes/STICK"), "/volumes/STICK");
        assert_eq!(mounts.top("/volumes/STICK/a/b"), "/volumes/STICK");
        assert_eq!(mounts.top("/volumes/STICKY"), "/");
        assert_eq!(Mounts::default().top("/users"), "/");
    }

    #[test]
    fn a_file_has_one_name_where_that_is_known() {
        let mounts = mounts();
        assert!(mounts.has_one_name("/") && mounts.has_one_name("/users/dana"));
        for path in ["/volumes/STICK", "/volumes/STICK/a", "/network/nas/local"] {
            assert!(!mounts.has_one_name(path), "{path}");
        }
        assert!(!Mounts::default().has_one_name("/"));
    }

    #[test]
    fn other_computers_are_told_from_drives() {
        let mounts = mounts();
        assert!(!mounts.is_far("/users/dana"));
        assert!(!mounts.is_far("/volumes/STICK/a"));
        assert!(mounts.is_far("/network/nas/a"));
        assert!(mounts.is_far("/network/nas/beneath/a"));
        assert!(!mounts.is_far("/network/nas/local/a"));
        assert_eq!(mounts.far_in("/network"), HashSet::from(["nas".to_owned()]));
        assert_eq!(mounts.far_in("/network/nas"), HashSet::from(["beneath".to_owned()]));
        assert_eq!(mounts.far_in("/"), HashSet::new());
    }

    #[test]
    fn what_a_folder_holds_ends_at_other_drives_but_not_at_parts_of_the_main_disk() {
        let mounts = Mounts(parse_mounts(
            b"none / tmpfs rw\n\
              sda5 /users btrfs rw\n\
              none /users/dana/view fuse rw\n\
              none /processes proc rw\n\
              sda5 /volumes/dukovo btrfs rw\n",
        ));
        let apart = |folder| {
            let mut apart: Vec<String> = mounts.apart_in(folder).into_iter().collect();
            apart.sort();
            apart
        };
        assert_eq!(apart("/"), ["/processes", "/users/dana/view", "/volumes/dukovo"]);
        assert_eq!(apart("/users/dana"), ["/users/dana/view"]);
        assert_eq!(apart("/processes"), [""; 0]);
    }
}
