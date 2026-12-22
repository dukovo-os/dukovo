// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The archive of a checkpoint file (ADR 1156), read entry by entry and
//! written anew for Podman.
//!
//! Someone else may have made the file, and two readers of one archive can
//! differ: over a name with `..`, an entry reached through a link, a pax
//! record, a JSON key given twice. So Podman never reads the file. It reads
//! what [`copy`] writes, which holds only the files and folders Podman puts
//! in a checkpoint, under their plain names, and the two dumps as they were
//! parsed here.

use std::ffi::OsString;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::os::unix::ffi::OsStrExt;

use serde_json::Value;

use crate::hull::image::compress;
use crate::hull::image::tar::{self, Archive, Header, Writer};

/// The container's configuration, Podman's `ContainerConfig`.
const CONFIG: &str = "config.dump";

/// The container's OCI specification.
const SPEC: &str = "spec.dump";

/// The other files Podman puts at the top of a checkpoint.
const FILES: [&str; 6] = [
    "ctr.log",
    "deleted.files",
    "devshm-checkpoint.tar",
    "network.status",
    "rootfs-diff.tar",
    "stats-dump",
];

/// The folders it puts there.
const FOLDERS: [&str; 3] = ["artifacts", "checkpoint", "volumes"];

/// The most bytes of a dump read: Podman writes a few tens of thousands.
const DUMP_MAX: u64 = 16 << 20;

/// The two dumps of a checkpoint.
#[derive(Debug)]
pub struct Dumps {
    pub config: Value,
    pub spec: Value,
}

/// Writes the checkpoint archive `input`, gzip, zstd or plain, anew and
/// uncompressed to `out`, every file and folder private to `own`, a user
/// and a group, and gives its dumps.
///
/// # Errors
///
/// What makes the archive unfit, or the failure to read or write it, as
/// words that follow "is not restored:".
pub fn copy(input: impl Read, out: impl Write, own: (u32, u32)) -> Result<Dumps, String> {
    let unreadable = |error: io::Error| format!("it cannot be read as a checkpoint: {error}");
    let mut input = BufReader::new(input);
    let how = compress::sniff(&mut input).map_err(unreadable)?;
    let mut archive = Archive::new(compress::reader(input, how).map_err(unreadable)?);
    let mut writer = Writer::new(BufWriter::new(out));
    let (mut config, mut spec) = (None, None);
    while let Some(read) = archive.next_header().map_err(unreadable)? {
        let Some(name) = plain_name(&read)? else { continue };
        let mut header = Header {
            name: OsString::from(&name),
            mode: if read.kind == tar::TYPE_DIR { 0o700 } else { 0o600 },
            uid: own.0,
            gid: own.1,
            ..read
        };
        let copying = |error: io::Error| format!("copying its {name}: {error}");
        let slot = match name.as_str() {
            CONFIG => &mut config,
            SPEC => &mut spec,
            _ => {
                writer.entry(&header, &mut |out| archive.copy_body(out)).map_err(copying)?;
                continue;
            }
        };
        if slot.is_some() {
            return Err(format!("it holds {name} twice"));
        }
        if header.size > DUMP_MAX {
            return Err(format!("its {name} is larger than {DUMP_MAX} bytes"));
        }
        let mut bytes = Vec::new();
        archive.copy_body(&mut bytes).map_err(unreadable)?;
        let value: Value = serde_json::from_slice(&bytes)
            .map_err(|error| format!("its {name} is not JSON: {error}"))?;
        // Podman reads these bytes, in which no key comes twice.
        let bytes = value.to_string();
        header.size = bytes.len() as u64;
        writer.entry(&header, &mut |out| out.write_all(bytes.as_bytes())).map_err(copying)?;
        *slot = Some(value);
    }
    writer.finish().map_err(|error| format!("copying it: {error}"))?;
    match (config, spec) {
        (Some(config), Some(spec)) => Ok(Dumps { config, spec }),
        _ => Err("it has no config.dump and spec.dump: it is no checkpoint file".into()),
    }
}

/// The name of `header`'s entry with no `./` before it and no `/` after
/// it, or `None` for the archive's top folder itself.
///
/// # Errors
///
/// An entry Podman puts in no checkpoint: another name, a name with an
/// empty, `.` or `..` part or a control character, a link or a device.
fn plain_name(header: &Header) -> Result<Option<String>, String> {
    let shown = header.name.display();
    let unknown = || format!("it holds {shown:?}, which is in no checkpoint of Podman's");
    let folder = header.kind == tar::TYPE_DIR;
    let file = matches!(header.kind, tar::TYPE_FILE | tar::TYPE_FILE_OLD);
    let name = std::str::from_utf8(header.name.as_bytes()).map_err(|_| unknown())?;
    let name = name.strip_prefix("./").unwrap_or(name);
    let name = if folder { name.strip_suffix('/').unwrap_or(name) } else { name };
    if folder && matches!(name, "" | ".") {
        return Ok(None);
    }
    let (top, beneath) = match name.split_once('/') {
        Some((top, beneath)) => (top, Some(beneath)),
        None => (name, None),
    };
    let known = match beneath {
        Some(beneath) => {
            // Go ends a name at a NUL, after which `..` would be a part.
            let plain =
                |part: &str| !matches!(part, "" | "." | "..") && !part.contains(char::is_control);
            FOLDERS.contains(&top) && beneath.split('/').all(plain) && (file || folder)
        }
        None if folder => FOLDERS.contains(&top),
        None => file && (FILES.contains(&top) || matches!(top, CONFIG | SPEC)),
    };
    if known { Ok(Some(name.to_string())) } else { Err(unknown()) }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const OWN: (u32, u32) = (1001, 1002);
    const GOOD_CONFIG: &[u8] = br#"{"name": "web"}"#;
    const GOOD_SPEC: &[u8] = br#"{"mounts": []}"#;

    /// An archive of `entries`, each a name, a type and bytes.
    fn archive(entries: &[(&str, u8, &[u8])]) -> Vec<u8> {
        let mut writer = Writer::new(Vec::new());
        for (name, kind, bytes) in entries {
            let header = Header {
                name: OsString::from(name),
                link: OsString::new(),
                kind: *kind,
                mode: 0o4777,
                uid: 0,
                gid: 0,
                major: 0,
                minor: 0,
                size: bytes.len() as u64,
                modified: Duration::ZERO,
                xattrs: Vec::new(),
            };
            writer.entry(&header, &mut |out| out.write_all(bytes)).unwrap();
        }
        writer.finish().unwrap()
    }

    /// The names and bytes of the entries of `archive`, each of which is
    /// private to [`OWN`].
    fn listed(archive: &[u8]) -> Vec<(String, Vec<u8>)> {
        let mut archive = Archive::new(archive);
        let mut entries = Vec::new();
        while let Some(header) = archive.next_header().unwrap() {
            assert_eq!((header.uid, header.gid), OWN);
            assert_eq!(header.mode, if header.kind == tar::TYPE_DIR { 0o700 } else { 0o600 });
            let mut bytes = Vec::new();
            archive.copy_body(&mut bytes).unwrap();
            entries.push((header.name.into_string().unwrap(), bytes));
        }
        entries
    }

    #[test]
    fn a_checkpoint_is_written_anew_under_plain_names() {
        let long = format!("volumes/{}.tar", "v".repeat(200));
        let made = archive(&[
            ("./", b'5', b""),
            ("./checkpoint/", b'5', b""),
            ("./checkpoint/pages-1.img", b'0', b"pages"),
            (&long, b'0', b"volume"),
            ("config.dump", b'0', br#"{"name": "db", "name": "web", "z": 1}"#),
            ("spec.dump", b'0', GOOD_SPEC),
            ("rootfs-diff.tar", 0, b"diff"),
        ]);
        let mut out = Vec::new();
        let dumps = copy(made.as_slice(), &mut out, OWN).unwrap();
        assert_eq!(dumps.config["name"], "web");
        assert!(dumps.spec["mounts"].is_array());
        let entry = |name: &str, bytes: &[u8]| (name.to_string(), bytes.to_vec());
        assert_eq!(
            listed(&out),
            [
                entry("checkpoint", b""),
                entry("checkpoint/pages-1.img", b"pages"),
                entry(&long, b"volume"),
                entry("config.dump", br#"{"name":"web","z":1}"#),
                entry("spec.dump", br#"{"mounts":[]}"#),
                entry("rootfs-diff.tar", b"diff"),
            ]
        );
    }

    #[test]
    fn an_entry_that_podman_puts_in_no_checkpoint_is_refused() {
        // Long enough for a pax record, which can hold a NUL.
        let ended = format!("checkpoint/{}/..\0", "x".repeat(100));
        for (name, kind) in [
            ("x/../spec.dump", b'0'),
            ("../spec.dump", b'0'),
            ("/spec.dump", b'0'),
            (".//spec.dump", b'0'),
            ("spec.dump/", b'5'),
            ("spec.dump", b'2'),
            ("config.json", b'0'),
            ("Spec.dump", b'0'),
            ("x", b'2'),
            ("checkpoint", b'0'),
            ("checkpoint", b'2'),
            ("checkpoint/parent", b'2'),
            ("checkpoint/hard", b'1'),
            ("checkpoint/null", b'3'),
            ("checkpoint/../spec.dump", b'0'),
            ("checkpoint//pages-1.img", b'0'),
            (&ended, b'5'),
            ("checkpoint/a\nb", b'0'),
            ("checkpoint/./pages-1.img", b'0'),
            ("secrets/key", b'0'),
        ] {
            let made = archive(&[
                ("config.dump", b'0', GOOD_CONFIG),
                ("spec.dump", b'0', GOOD_SPEC),
                (name, kind, b""),
            ]);
            let refused = copy(made.as_slice(), io::sink(), OWN).unwrap_err();
            assert_eq!(
                refused,
                format!("it holds {name:?}, which is in no checkpoint of Podman's")
            );
        }
    }

    #[test]
    fn both_dumps_are_there_once_each_and_json() {
        let config = ("config.dump", b'0', GOOD_CONFIG);
        let spec = ("spec.dump", b'0', GOOD_SPEC);
        for (entries, why) in [
            (vec![config, spec, spec], "it holds spec.dump twice"),
            (vec![config], "it is no checkpoint file"),
            (vec![], "it is no checkpoint file"),
            (vec![("config.dump", b'0', b"{".as_slice()), spec], "its config.dump is not JSON"),
        ] {
            let refused = copy(archive(&entries).as_slice(), io::sink(), OWN).unwrap_err();
            assert!(refused.contains(why), "{refused}");
        }
        let cut = &archive(&[config, spec])[..700];
        let refused = copy(cut, io::sink(), OWN).unwrap_err();
        assert!(refused.contains("cannot be read as a checkpoint"), "{refused}");
    }

    #[test]
    fn a_gzip_checkpoint_is_read_too() {
        let plain = archive(&[("config.dump", b'0', GOOD_CONFIG), ("spec.dump", b'0', GOOD_SPEC)]);
        let mut gzip = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
        gzip.extend(miniz_oxide::deflate::compress_to_vec(&plain, 6));
        // The reader checks neither the checksum nor the length.
        gzip.extend([0; 8]);
        assert!(copy(gzip.as_slice(), io::sink(), OWN).is_ok());
    }
}
