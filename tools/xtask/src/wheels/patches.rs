// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The patches Dukovo applies to a wheel's sdist, as one file the catalog
//! publishes beside the sdist (ADR 0934): for a package under a license of
//! the GPL's family, the sdist alone is not the Corresponding Source of the
//! wheel built from it.
//!
//! The file is a POSIX ustar archive, `<sdist stem>.dukovo-patches.tar`,
//! made so that the same patches always give the same bytes: the patches in
//! the order `ob wheels` applies them (those of `patches/` by name, then
//! those of `patches/<version>/` by name, named with that folder), each
//! mode 0644, owner and group 0 with no names, modified at 0. Each is
//! applied to the unpacked sdist with `patch -p1`.

use std::path::{Path, PathBuf};

use crate::{Context, Error, Result};

/// What a patches file's name ends with, after the sdist's stem.
pub const SUFFIX: &str = dkv::wheels::PATCHES_SUFFIX;

/// The name of the patches file of the sdist `sdist` (its last path part):
/// the name without its archive extension, and [`SUFFIX`].
pub fn file_name(sdist: &str) -> String {
    let name = sdist.rsplit('/').next().unwrap_or_default();
    let stem = [".tar.gz", ".tar.bz2", ".tar.xz", ".tgz", ".zip"]
        .iter()
        .find_map(|extension| name.strip_suffix(extension))
        .unwrap_or(name);
    format!("{stem}{SUFFIX}")
}

/// The archive of `files`, patches under `base`, named by their paths
/// beneath it, in the order given.
pub fn archive(base: &Path, files: &[PathBuf]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    for file in files {
        let name = file
            .strip_prefix(base)
            .map_err(|_| Error::new(format!("{} is not under {}", file.display(), base.display())))?
            .to_str()
            .ok_or_else(|| Error::new(format!("{} is not UTF-8", file.display())))?;
        let data = std::fs::read(file).context(|| format!("reading {}", file.display()))?;
        out.extend(header(name, data.len() as u64)?);
        out.extend(&data);
        out.resize(out.len().next_multiple_of(512), 0);
    }
    out.resize(out.len() + 1024, 0);
    Ok(out)
}

/// The 512 bytes before a member of `size` bytes.
fn header(name: &str, size: u64) -> Result<[u8; 512]> {
    if name.is_empty() || name.len() > 100 || !name.is_ascii() || name.contains('\0') {
        return Err(Error::new(format!(
            "{name:?} is not a name a patches file holds: ASCII, of at most 100 bytes"
        )));
    }
    let mut block = [0u8; 512];
    block[..name.len()].copy_from_slice(name.as_bytes());
    let mut put = |at: usize, width: usize, value: u64| {
        let text = format!("{value:0>w$o}\0", w = width - 1);
        block[at..at + width].copy_from_slice(text.as_bytes());
    };
    put(100, 8, 0o644);
    put(108, 8, 0);
    put(116, 8, 0);
    put(124, 12, size);
    put(136, 12, 0);
    block[148..156].fill(b' ');
    block[156] = b'0';
    block[257..263].copy_from_slice(b"ustar\0");
    block[263..265].copy_from_slice(b"00");
    let sum: u64 = block.iter().map(|&b| u64::from(b)).sum();
    let text = format!("{sum:06o}\0 ");
    block[148..156].copy_from_slice(text.as_bytes());
    Ok(block)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xtask-patches-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("3.2.1")).unwrap();
        dir
    }

    #[test]
    fn the_name_is_the_sdists_stem_and_the_suffix() {
        assert_eq!(
            file_name("https://files.pythonhosted.org/p/psycopg_c-3.2.1.tar.gz"),
            "psycopg_c-3.2.1.dukovo-patches.tar"
        );
        assert_eq!(file_name("a-1.zip"), "a-1.dukovo-patches.tar");
        assert_eq!(file_name("a-1"), "a-1.dukovo-patches.tar");
    }

    #[test]
    fn the_same_patches_are_the_same_bytes_whenever_and_wherever_they_are_made() {
        let one = folder("one");
        let two = folder("two");
        for dir in [&one, &two] {
            std::fs::write(dir.join("0001-a.patch"), "--- a\n+++ b\n").unwrap();
            std::fs::write(dir.join("3.2.1/0001-b.patch"), "x".repeat(600)).unwrap();
        }
        let list = |dir: &Path| vec![dir.join("0001-a.patch"), dir.join("3.2.1/0001-b.patch")];
        let first = archive(&one, &list(&one)).unwrap();
        // Later, with the files touched and owned by others.
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(two.join("0001-a.patch"), "--- a\n+++ b\n").unwrap();
        assert_eq!(first, archive(&two, &list(&two)).unwrap());
        // Blocks of 512 bytes: two headers, one block and two for the
        // data, and the two that end it.
        assert_eq!(first.len(), 512 * (1 + 1 + 1 + 2 + 2));
        // The order is the one given, with the folder in the name, and no
        // time, owner or group is in it.
        assert_eq!(&first[..13], b"0001-a.patch\0");
        assert_eq!(&first[1024..1024 + 18], b"3.2.1/0001-b.patch");
        assert_eq!(&first[136..148], b"00000000000\0");
        assert_eq!(&first[108..124], b"0000000\0\x30\x30\x30\x30\x30\x30\x30\0");
        // Another patch, another order or another name is other bytes.
        let swapped = vec![one.join("3.2.1/0001-b.patch"), one.join("0001-a.patch")];
        assert_ne!(first, archive(&one, &swapped).unwrap());
        for dir in [one, two] {
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn tar_reads_what_is_written() {
        let dir = folder("read");
        std::fs::write(dir.join("0001-a.patch"), "--- a\n+++ b\n").unwrap();
        std::fs::write(dir.join("3.2.1/0002-b.patch"), "second\n").unwrap();
        let bytes =
            archive(&dir, &[dir.join("0001-a.patch"), dir.join("3.2.1/0002-b.patch")]).unwrap();
        let file = dir.join("out.tar");
        std::fs::write(&file, bytes).unwrap();
        // GNU's `tar -tv` and Dukovo's print the same in other words, and
        // times in the local zone; the archive says 1970 in UTC.
        let listed = std::process::Command::new("tar")
            .arg("-tvf")
            .arg(&file)
            .env("TZ", "UTC")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&listed.stdout);
        assert!(listed.status.success(), "{text}{}", String::from_utf8_lossy(&listed.stderr));
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        let words: Vec<&str> = lines[0].split([' ', '/', '-']).filter(|w| !w.is_empty()).collect();
        assert!(lines[0].starts_with("-rw-r--r-- "), "{text}");
        for word in ["0", "12", "1970"] {
            assert!(words.contains(&word), "no {word}: {text}");
        }
        assert!(lines[0].ends_with(" 0001-a.patch"), "{text}");
        assert!(lines[1].ends_with(" 3.2.1/0002-b.patch"), "{text}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_name_no_archive_holds_is_refused() {
        let dir = folder("long");
        let long = dir.join(format!("{}.patch", "a".repeat(100)));
        std::fs::write(&long, "x").unwrap();
        assert!(archive(&dir, &[long]).is_err());
        assert!(archive(&dir, &[PathBuf::from("/elsewhere/a.patch")]).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
