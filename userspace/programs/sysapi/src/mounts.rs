// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is mounted where, as `/processes/mounts` lists it, and how the
//! files of `/processes` write a name.

use std::ffi::OsString;
use std::io;
use std::os::unix::ffi::OsStringExt;

/// The [owner](Mount::owner) of a mount that is every user's, which is no
/// user's number.
pub const EVERYONE: u32 = u32::MAX;

/// The list of mounts, those that the reader's view has.
const MOUNTS: &str = "/processes/mounts";

/// A value with `/processes`' escapes undone: a backslash and three octal
/// digits stand for a byte (`\040` a space), as on Linux.
#[must_use]
pub fn unescape(value: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(value.len());
    let mut i = 0;
    while i < value.len() {
        let digits =
            value.get(i + 1..i + 4).filter(|d| d.iter().all(|b| (b'0'..=b'7').contains(b)));
        match digits {
            Some(d) if value[i] == b'\\' => {
                let n = d.iter().fold(0u32, |n, &b| n * 8 + u32::from(b - b'0'));
                out.push(n as u8);
                i += 4;
            }
            _ => {
                out.push(value[i]);
                i += 1;
            }
        }
    }
    out
}

/// A mount, as `/processes/mounts` lists it.
#[derive(Clone, Debug)]
pub struct Mount {
    /// What is mounted: a disk or partition by its name in `/devices`
    /// (`sda2`), or whatever else the kernel or a program serves.
    pub source: String,
    /// The folder it is mounted on.
    pub path: OsString,
    /// Its filesystem: `btrfs`.
    pub kind: String,
    /// Whether it can only be read.
    pub read_only: bool,
    /// The filesystem's label, if it has one.
    pub label: Option<String>,
    /// The number of the user it was mounted for, whose alone all on it is,
    /// or [`EVERYONE`] (ADR 1223).
    pub owner: Option<u32>,
    /// Whether its disk is gone and never saw changes it holds.
    pub unwritten: bool,
}

impl Mount {
    /// How it is mounted, as mount(8) and findmnt(8) show it: `rw` or
    /// `ro`, and the owner it was given.
    #[must_use]
    pub fn options(&self) -> String {
        let access = if self.read_only { "ro" } else { "rw" };
        match self.owner {
            Some(EVERYONE) => format!("{access},owner=everyone"),
            Some(owner) => format!("{access},owner={owner}"),
            None => access.into(),
        }
    }
}

/// The mounts.
///
/// # Errors
///
/// What reading the list fails with.
pub fn mounts() -> io::Result<Vec<Mount>> {
    Ok(parse_mounts(&std::fs::read(MOUNTS)?))
}

/// The mounts a `mounts` lists.
#[must_use]
pub fn parse_mounts(text: &[u8]) -> Vec<Mount> {
    let mut mounts = Vec::new();
    for line in text.split(|&b| b == b'\n').filter(|line| !line.is_empty()) {
        let parts: Vec<&[u8]> = line.split(|&b| b == b' ').collect();
        let [source, path, kind, access, rest @ ..] = parts.as_slice() else { continue };
        let named = |name: &[u8]| rest.iter().find_map(|field| field.strip_prefix(name));
        let (label, owner) = (named(b"label="), named(b"owner="));
        mounts.push(Mount {
            source: String::from_utf8_lossy(&unescape(source)).into_owned(),
            path: OsString::from_vec(unescape(path)),
            kind: String::from_utf8_lossy(kind).into_owned(),
            read_only: *access == b"ro",
            label: label.map(|label| String::from_utf8_lossy(&unescape(label)).into_owned()),
            owner: owner.and_then(|owner| match owner {
                b"everyone" => Some(EVERYONE),
                number => std::str::from_utf8(number).ok()?.parse().ok(),
            }),
            unwritten: rest.contains(&&b"unwritten"[..]),
        });
    }
    mounts
}

/// What the kernel puts after a partition's or a disk's name for the device
/// of what is encrypted on it, once it is unlocked (radix-block(2)).
pub const UNLOCKED: &str = "-unlocked";

/// The disk or partition that `name` is the unlocked device of: `sda3` for
/// `sda3-unlocked`; `None` for any other name. The kernel lists an unlocked
/// device beside the disks, with no `partition` file, but it is no disk.
#[must_use]
pub fn under(name: &str) -> Option<&str> {
    name.strip_suffix(UNLOCKED)
}

/// The disk a partition is on: `sda` for `sda1`, `nvme0n1` for
/// `nvme0n1p1`; also for what the kernel opened on one, `sda1-unlocked`.
#[must_use]
pub fn disk_of(name: &str) -> &str {
    let name = under(name).unwrap_or(name);
    let stem = name.trim_end_matches(|c: char| c.is_ascii_digit());
    match stem.strip_suffix('p') {
        Some(disk) if disk.ends_with(|c: char| c.is_ascii_digit()) => disk,
        _ => stem,
    }
}

#[cfg(test)]
mod tests {
    use super::{Mount, disk_of, parse_mounts, under, unescape};

    #[test]
    fn escapes_are_undone() {
        assert_eq!(unescape(b"a\\040b\\011c\\012\\134"), b"a b\tc\n\\");
        // Not an escape: left as it is.
        assert_eq!(unescape(b"\\9x\\04"), b"\\9x\\04");
    }

    #[test]
    fn what_is_unlocked_is_on_the_disk_it_was_locked_on() {
        for (name, disk) in [
            ("sda3-unlocked", "sda"),
            ("nvme0n1p3-unlocked", "nvme0n1"),
            ("sdb-unlocked", "sdb"),
            ("nvme0n1p3", "nvme0n1"),
        ] {
            assert_eq!(disk_of(name), disk);
        }
    }

    #[test]
    fn only_an_unlocked_device_is_under_another() {
        assert_eq!(under("sda3-unlocked"), Some("sda3"));
        assert_eq!(under("nvme0n1p3-unlocked"), Some("nvme0n1p3"));
        assert_eq!((under("sda3"), under("nvme0n1")), (None, None));
    }

    #[test]
    fn a_mount_says_its_label_and_its_owner() {
        let text = b"sda2 / btrfs rw\n\
            sdb1 /volumes/A\\040B fat rw label=A\\040owner=5 owner=1000\n\
            sdc1 /volumes/C ntfs ro owner=1001\n\
            sdd1 /volumes/D fat rw owner=everyone\n";
        let mounts = parse_mounts(text);
        let options: Vec<String> = mounts.iter().map(Mount::options).collect();
        assert_eq!(options, ["rw", "rw,owner=1000", "ro,owner=1001", "rw,owner=everyone"]);
        assert_eq!(mounts[1].path, "/volumes/A B");
        assert_eq!(mounts[1].label.as_deref(), Some("A owner=5"));
        assert_eq!((mounts[0].owner, mounts[2].label.as_deref()), (None, None));
    }
}
