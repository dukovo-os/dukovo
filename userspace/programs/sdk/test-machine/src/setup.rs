// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The key the developer's computer signs in with, which `dukovo machine
//! start` gives the machine on a disk of its own: a virtio disk with the
//! serial number [`SERIAL`] and no partitions or file system, which starts
//! with the line of an OpenSSH public key and holds NULs behind it.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use accounts::request::SSH_KEY_ALGORITHMS;

/// The serial number of the disk that holds the key.
const SERIAL: &str = "dukovo-setup";

/// The most bytes of the disk read. The line of the longest key authd(8)
/// takes, without its comment, is 160.
const LINE_MAX: u64 = 4096;

/// Puts the key on the disk with [`SERIAL`] in `authorized_keys`, and says
/// what it did. `disks` is the kernel's folder of disks, and `devices` that
/// of their device files.
///
/// # Errors
///
/// If there is no such disk, it holds no key, or the file cannot be
/// written.
pub fn install_key(
    disks: &Path,
    devices: &Path,
    authorized_keys: &Path,
) -> Result<&'static str, String> {
    let name = find(disks).ok_or(format!("no disk has the serial number {SERIAL}"))?;
    let device = devices.join(&name);
    let mut start = Vec::new();
    File::open(&device)
        .and_then(|file| file.take(LINE_MAX).read_to_end(&mut start))
        .map_err(|err| format!("{}: {err}", device.display()))?;
    let key = key_in(&start).map_err(|why| format!("{}: {why}", device.display()))?;
    let failed = |err| format!("{}: {err}", authorized_keys.display());
    if add(key, authorized_keys).map_err(failed)? {
        Ok("the developer's key is put in place")
    } else {
        Ok("the developer's key is in place already")
    }
}

/// The name of the disk with [`SERIAL`] in the kernel's folder `disks`.
fn find(disks: &Path) -> Option<String> {
    let serial = |name: &str| fs::read_to_string(disks.join(name).join("device/serial"));
    fs::read_dir(disks)
        .ok()?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .find(|name| serial(name).is_ok_and(|serial| serial.trim() == SERIAL))
}

/// The key in `start`, the first bytes of the disk: the text before the
/// first newline or NUL.
fn key_in(start: &[u8]) -> Result<&str, String> {
    let end = start.iter().position(|byte| matches!(byte, b'\n' | 0)).unwrap_or(start.len());
    let line = str::from_utf8(&start[..end]).map_err(|_| "it does not start with text")?.trim();
    let mut words = line.split(' ');
    let algorithm = words.next().unwrap_or_default();
    if !SSH_KEY_ALGORITHMS.contains(&algorithm) {
        return Err(format!("no key of {} is at its start", SSH_KEY_ALGORITHMS.join(", ")));
    }
    let is_base64 = |word: &str| {
        !word.is_empty()
            && word.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
    };
    if !words.next().is_some_and(is_base64) || line.contains(char::is_control) {
        return Err("its key is damaged".into());
    }
    Ok(line)
}

/// Adds the line `key` to `path` unless it is there, and gives whether it
/// was added. The keys the person put there stay.
fn add(key: &str, path: &Path) -> io::Result<bool> {
    let held = match fs::read_to_string(path) {
        Ok(held) => held,
        Err(err) if err.kind() == io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err),
    };
    if held.lines().any(|line| line == key) {
        return Ok(false);
    }
    let before = if held.is_empty() || held.ends_with('\n') { "" } else { "\n" };
    // The image has the file, empty and the person's own. One made here is
    // root's, which authd takes as well.
    let mut file = OpenOptions::new().append(true).create(true).mode(0o600).open(path)?;
    file.write_all(format!("{before}{key}\n").as_bytes())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIB+/a= dukovo";

    /// A folder of a test's own, with the disks `disks` and their serial
    /// numbers and first bytes.
    fn machine(name: &str, disks: &[(&str, &str, &[u8])]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("setup-{name}-{}", std::process::id()));
        // A run that was stopped may have left it.
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("devices")).unwrap();
        for (disk, serial, start) in disks {
            fs::create_dir_all(dir.join("block").join(disk).join("device")).unwrap();
            fs::write(dir.join("block").join(disk).join("device/serial"), format!("{serial}\n"))
                .unwrap();
            fs::write(dir.join("devices").join(disk), start).unwrap();
        }
        // A disk that gives no serial number has no such file.
        fs::create_dir_all(dir.join("block/vda")).unwrap();
        dir
    }

    fn install(dir: &Path) -> Result<&'static str, String> {
        install_key(&dir.join("block"), &dir.join("devices"), &dir.join("authorized_keys"))
    }

    #[test]
    fn the_key_comes_from_the_disk_with_the_serial_number() {
        let mut start = KEY.as_bytes().to_vec();
        start.resize(1 << 20, 0);
        let dir = machine("found", &[("vdb", "other", b"x"), ("vdc", "dukovo-setup", &start)]);
        assert_eq!(install(&dir), Ok("the developer's key is put in place"));
        assert_eq!(fs::read_to_string(dir.join("authorized_keys")).unwrap(), format!("{KEY}\n"));
        assert_eq!(install(&dir), Ok("the developer's key is in place already"));
        assert_eq!(fs::read_to_string(dir.join("authorized_keys")).unwrap(), format!("{KEY}\n"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn keys_the_person_added_stay() {
        let dir = machine("added", &[("vdb", "dukovo-setup", KEY.as_bytes())]);
        fs::write(dir.join("authorized_keys"), "ssh-ed25519 BBBB mine").unwrap();
        install(&dir).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join("authorized_keys")).unwrap(),
            format!("ssh-ed25519 BBBB mine\n{KEY}\n")
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_machine_without_the_disk_says_so() {
        let dir = machine("none", &[("vdb", "other", KEY.as_bytes())]);
        assert_eq!(install(&dir), Err("no disk has the serial number dukovo-setup".into()));
        assert!(!dir.join("authorized_keys").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_the_line_of_a_key_is_taken() {
        assert_eq!(key_in(KEY.as_bytes()), Ok(KEY));
        assert_eq!(key_in(format!("{KEY}\nssh-ed25519 more").as_bytes()), Ok(KEY));
        for refused in [
            &b""[..],
            b"\0\0\0\0",
            b"\xff\xfe",
            b"-----BEGIN OPENSSH PRIVATE KEY-----",
            // authd passes a line with options over, and so would sign
            // nobody in.
            b"command=\"x\" ssh-ed25519 AAAA",
            b"ssh-rsa AAAA",
            b"ssh-ed25519",
            b"ssh-ed25519 !!!!",
            b"ssh-ed25519 AAAA a\x1bcomment",
        ] {
            assert!(key_in(refused).is_err(), "{refused:?}");
        }
    }
}
