// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a bundle's files need of the system underneath, which is not the
//! same on every computer `dukovo` runs on: what may be run, making a file
//! without following a link, and reading at a place in a file.
//!
//! On Unix, Dukovo included, a file's mode says whether it runs. Windows
//! has no such mode, so there a program is one by what it holds, which is
//! also how an archive is packed so that each computer packs the same bytes
//! ([`runs_by_content`]).

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

/// Whether the file at `path` holds a program: an ELF file, or a script
/// that names what runs it.
///
/// # Errors
///
/// If the file cannot be read.
pub fn runs_by_content(path: &Path) -> io::Result<bool> {
    let mut head = Vec::with_capacity(4);
    File::open(path)?.take(4).read_to_end(&mut head)?;
    Ok(head == *b"\x7fELF" || head.starts_with(b"#!"))
}

/// Whether the file `meta` describes, at `path`, may be run.
#[cfg(unix)]
pub(crate) fn runs(meta: &fs::Metadata, _path: &Path) -> io::Result<bool> {
    use std::os::unix::fs::PermissionsExt;
    Ok(meta.permissions().mode() & 0o111 != 0)
}

/// Whether the file at `path` may be run.
#[cfg(not(unix))]
pub(crate) fn runs(_meta: &fs::Metadata, path: &Path) -> io::Result<bool> {
    runs_by_content(path)
}

/// Whether the file has a set-user-ID or set-group-ID bit.
pub(crate) fn has_set_id(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        meta.mode() & 0o6000 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        false
    }
}

/// Makes the file at `path`, which must not be there, for writing. A link
/// there is never followed, whether or not it leads anywhere. On Dukovo the
/// unpacker reaches its folder by capability alone.
#[cfg(all(unix, any(test, not(target_os = "radix"))))]
pub(crate) fn create_new(path: &Path, executable: bool) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(if executable { 0o755 } else { 0o644 })
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

/// Makes the file at `path`, which must not be there, for writing. A link
/// there is never followed: Windows opens the link itself with
/// `FILE_FLAG_OPEN_REPARSE_POINT`, and a new file may not replace it.
#[cfg(windows)]
pub(crate) fn create_new(path: &Path, _executable: bool) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// Checks that `path`, a file or folder to be made below `root`, stays
/// there: every folder on the way is a folder and not a link to one, and no
/// part means something else to Windows.
#[cfg(any(windows, test))]
pub(crate) fn check_below(root: &Path, path: &str) -> Result<(), String> {
    let mut folder = root.to_path_buf();
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        if !is_plain_on_windows(part) {
            return Err(format!(
                "{path}: `{}` is no name of a file on Windows",
                part.escape_debug()
            ));
        }
        if parts.peek().is_some() {
            folder.push(part);
            let meta = fs::symlink_metadata(&folder).map_err(|e| format!("{path}: {e}"))?;
            if !meta.is_dir() {
                return Err(format!("{path}: {} is a link, not a folder", folder.display()));
            }
        }
    }
    Ok(())
}

/// Whether Windows reads `part` as the name of a file and nothing else: no
/// drive or stream (`:`), no trailing dot or space, which it drops, and no
/// device such as `NUL` or `COM1`, with or without an extension; Windows
/// takes a raised 1, 2 or 3 for the digit.
#[cfg(any(windows, test))]
fn is_plain_on_windows(part: &str) -> bool {
    const DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
    let stem = part.split('.').next().unwrap_or(part).trim_end_matches(' ').to_ascii_uppercase();
    let numbered = |prefix: &str| {
        let digit = |c: char| c.is_ascii_digit() || matches!(c, '¹' | '²' | '³');
        stem.strip_prefix(prefix).is_some_and(|n| n.chars().count() == 1 && n.chars().all(digit))
    };
    !part.contains([':', '<', '>', '"', '|', '?', '*'])
        && !part.ends_with(['.', ' '])
        && !DEVICES.contains(&stem.as_str())
        && !numbered("COM")
        && !numbered("LPT")
}

/// Reads into `buf` from `offset` of `file`, as many bytes as are there.
#[cfg(unix)]
pub(crate) fn read_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buf, offset)
}

/// Reads into `buf` from `offset` of `file`, as many bytes as are there.
/// Windows moves the file's cursor as it does, which no reader here uses.
#[cfg(windows)]
pub(crate) fn read_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, buf, offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_windows_reads_as_something_else_is_refused() {
        for name in ["a", "a.txt", "CONsole", "com10", "lib.so.1", ".hidden"] {
            assert!(is_plain_on_windows(name), "{name}");
        }
        for name in [
            "C:x",
            "a:stream",
            "a.",
            "a ",
            "nul",
            "NUL.txt",
            "com1",
            "Lpt9.dat",
            "a?b",
            "COM¹",
            "lpt³.txt",
            "conin$",
        ] {
            assert!(!is_plain_on_windows(name), "{name}");
        }
    }

    #[test]
    fn a_path_through_a_link_leaves_the_folder_and_is_refused() {
        let root = std::env::temp_dir().join(format!("dkv-below-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("in")).unwrap();
        check_below(&root, "in/file").unwrap();
        assert!(check_below(&root, "out/file").is_err(), "a folder that is not there");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(std::env::temp_dir(), root.join("out")).unwrap();
            assert!(check_below(&root, "out/file").unwrap_err().contains("is a link"));
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_program_is_known_by_what_it_holds() {
        let dir = std::env::temp_dir().join(format!("dkv-content-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        for (name, bytes, runs) in [
            ("elf", &b"\x7fELF\x02"[..], true),
            ("script", b"#!/bin/sh\n", true),
            ("text", b"hello", false),
            ("empty", b"", false),
        ] {
            fs::write(dir.join(name), bytes).unwrap();
            assert_eq!(runs_by_content(&dir.join(name)).unwrap(), runs, "{name}");
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
