// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A wheel as a zip archive (PEP 427), written the same on every run: the
//! one writer that `ob wheels` (ADR 0915) and the `python` boot test's
//! probe wheels (ADR 0913) share, with `RECORD`'s lines and hashes.

use sha2::{Digest, Sha256};

use crate::image::crc32;

/// A file of a wheel: its path, contents and Unix mode.
pub struct Member {
    pub path: String,
    pub bytes: Vec<u8>,
    pub mode: u32,
}

/// `sha256=` and the digest of `bytes` as a wheel's `RECORD` writes it:
/// URL-safe base64 with no padding.
pub fn record_hash(bytes: &[u8]) -> String {
    let digest = dkv::base64::encode(&Sha256::digest(bytes));
    format!("sha256={}", digest.replace('+', "-").replace('/', "_").trim_end_matches('='))
}

/// The text of the `RECORD` of a wheel whose `.dist-info` folder is `info`
/// and whose other files are `members`: one line each, in their order, and
/// the line of `RECORD` itself last, which has no hash.
pub fn record(info: &str, members: &[Member]) -> String {
    let mut record = String::new();
    for member in members {
        record.push_str(&format!(
            "{},{},{}\n",
            csv_field(&member.path),
            record_hash(&member.bytes),
            member.bytes.len()
        ));
    }
    record.push_str(&format!("{info}/RECORD,,\n"));
    record
}

/// A path as a CSV field: quoted when it holds a comma or a quote.
fn csv_field(path: &str) -> String {
    if path.contains([',', '"', '\n']) {
        format!("\"{}\"", path.replace('"', "\"\""))
    } else {
        path.to_string()
    }
}

/// A zip archive of `members`, each stored as it is: the archive's bytes
/// are the same on every run, with the date the format starts at, so that
/// a wheel is the same file whoever builds it.
///
/// # Errors
///
/// If a file, a name or the archive is too big for a zip without zip64's
/// fields, which no wheel of Dukovo needs.
pub fn zip(members: &[Member]) -> Result<Vec<u8>, String> {
    // 1980-01-01, midnight: what MS-DOS dates start from.
    const DATE: u16 = 0x0021;
    // Unix's, which carries the file's mode, and version 2.0 of the format.
    const MADE_BY: u16 = 0x0314;
    const NEEDED: u16 = 20;
    // The general purpose flag that says the names are UTF-8, as a wheel's
    // are (bit 11).
    const UTF8: u16 = 1 << 11;
    let too_big = || "a wheel's file is over 4 GiB".to_string();
    let mut out = Vec::new();
    let mut central = Vec::new();
    for member in members {
        let size = u32::try_from(member.bytes.len()).map_err(|_| too_big())?;
        let name = u16::try_from(member.path.len()).map_err(|_| too_big())?;
        let offset = u32::try_from(out.len()).map_err(|_| too_big())?;
        let crc = crc32(&member.bytes);
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&NEEDED.to_le_bytes());
        // Names in UTF-8, stored, midnight, the date.
        out.extend_from_slice(&UTF8.to_le_bytes());
        out.extend_from_slice(&[0; 2 + 2]);
        out.extend_from_slice(&DATE.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&name.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(member.path.as_bytes());
        out.extend_from_slice(&member.bytes);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&MADE_BY.to_le_bytes());
        central.extend_from_slice(&NEEDED.to_le_bytes());
        central.extend_from_slice(&UTF8.to_le_bytes());
        central.extend_from_slice(&[0; 2 + 2]);
        central.extend_from_slice(&DATE.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&name.to_le_bytes());
        // No extra field, no comment, the first disk, no internal
        // attributes.
        central.extend_from_slice(&[0; 2 + 2 + 2 + 2]);
        central.extend_from_slice(&((0o10_0000 | member.mode) << 16).to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(member.path.as_bytes());
    }
    let entries = u16::try_from(members.len()).map_err(|_| too_big())?;
    let at = u32::try_from(out.len()).map_err(|_| too_big())?;
    let length = u32::try_from(central.len()).map_err(|_| too_big())?;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 2 + 2]);
    out.extend_from_slice(&entries.to_le_bytes());
    out.extend_from_slice(&entries.to_le_bytes());
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&at.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

/// The files of a wheel the zip archive `bytes` holds, whatever way the
/// archive stores them (the build backends deflate): each path, bytes and
/// whether it may be run. Folders are left out.
///
/// # Errors
///
/// If it is not a zip archive `dkv`'s reader takes, or a file is damaged.
pub fn read(bytes: &[u8]) -> Result<Vec<Member>, String> {
    let archive = dkv::zip::Archive::read(bytes)?;
    let mut members = Vec::new();
    for entry in archive.entries.iter().filter(|entry| !entry.folder) {
        let mut contents = Vec::new();
        archive.unpack(entry, &mut |chunk| {
            contents.extend_from_slice(chunk);
            Ok(())
        })?;
        let mode = if entry.executable { 0o755 } else { 0o644 };
        members.push(Member { path: entry.path.clone(), bytes: contents, mode });
    }
    Ok(members)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// What a zip archive of stored files holds, read back as the format
    /// says: each file's name, mode and bytes, with its CRC checked.
    pub fn read_stored(zip: &[u8]) -> Vec<(String, u32, Vec<u8>)> {
        let le16 = |at: usize| usize::from(u16::from_le_bytes([zip[at], zip[at + 1]]));
        let le32 = |at: usize| u32::from_le_bytes([zip[at], zip[at + 1], zip[at + 2], zip[at + 3]]);
        let end = zip.len() - 22;
        assert_eq!(le32(end), 0x0605_4b50, "the end of the central directory");
        let entries = le16(end + 10);
        assert_eq!(le16(end + 8), entries);
        assert_eq!(end, le32(end + 16) as usize + le32(end + 12) as usize);
        let mut at = le32(end + 16) as usize;
        let mut files = Vec::new();
        for _ in 0..entries {
            assert_eq!(le32(at), 0x0201_4b50);
            let (method, crc, size) = (le16(at + 10), le32(at + 16), le32(at + 24) as usize);
            assert_eq!((method, le32(at + 20) as usize), (0, size), "stored");
            assert_eq!(le16(at + 8), 1 << 11, "the names are UTF-8");
            let name = String::from_utf8(zip[at + 46..at + 46 + le16(at + 28)].to_vec()).unwrap();
            let mode = le32(at + 38) >> 16;
            let local = le32(at + 42) as usize;
            assert_eq!(le32(local), 0x0403_4b50);
            assert_eq!(le16(local + 6), 1 << 11, "the local header says the name is UTF-8");
            assert_eq!(le16(local + 26), name.len());
            assert_eq!(&zip[local + 30..local + 30 + name.len()], name.as_bytes());
            let from = local + 30 + name.len() + le16(local + 28);
            let bytes = zip[from..from + size].to_vec();
            assert_eq!(crc32(&bytes), crc, "the CRC of {name}");
            assert_eq!(le32(local + 14), crc, "the local header's CRC of {name}");
            at += 46 + name.len() + le16(at + 30) + le16(at + 32);
            files.push((name, mode, bytes));
        }
        assert_eq!(at, end, "the central directory ends where the end record starts");
        files
    }

    fn members() -> Vec<Member> {
        vec![
            Member { path: "m/_x.so".into(), bytes: vec![0x7f, b'E', b'L', b'F'], mode: 0o755 },
            Member { path: "m/__init__.py".into(), bytes: b"# x\n".to_vec(), mode: 0o644 },
        ]
    }

    #[test]
    fn a_hash_is_urlsafe_and_unpadded() {
        // RECORD's form, as pip reads it: SHA-256 of "abc" is ba7816bf....
        assert_eq!(record_hash(b"abc"), "sha256=ungWv48Bz-pBQUDeXa4iI7ADYaOWF3qctBD_YfIAFa0");
        for bytes in [&b""[..], b"a", b"ab", b"a longer text with / and + in its digest 7"] {
            let hash = record_hash(bytes);
            let digest = hash.strip_prefix("sha256=").unwrap();
            assert_eq!(digest.len(), 43, "{hash}");
            assert!(!digest.contains(['+', '/', '=']), "{hash}");
        }
    }

    #[test]
    fn the_archive_is_the_same_bytes_every_time_and_reads_back() {
        let first = zip(&members()).unwrap();
        assert_eq!(first, zip(&members()).unwrap());
        let files = read_stored(&first);
        assert_eq!(files[0], ("m/_x.so".to_string(), 0o10_0755, vec![0x7f, b'E', b'L', b'F']));
        assert_eq!(files[1].1, 0o10_0644);
        // dkv's reader, which reads what pip does, takes it too.
        let read_back = read(&first).unwrap();
        assert_eq!(read_back.len(), 2);
        assert_eq!(read_back[0].mode, 0o755);
        assert_eq!(read_back[1].bytes, b"# x\n");
    }

    #[test]
    fn the_record_lists_each_file_and_not_itself_by_hash() {
        let text = record("m-1.0.dist-info", &members());
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[1], format!("m/__init__.py,{},4", record_hash(b"# x\n")));
        assert_eq!(lines[2], "m-1.0.dist-info/RECORD,,");
        let odd = [Member { path: "a,b".into(), bytes: vec![], mode: 0o644 }];
        assert!(record("i", &odd).starts_with("\"a,b\","));
    }
}
