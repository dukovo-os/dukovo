// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Unpacking a package: a tar file compressed with zstd, which came from
//! outside. It holds files and folders and no links; no name leads out of
//! the folder it is unpacked into; and it is no larger than the index said.

use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use app_build::{Context, Error, Result};
use ruzstd::decoding::StreamingDecoder;

/// The most files and folders of a package: the largest, DukUI's and Rust's
/// libraries, has some tens of thousands.
const ENTRIES_MAX: u64 = 200_000;

/// The longest a name in a package, and the deepest its folders go: within
/// what every system takes.
const NAME_MAX: usize = 512;
const DEPTH_MAX: usize = 32;

/// What a tar file takes besides its files' bytes, for each entry: a header,
/// the padding and a long name.
const TAR_OVERHEAD: u64 = 2048;

/// Unpacks `archive` into `into`, which is not there yet. The files may
/// take `unpacked` bytes together.
///
/// # Errors
///
/// If the archive breaks a rule, or the folder cannot be written. What was
/// written stays, for the caller to take away.
pub(crate) fn unpack(archive: &Path, into: &Path, unpacked: u64) -> Result<()> {
    let bad = |why: &str| {
        Error::new(format!("{}: {why}", archive.display()))
            .hint("The package is broken. Nothing of it is used.")
    };
    let file = File::open(archive).context(|| format!("reading {}", archive.display()))?;
    let decoder = StreamingDecoder::new(BufReader::new(file))
        .map_err(|why| bad(&format!("not compressed with zstd ({why})")))?;
    let limit = unpacked.saturating_add(ENTRIES_MAX * TAR_OVERHEAD);
    let mut tar = tar::Archive::new(decoder.take(limit));
    fs::create_dir(into).context(|| format!("making {}", into.display()))?;
    let (mut entries, mut bytes) = (0_u64, 0_u64);
    let read = || format!("reading {}", archive.display());
    for entry in tar.entries().context(read)? {
        let mut entry = entry.context(read)?;
        entries += 1;
        if entries > ENTRIES_MAX {
            return Err(bad("it has too many files"));
        }
        let kind = entry.header().entry_type();
        let name = entry.path_bytes();
        let name = std::str::from_utf8(&name).map_err(|_| bad("a name is not text"))?;
        let name = name.strip_suffix('/').unwrap_or(name);
        let path = inside(into, name)
            .ok_or_else(|| bad(&format!("`{}` is no name for a file in it", printable(name))))?;
        let writing = || format!("writing {}", path.display());
        match kind {
            tar::EntryType::Directory => fs::create_dir_all(&path).context(writing)?,
            tar::EntryType::Regular => {
                bytes = bytes.saturating_add(entry.size());
                if bytes > unpacked {
                    return Err(bad("it is larger than the index says"));
                }
                if let Some(folder) = path.parent() {
                    fs::create_dir_all(folder).context(writing)?;
                }
                let runs = entry.header().mode().is_ok_and(|mode| mode & 0o111 != 0);
                // A name that is there already is an error, and never a
                // second write to a file.
                let mut file =
                    OpenOptions::new().write(true).create_new(true).open(&path).context(writing)?;
                let written = std::io::copy(&mut entry, &mut file).context(writing)?;
                if written != entry.size() {
                    return Err(bad("it ends in the middle of a file"));
                }
                set_mode(&file, runs).context(writing)?;
            }
            _ => return Err(bad(&format!("`{}` is a link or a device", printable(name)))),
        }
    }
    Ok(())
}

/// `name`, of parts with `/` between them, below `folder`, if each part is a
/// plain file's name on every system.
fn inside(folder: &Path, name: &str) -> Option<PathBuf> {
    if name.len() > NAME_MAX || name.split('/').count() > DEPTH_MAX {
        return None;
    }
    let mut path = folder.to_path_buf();
    for part in name.split('/') {
        // `\` and `:` separate and name drives and streams on Windows,
        // which also drops a dot or a space at an end.
        let plain = !part.is_empty()
            && part != "."
            && part != ".."
            && !part.ends_with(['.', ' '])
            && !part.chars().any(|c| c.is_control() || c == '\\' || c == ':');
        if !plain || (cfg!(windows) && is_device(part)) {
            return None;
        }
        path.push(part);
    }
    Some(path)
}

/// Whether Windows takes `name` for a device, whatever follows its first
/// dot.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().to_ascii_uppercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
    };
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT")
}

/// `name` as a message may show it: short, and without control characters.
fn printable(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(80).collect()
}

#[cfg(unix)]
fn set_mode(file: &File, runs: bool) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    file.set_permissions(fs::Permissions::from_mode(if runs { 0o755 } else { 0o644 }))
}

#[cfg(not(unix))]
fn set_mode(_: &File, _: bool) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A package of entries as written by hand: each a name, a type and its
    /// bytes, with names a writer of packages would refuse.
    fn archive(folder: &Path, entries: &[(&str, tar::EntryType, &[u8])]) -> PathBuf {
        let mut builder = tar::Builder::new(Vec::new());
        for (name, kind, data) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(*kind);
            header.set_mode(0o755);
            header.set_size(data.len() as u64);
            // Set in the header itself, past the writer's own checks.
            header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_cksum();
            builder.append(&header, *data).unwrap();
        }
        let tar = builder.into_inner().unwrap();
        let path = folder.join("p.tar.zst");
        let level = ruzstd::encoding::CompressionLevel::Fastest;
        fs::write(&path, ruzstd::encoding::compress_to_vec(tar.as_slice(), level)).unwrap();
        path
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dukovo-unpack-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn files_and_folders_come_out_and_a_program_can_run() {
        let dir = scratch("good");
        let entries: [(&str, tar::EntryType, &[u8]); 2] = [
            ("lib/", tar::EntryType::Directory, b""),
            ("bin/tool", tar::EntryType::Regular, b"#!/bin/sh"),
        ];
        unpack(&archive(&dir, &entries), &dir.join("out"), 9).unwrap();
        assert!(dir.join("out/lib").is_dir());
        assert_eq!(fs::read(dir.join("out/bin/tool")).unwrap(), b"#!/bin/sh");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(dir.join("out/bin/tool")).unwrap().permissions().mode();
            assert_eq!(mode & 0o111, 0o111);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn no_name_leads_out_of_the_folder_and_no_link_is_made() {
        use tar::EntryType::{Link, Regular, Symlink};
        let dir = scratch("out");
        for name in ["../x", "a/../../x", "/x", "a//x", ".", "a\\..\\x", "C:x", "x.", "a/\u{1}"] {
            let why =
                unpack(&archive(&dir, &[(name, Regular, b"x")]), &dir.join("out"), 1).unwrap_err();
            assert!(why.message.contains("no name"), "{name:?}: {why}");
            fs::remove_dir_all(dir.join("out")).unwrap();
        }
        for kind in [Symlink, Link, tar::EntryType::Fifo] {
            let why = unpack(&archive(&dir, &[("a", kind, b"")]), &dir.join("out"), 1).unwrap_err();
            assert!(why.message.contains("link or a device"), "{why}");
            fs::remove_dir_all(dir.join("out")).unwrap();
        }
        assert!(!dir.join("x").exists() && !dir.parent().unwrap().join("x").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_package_larger_than_the_index_says_or_that_writes_twice_is_refused() {
        use tar::EntryType::Regular;
        let dir = scratch("large");
        let two = archive(&dir, &[("a", Regular, b"123"), ("b", Regular, b"456")]);
        let why = unpack(&two, &dir.join("out"), 5).unwrap_err();
        assert!(why.message.contains("larger"), "{why}");
        fs::remove_dir_all(dir.join("out")).unwrap();
        let twice = archive(&dir, &[("a", Regular, b"1"), ("a", Regular, b"2")]);
        assert!(unpack(&twice, &dir.join("out"), 9).is_err());
        assert_eq!(fs::read(dir.join("out/a")).unwrap(), b"1");
        fs::remove_dir_all(dir).unwrap();
    }
}
