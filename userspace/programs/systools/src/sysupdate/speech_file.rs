// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The boot manager's voice, `speech-<16 hex digits>.dat`, beside every
//! boot manager (design 1.2 step 1c, 4.4). The boot manager reads
//! `EFI/Dukovo/speech-<hash>.dat` from the partition it started from, the
//! file its own hash names, and speaks only if it is there; a missing or
//! another file means no speech and never a failed start. So whatever writes
//! a boot manager ([`boot_setup::put_manager`], the health check's
//! replacement, the move from GRUB and `secureboot sign`) writes the voice
//! first with [`put`], and removes the voices no boot manager there names
//! once every path of the boot manager is written, with [`forget_others`]: a
//! boot manager that is still the old one finds its own voice until then.
//!
//! The release carries the file beside its `boot.efi` in
//! `/system/boot/dukovo`; [`release_file`] reads it. A release built before
//! step 1c has none, and then nothing is written or removed. When a voice is
//! missing on a machine, `boot-setup status` shows the boot manager and the
//! health check's lines in `log sysupdate` show what was written.

use std::path::Path;

use super::esp_slot::{Partition, ROOT};
use crate::boot_setup;

/// A release's voice: the file's name, and its bytes.
pub(crate) type Voice = (String, Vec<u8>);

/// Whether `name` is a voice file's name: `speech-`, 16 lowercase hex
/// digits and `.dat`.
fn is_voice_name(name: &str) -> bool {
    name.strip_prefix("speech-").and_then(|rest| rest.strip_suffix(".dat")).is_some_and(|hash| {
        hash.len() == 16 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// The voice of the release whose boot manager is in `dir`: the one file
/// there named as a voice file is, with its bytes. None for a release that
/// has none; a file of another shape is not a voice and is left alone.
///
/// # Errors
///
/// If `dir` holds two or more voice files, which no release builds, or the
/// file does not read.
pub(crate) fn release_file(dir: &Path) -> Result<Option<Voice>, String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("{}: {err}", dir.display())),
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| format!("{}: {err}", dir.display()))?;
        if let Some(name) = entry.file_name().to_str().filter(|name| is_voice_name(name)) {
            names.push(name.to_string());
        }
    }
    match names.as_mut_slice() {
        [] => Ok(None),
        [name] => {
            let path = dir.join(&*name);
            let bytes = std::fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
            Ok(Some((std::mem::take(name), bytes)))
        }
        _ => {
            names.sort();
            Err(format!("{} holds more than one voice file: {}", dir.display(), names.join(", ")))
        }
    }
}

/// Writes `bytes` as `EFI/Dukovo/<name>` of `partition` and reads it back,
/// unless the partition holds that name with those bytes already.
///
/// # Errors
///
/// As [`boot_setup::write_checked`], or if the partition cannot be read.
pub(crate) fn put(partition: &mut dyn Partition, name: &str, bytes: &[u8]) -> Result<(), String> {
    let path = format!("{ROOT}/{name}");
    let held = partition
        .read(&path, bytes.len() + 1)
        .map_err(|why| format!("{}: {path}: {why}", partition.name()))?;
    if held.as_deref() == Some(bytes) {
        return Ok(());
    }
    boot_setup::write_checked(partition, &path, bytes)
}

/// Removes every voice file of `EFI/Dukovo` on `partition` but `name`, the
/// one the boot manager just written names. A voice that does not go is
/// said and left: it is data no boot manager reads, so it is no reason to
/// call the write of the boot manager failed.
pub(crate) fn forget_others(partition: &mut dyn Partition, name: &str) {
    let listed = match partition.list_files(ROOT) {
        Ok(listed) => listed,
        Err(why) => {
            println!(
                "{}: {ROOT}: the old voice files are left, as it cannot be read: {why}",
                partition.name()
            );
            return;
        }
    };
    for other in listed {
        // FAT keeps the case a name was written in but finds it in any.
        let lower = other.to_ascii_lowercase();
        let voice =
            lower.strip_prefix("speech-").and_then(|rest| rest.strip_suffix(".dat")).is_some();
        if lower == name || !voice {
            continue;
        }
        let path = format!("{ROOT}/{other}");
        if let Err(why) = partition.remove_file(&path) {
            println!("{}: {path}: the old voice file stays: {why}", partition.name());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::esp_slot::fake::Fake;
    use super::*;
    use crate::secureboot::own::testing::scratch;

    const OLD: &str = "EFI/Dukovo/speech-00112233445566ff.dat";
    const NEW: &str = "EFI/Dukovo/speech-0123456789abcdef.dat";
    const NAME: &str = "speech-0123456789abcdef.dat";

    #[test]
    fn a_release_without_a_voice_has_none() {
        let dir = scratch("speech-none");
        std::fs::write(dir.join("boot.efi"), b"manager").unwrap();
        assert_eq!(release_file(&dir), Ok(None));
        assert_eq!(release_file(&dir.join("not-there")), Ok(None));
    }

    #[test]
    fn a_release_with_one_voice_gives_its_name_and_bytes() {
        let dir = scratch("speech-one");
        std::fs::write(dir.join("boot.efi"), b"manager").unwrap();
        std::fs::write(dir.join(NAME), b"voice").unwrap();
        assert_eq!(release_file(&dir), Ok(Some((NAME.to_string(), b"voice".to_vec()))));
    }

    #[test]
    fn a_release_with_two_voices_is_an_error_naming_both() {
        let dir = scratch("speech-two");
        std::fs::write(dir.join(NAME), b"one").unwrap();
        std::fs::write(dir.join("speech-00112233445566ff.dat"), b"two").unwrap();
        let why = release_file(&dir).unwrap_err();
        assert!(why.contains(NAME) && why.contains("speech-00112233445566ff.dat"), "{why}");
    }

    #[test]
    fn a_name_of_another_shape_is_not_a_voice() {
        let dir = scratch("speech-shapes");
        for other in [
            "speech-0123456789ABCDEF.dat",
            "speech-0123456789abcde.dat",
            "speech-0123456789abcdef0.dat",
            "speech-0123456789abcdeg.dat",
            "speech-0123456789abcdef.bin",
            "speech.dat",
            "xspeech-0123456789abcdef.dat",
        ] {
            std::fs::write(dir.join(other), b"x").unwrap();
        }
        assert_eq!(release_file(&dir), Ok(None));
        std::fs::write(dir.join(NAME), b"voice").unwrap();
        assert_eq!(release_file(&dir).unwrap().unwrap().0, NAME);
    }

    #[test]
    fn the_voice_is_written_and_read_back_once() {
        let mut partition = Fake::new("vda1");
        put(&mut partition, NAME, b"voice").unwrap();
        assert_eq!(partition.files[NEW], b"voice");
        assert_eq!(partition.changes, [format!("write {NEW}")]);
        put(&mut partition, NAME, b"voice").unwrap();
        assert_eq!(partition.changes.len(), 1, "the same bytes are not written again");
        put(&mut partition, NAME, b"other bytes").unwrap();
        assert_eq!(partition.files[NEW], b"other bytes");
        partition.corrupts = Some(NEW.into());
        let why = put(&mut partition, NAME, b"changed").unwrap_err();
        assert!(why.contains("does not read back"), "{why}");
    }

    #[test]
    fn the_other_voices_go_and_nothing_else() {
        let mut partition = Fake::new("vda1");
        for (path, bytes) in [
            (OLD, "old"),
            (NEW, "new"),
            ("EFI/Dukovo/SPEECH-FFEEDDCCBBAA9988.DAT", "shouting"),
            ("EFI/Dukovo/boot.efi", "manager"),
            ("EFI/Dukovo/a/speech-0000000000000000.dat", "in a slot's folder"),
            ("EFI/BOOT/speech-0000000000000000.dat", "beside the fallback"),
        ] {
            partition.files.insert(path.into(), bytes.into());
        }
        forget_others(&mut partition, NAME);
        let left: Vec<&str> = partition.files.keys().map(String::as_str).collect();
        assert_eq!(
            left,
            [
                "EFI/BOOT/speech-0000000000000000.dat",
                "EFI/Dukovo/a/speech-0000000000000000.dat",
                "EFI/Dukovo/boot.efi",
                NEW,
            ]
        );
    }

    #[test]
    fn a_voice_that_does_not_go_is_said_and_the_rest_still_go() {
        let mut partition = Fake::new("vda1");
        partition.files.insert(OLD.into(), b"old".to_vec());
        partition.files.insert("EFI/Dukovo/speech-1111111111111111.dat".into(), b"older".to_vec());
        partition.fails_to_remove = Some(OLD.into());
        forget_others(&mut partition, NAME);
        assert!(partition.files.contains_key(OLD));
        assert!(!partition.files.contains_key("EFI/Dukovo/speech-1111111111111111.dat"));
    }
}
