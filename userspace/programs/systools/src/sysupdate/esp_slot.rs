// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A slot's startup files on the EFI system partitions (design 1.2 step
//! 1a, 3.7.1; dukovo-start(5)). Dukovo's boot manager starts a slot from
//! `EFI/Dukovo/a` or `EFI/Dukovo/b` on the partition it was started from,
//! not from the slot's subvolume, which no firmware reads:
//!
//! - `startup.efi`: the slot's startup image (`startup/dukovo.efi`);
//! - `radix` and `archive`: its kernel and startup archive, which the
//!   image names by SHA-256;
//! - `memtest.efi`: memtest86+, when the slot has it;
//! - `firmware.env` and `microcode`: the firmware set the slot names
//!   (ADR 0468) and the set's CPU microcode, when it names one with any.
//!
//! A stage writes the spare's folder after the spare is sealed and before
//! the slot state names it, so no start can go to a folder that is half
//! written: the state offers the slot only once every file of the folder
//! has been read back from the partition against the signed list. The
//! boot manager hashes what it loads, so a file that went wrong here
//! shows as "damaged" at the menu and the start falls back (UPD-110 says
//! when there is no room). The move from GRUB ([`super::keep_boot`]) and
//! `boot-setup slots` write the same folders from the slots as they are.
//!
//! The partitions are written through the kernel's FAT crate with the
//! partition unmounted ([`disk::esp`]), so [`Partition`] is what the
//! writers go through, and the tests give it a fake.

use std::ffi::OsString;
use std::path::Path;

use slots::Slot;
use slots::firmware::{Named, STORE};
use system_release::list::{Release, hex};

use super::firmware as sets;
use super::place::{self, Root};
use crate::blockdev;
use crate::secureboot::own;
use crate::util::{self, Fail, fail};

/// The folder of the boot manager and the slots' folders, on a partition.
pub const ROOT: &str = "EFI/Dukovo";

/// What a FAT cluster can take beyond a file's bytes: up to 64 KiB, so a
/// file takes its size rounded up to that.
const CLUSTER: u64 = 64 * 1024;

/// `slot`'s folder on a partition: `EFI/Dukovo/a`.
#[must_use]
pub fn folder(slot: Slot) -> String {
    format!("{ROOT}/{}", slot.letter())
}

/// An EFI system partition as the writers use it: the real one's FAT, or a
/// test's. Paths are `/`-separated from the partition's root.
pub(crate) trait Partition {
    /// What messages call it.
    fn name(&self) -> &str;
    /// The first `most` bytes of the file `path`, if it is there.
    fn read(&self, path: &str, most: usize) -> Result<Option<Vec<u8>>, String>;
    /// Writes `data` as the file `path`, making the folders on its way.
    fn write(&mut self, path: &str, data: &[u8]) -> Result<(), String>;
    /// The names of the files directly in the folder `path`; none when the
    /// folder is not there.
    fn list_files(&self, path: &str) -> Result<Vec<String>, String>;
    /// Removes the file `path`, if it is there.
    fn remove_file(&mut self, path: &str) -> Result<(), String>;
    /// Removes the folder `path` and all it holds, if it is there.
    fn remove_tree(&mut self, path: &str) -> Result<(), String>;
    /// Renames the file `path` to `name` in its folder, over a file of that
    /// name.
    fn rename(&mut self, path: &str, name: &str) -> Result<(), String>;
    /// The bytes free in whole clusters.
    fn free_bytes(&self) -> Result<u64, String>;
    /// The bytes the folder `path` and all it holds take: what removing it
    /// frees.
    fn tree_bytes(&self, path: &str) -> Result<u64, String>;
}

/// A partition of a disk, by the path its device has.
pub(crate) struct Disk {
    operand: OsString,
    shown: String,
}

impl Disk {
    /// The partition `/devices/<name>`.
    pub(crate) fn of(name: &str) -> Disk {
        Disk { operand: OsString::from(format!("/devices/{name}")), shown: name.to_string() }
    }

    /// The partition that `operand` names, as the commands take it.
    pub(crate) fn at(operand: &std::ffi::OsStr) -> Disk {
        Disk { operand: operand.to_os_string(), shown: operand.to_string_lossy().into_owned() }
    }

    fn device(&self, write: bool) -> Result<disk::Device, String> {
        let opened = blockdev::open(&self.operand, write, None).map_err(|why| why.message)?;
        if write && !opened.writable {
            return Err(format!("{} refuses writes", opened.shown));
        }
        opened.device().map_err(|err| format!("{}: {}", opened.shown, util::strip_os_error(&err)))
    }
}

impl Partition for Disk {
    fn name(&self) -> &str {
        &self.shown
    }

    fn read(&self, path: &str, most: usize) -> Result<Option<Vec<u8>>, String> {
        disk::esp::read_file(self.device(false)?, path, most)
    }

    fn write(&mut self, path: &str, data: &[u8]) -> Result<(), String> {
        disk::esp::put_file(self.device(true)?, path, data)
    }

    fn list_files(&self, path: &str) -> Result<Vec<String>, String> {
        disk::esp::list_files(self.device(false)?, path)
    }

    fn remove_file(&mut self, path: &str) -> Result<(), String> {
        disk::esp::remove_file(self.device(true)?, path)
    }

    fn remove_tree(&mut self, path: &str) -> Result<(), String> {
        disk::esp::remove_tree(self.device(true)?, path)
    }

    fn rename(&mut self, path: &str, name: &str) -> Result<(), String> {
        disk::esp::rename(self.device(true)?, path, name)
    }

    fn free_bytes(&self) -> Result<u64, String> {
        disk::esp::free_bytes(self.device(false)?)
    }

    fn tree_bytes(&self, path: &str) -> Result<u64, String> {
        disk::esp::tree_bytes(self.device(false)?, path)
    }
}

/// One file of a slot's folder, read from the slot and checked.
#[derive(Debug)]
pub(crate) struct Prepared {
    /// Its name in the folder.
    pub name: &'static str,
    /// Its bytes.
    pub bytes: Vec<u8>,
}

/// Where the SHA-256 and size of the slot's startup files come from.
pub(crate) enum Listed<'a> {
    /// The release's signed list: each file is checked against it as it is
    /// read, and again as it is read back from the partition.
    Release(&'a Release),
    /// The slot as it is, for a slot that was staged earlier or whose
    /// release is not at hand (`sysupdate firmware`, the move, `boot-setup
    /// slots`): the stage that built it read the files back against its
    /// signed list.
    Held,
}

/// The startup files of a slot: their names in its folder, their paths in
/// the slot, and whether the slot must have them.
const STARTUP_FILES: [(&str, &str, bool); 4] = [
    ("startup.efi", "startup/dukovo.efi", true),
    ("radix", "startup/radix", true),
    ("archive", "startup/archive", true),
    ("memtest.efi", "startup/memtest", false),
];

/// Reads the files of `slot`'s folder from its subvolume `slot_dir`: the
/// startup files, which `listed` says are what the release lists, and what
/// its firmware set adds, from the store in `top`.
///
/// # Errors
///
/// If the slot lacks a startup file, a file is not the one the list names,
/// or the set the slot names cannot be read from the store.
pub(crate) fn prepare(
    top: &Path,
    slot_dir: &Path,
    listed: &Listed<'_>,
) -> Result<Vec<Prepared>, Fail> {
    let mut files = Vec::new();
    for (name, path, required) in STARTUP_FILES {
        let from = slot_dir.join(path);
        let bytes = match std::fs::read(&from) {
            Ok(bytes) => bytes,
            Err(err) if !required && err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => return Err(util::failed(&from.display(), err)),
        };
        if let Listed::Release(release) = listed {
            let entry = release.files.iter().find(|entry| entry.path == path);
            let (sha256, size) = entry.and_then(|entry| entry.file()).ok_or_else(|| {
                fail(format!("the release lists no file /system/{path}, which a slot starts from"))
            })?;
            if bytes.len() as u64 != size || sha256_of(&bytes) != sha256 {
                return Err(fail(format!(
                    "/system/{path} is not the file the signed list names: the boot manager \
                     would refuse it"
                )));
            }
        }
        files.push(Prepared { name, bytes });
    }
    named_by_the_image(&files)?;
    files.extend(firmware_files(top, slot_dir)?);
    Ok(files)
}

/// Checks that the kernel and each module the startup image names by
/// SHA-256 (its `.modules`, dukovo-start(5)) are the files beside it, as
/// the stub checks them at every start: a slot whose files disagree would
/// only fail there, as "damaged", so it is refused here, where no signed
/// list may be at hand.
fn named_by_the_image(files: &[Prepared]) -> Result<(), Fail> {
    let image = files.iter().find(|file| file.name == "startup.efi").map(|file| &file.bytes);
    let image = image.ok_or_else(|| fail("the slot has no startup image".into()))?;
    let image = system_release::image::read(image)
        .map_err(|why| fail(format!("/system/startup/dukovo.efi is no startup image: {why}")))?;
    let named = image.modules.modules.iter().map(|module| &module.file);
    for wanted in core::iter::once(&image.modules.kernel).chain(named) {
        let file = files.iter().find(|file| file.name == wanted.name).ok_or_else(|| {
            fail(format!(
                "the startup image names {}, which is not among the slot's startup files",
                wanted.name
            ))
        })?;
        if sha256_of(&file.bytes) != hex(&wanted.sha256) {
            return Err(fail(format!(
                "{} is not the file the slot's startup image names: the boot manager would refuse \
                 it",
                wanted.name
            )));
        }
    }
    Ok(())
}

/// `firmware.env` and `microcode` of the set `slot_dir` names, if it
/// names one.
fn firmware_files(top: &Path, slot_dir: &Path) -> Result<Vec<Prepared>, Fail> {
    let Some(named) = sets::named(slot_dir) else { return Ok(Vec::new()) };
    let mut files = vec![Prepared { name: "firmware.env", bytes: named.encode().to_vec() }];
    if let Some(sha256) = &named.microcode {
        files.push(Prepared { name: "microcode", bytes: microcode(top, &named, sha256)? });
    }
    Ok(files)
}

/// The microcode file of the set `named`, from the store, as the set's
/// signed list names it.
fn microcode(top: &Path, named: &Named, sha256: &str) -> Result<Vec<u8>, Fail> {
    let store = top.join(STORE);
    let (set, _) = sets::read_set(&store, &named.set).map_err(fail)?;
    let listed = set.microcode().filter(|file| file.sha256 == *sha256).ok_or_else(|| {
        fail(format!("firmware {} does not list the microcode {sha256} its slot names", named.set))
    })?;
    let from = store.join("files").join(&listed.sha256);
    let bytes = std::fs::read(&from).map_err(|err| util::failed(&from.display(), err))?;
    if bytes.len() as u64 != listed.size || sha256_of(&bytes) != listed.sha256 {
        return Err(fail(format!(
            "{} is not the microcode firmware {} lists",
            from.display(),
            named.set
        )));
    }
    Ok(bytes)
}

/// The SHA-256 of `bytes`, in lowercase hex.
pub(crate) fn sha256_of(bytes: &[u8]) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

/// The bytes `files` take on a FAT partition, with room for the folder's
/// own entry.
fn needed(files: &[Prepared]) -> u64 {
    let sizes = files.iter().map(|file| (file.bytes.len() as u64).div_ceil(CLUSTER) * CLUSTER);
    sizes.sum::<u64>() + CLUSTER
}

/// Writes `files` as `slot`'s folder on `partition`, in place of the one
/// there, and reads each back.
///
/// # Errors
///
/// UPD-110 if the partition has too little room; otherwise the partition
/// that failed to write or to read back, and the file.
pub(crate) fn put_on(
    partition: &mut dyn Partition,
    slot: Slot,
    files: &[Prepared],
) -> Result<(), Fail> {
    let name = partition.name().to_string();
    let dir = folder(slot);
    let on = |why: String| fail(format!("{name}: {why}"));
    // The folder's old files go first, so their room counts as free.
    let free = partition.free_bytes().map_err(on)? + partition.tree_bytes(&dir).map_err(on)?;
    let needed = needed(files);
    if free < needed {
        return Err(fail(format!(
            "the EFI system partition {name} has {} MiB free, and slot {}'s startup files need {} \
             MiB (UPD-110)",
            free >> 20,
            slot.letter().to_ascii_uppercase(),
            needed.div_ceil(1 << 20)
        )));
    }
    partition.remove_tree(&dir).map_err(|why| fail(format!("{name}: {dir}: {why}")))?;
    for file in files {
        let path = format!("{dir}/{}", file.name);
        let wrote = partition.write(&path, &file.bytes);
        wrote.map_err(|why| fail(format!("{name}: {path}: {why}")))?;
        let back = partition
            .read(&path, file.bytes.len() + 1)
            .map_err(|why| fail(format!("{name}: {path}: {why}")))?;
        if back.as_deref() != Some(&file.bytes[..]) {
            return Err(fail(format!(
                "{name}: {path} does not read back as written; the slot's state is not changed"
            )));
        }
    }
    Ok(())
}

/// Writes `slot`'s folder on each EFI system partition of `root`, from the
/// slot's files and the signed list of `release`: for a stage, after the
/// spare is sealed and before the slot state names it.
///
/// # Errors
///
/// As [`prepare`] and [`put_on`], for the first partition that fails.
pub fn put(root: &Root, slot: Slot, release: &Release) -> Result<(), Fail> {
    let files = prepare(&root.path(""), &root.slot(slot), &Listed::Release(release))?;
    put_each(root, slot, &files)
}

/// As [`put`], from the slot as it is, with no signed list at hand: for
/// `sysupdate firmware`, whose slot is a snapshot of the running one.
///
/// # Errors
///
/// As [`put`].
pub fn put_held(root: &Root, slot: Slot) -> Result<(), Fail> {
    let files = prepare(&root.path(""), &root.slot(slot), &Listed::Held)?;
    put_each(root, slot, &files)
}

/// Checks that `partition` holds `slot`'s folder as `files` say it is:
/// each file there, the same bytes or the same program with signatures
/// added ([`own::signed_alike`]), which is what `secureboot sign` leaves of
/// a startup image.
///
/// # Errors
///
/// What differs, with the partition and the path.
pub(crate) fn holds(
    partition: &dyn Partition,
    slot: Slot,
    files: &[Prepared],
) -> Result<(), String> {
    let name = partition.name();
    for file in files {
        let path = format!("{}/{}", folder(slot), file.name);
        let held = partition
            .read(&path, own::PROGRAM_MOST)
            .map_err(|why| format!("{name}: {path}: {why}"))?;
        match held {
            None => return Err(format!("{name}: {path} is not there")),
            Some(held) if !own::signed_alike(&held, &file.bytes) => {
                return Err(format!("{name}: {path} is not the file the slot holds"));
            }
            Some(_) => {}
        }
    }
    Ok(())
}

/// Writes `files` as `slot`'s folder on each partition of `root`.
fn put_each(root: &Root, slot: Slot, files: &[Prepared]) -> Result<(), Fail> {
    for name in place::partitions(root)? {
        put_on(&mut Disk::of(&name), slot, files)?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod fake {
    use std::collections::BTreeMap;

    use super::Partition;

    /// A partition kept in memory: its files by path, and how much room it
    /// has.
    pub(crate) struct Fake {
        pub name: String,
        pub files: BTreeMap<String, Vec<u8>>,
        pub free: u64,
        /// A path whose bytes come back with one changed, as a write that
        /// did not reach the disk does.
        pub corrupts: Option<String>,
        /// Whether every write fails, as a read-only partition's.
        pub read_only: bool,
        /// A path whose removal fails.
        pub fails_to_remove: Option<String>,
        /// Each write, removal and rename of a file, in order, as `write PATH`,
        /// `remove PATH` and `rename PATH NAME`.
        pub changes: Vec<String>,
    }

    impl Fake {
        pub(crate) fn new(name: &str) -> Fake {
            Fake {
                name: name.into(),
                files: BTreeMap::new(),
                free: 100 << 20,
                corrupts: None,
                read_only: false,
                fails_to_remove: None,
                changes: Vec::new(),
            }
        }
    }

    impl Partition for Fake {
        fn name(&self) -> &str {
            &self.name
        }

        fn read(&self, path: &str, most: usize) -> Result<Option<Vec<u8>>, String> {
            let mut bytes = self.files.get(path).cloned();
            if let Some(bytes) = bytes.as_mut() {
                bytes.truncate(most);
                if self.corrupts.as_deref() == Some(path) {
                    bytes[0] ^= 1;
                }
            }
            Ok(bytes)
        }

        fn write(&mut self, path: &str, data: &[u8]) -> Result<(), String> {
            if self.read_only {
                return Err("its filesystem is full".into());
            }
            self.changes.push(format!("write {path}"));
            self.files.insert(path.into(), data.to_vec());
            Ok(())
        }

        fn list_files(&self, path: &str) -> Result<Vec<String>, String> {
            let prefix = format!("{path}/");
            let inside = self.files.keys().filter_map(|name| name.strip_prefix(&prefix));
            Ok(inside.filter(|name| !name.contains('/')).map(str::to_string).collect())
        }

        fn remove_file(&mut self, path: &str) -> Result<(), String> {
            if self.fails_to_remove.as_deref() == Some(path) {
                return Err("its filesystem is read-only".into());
            }
            self.changes.push(format!("remove {path}"));
            self.files.remove(path);
            Ok(())
        }

        fn remove_tree(&mut self, path: &str) -> Result<(), String> {
            let prefix = format!("{path}/");
            self.files.retain(|name, _| name != path && !name.starts_with(&prefix));
            Ok(())
        }

        fn rename(&mut self, path: &str, name: &str) -> Result<(), String> {
            let bytes = self.files.remove(path).ok_or("it is not there")?;
            self.changes.push(format!("rename {path} {name}"));
            let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
            self.files.insert(format!("{folder}/{name}"), bytes);
            Ok(())
        }

        fn free_bytes(&self) -> Result<u64, String> {
            Ok(self.free)
        }

        fn tree_bytes(&self, path: &str) -> Result<u64, String> {
            let prefix = format!("{path}/");
            let within = self.files.iter().filter(|(name, _)| name.starts_with(&prefix));
            Ok(within.map(|(_, bytes)| (bytes.len() as u64).div_ceil(1 << 16) << 16).sum())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::fake::Fake;
    use super::*;

    /// A slot with its startup files, and a root top level, in a scratch
    /// folder.
    fn slot(name: &str) -> (PathBuf, PathBuf) {
        let top = std::env::temp_dir().join(format!("esp-slot-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        let slot = top.join("@system.b");
        std::fs::create_dir_all(slot.join("startup")).unwrap();
        for (file, bytes) in [("radix", b"kernel".as_slice()), ("archive", b"spark")] {
            std::fs::write(slot.join("startup").join(file), bytes).unwrap();
        }
        std::fs::write(slot.join("startup/dukovo.efi"), image(b"kernel", b"spark")).unwrap();
        (top, slot)
    }

    /// A slot's startup image that names `kernel` and `archive` by SHA-256.
    fn image(kernel: &[u8], archive: &[u8]) -> Vec<u8> {
        let modules = format!(
            "kernel {} radix\nmodule bootfs {} archive\n",
            sha256_of(kernel),
            sha256_of(archive)
        );
        startup_image::pe::with_sections(
            &startup_image::pe::test_stub(),
            &[
                (".about", b"format=1\nkind=slot\nversion=1.2.0\n"),
                (".flags", b""),
                (".modules", modules.as_bytes()),
            ],
        )
        .unwrap()
    }

    #[test]
    fn startup_files_the_image_does_not_name_are_refused_with_no_signed_list() {
        let (top, slot_dir) = slot("named");
        std::fs::write(slot_dir.join("startup/archive"), "other").unwrap();
        let why = prepare(&top, &slot_dir, &Listed::Held).unwrap_err().message;
        assert!(why.contains("archive is not the file the slot's startup image names"), "{why}");
        std::fs::write(slot_dir.join("startup/dukovo.efi"), "not an image").unwrap();
        let why = prepare(&top, &slot_dir, &Listed::Held).unwrap_err().message;
        assert!(why.contains("is no startup image"), "{why}");
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn the_old_folders_room_counts_as_free() {
        let (top, slot_dir) = slot("old-room");
        let files = prepare(&top, &slot_dir, &Listed::Held).unwrap();
        let mut partition = Fake::new("vda1");
        // Four clusters are needed: three files and the folder.
        partition.free = 2 << 16;
        partition.files.insert("EFI/Dukovo/b/radix".into(), vec![0; 1 << 16]);
        partition.files.insert("EFI/Dukovo/b/archive".into(), vec![0; 1 << 16]);
        put_on(&mut partition, Slot::B, &files).unwrap();
        assert_eq!(partition.files["EFI/Dukovo/b/archive"], b"spark");
        std::fs::remove_dir_all(&top).unwrap();
    }

    fn named(files: &[Prepared]) -> Vec<&str> {
        files.iter().map(|file| file.name).collect()
    }

    #[test]
    fn a_slots_folder_holds_its_startup_files_under_the_names_the_boot_manager_reads() {
        let (top, slot_dir) = slot("names");
        std::fs::write(slot_dir.join("startup/memtest"), "memtest").unwrap();
        let files = prepare(&top, &slot_dir, &Listed::Held).unwrap();
        assert_eq!(named(&files), ["startup.efi", "radix", "archive", "memtest.efi"]);
        let mut partition = Fake::new("vda1");
        put_on(&mut partition, Slot::B, &files).unwrap();
        let paths: Vec<&str> = partition.files.keys().map(String::as_str).collect();
        assert_eq!(
            paths,
            [
                "EFI/Dukovo/b/archive",
                "EFI/Dukovo/b/memtest.efi",
                "EFI/Dukovo/b/radix",
                "EFI/Dukovo/b/startup.efi"
            ]
        );
        assert_eq!(partition.files["EFI/Dukovo/b/radix"], b"kernel");
        assert_eq!(folder(Slot::A), "EFI/Dukovo/a");
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn the_folder_is_made_afresh_and_the_other_slots_is_left() {
        let (top, slot_dir) = slot("afresh");
        let files = prepare(&top, &slot_dir, &Listed::Held).unwrap();
        let mut partition = Fake::new("vda1");
        partition.files.insert("EFI/Dukovo/b/old-file".into(), b"x".to_vec());
        partition.files.insert("EFI/Dukovo/a/radix".into(), b"the other".to_vec());
        put_on(&mut partition, Slot::B, &files).unwrap();
        assert!(!partition.files.contains_key("EFI/Dukovo/b/old-file"));
        assert_eq!(partition.files["EFI/Dukovo/a/radix"], b"the other");
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn a_firmware_set_adds_its_name_and_its_microcode_and_none_adds_nothing() {
        let (top, slot_dir) = slot("firmware");
        let microcode = b"microcode bytes".to_vec();
        let sha256 = sha256_of(&microcode);
        let list = format!(
            r#"{{"firmware":"2026.11.12","files":[{{"name":"intel-ucode.bin","load":"microcode","sha256":"{sha256}","size":{},"license":"LicenseRef-Intel"}}]}}"#,
            microcode.len()
        );
        std::fs::create_dir_all(top.join("@firmware/files")).unwrap();
        std::fs::create_dir_all(top.join("@firmware/sets")).unwrap();
        std::fs::write(top.join("@firmware/sets/2026.11.12.json"), list).unwrap();
        std::fs::write(top.join("@firmware/files").join(&sha256), &microcode).unwrap();
        let set = Named { set: "2026.11.12".into(), microcode: Some(sha256) };
        sets::name(&slot_dir, Some(&set)).unwrap();

        let files = prepare(&top, &slot_dir, &Listed::Held).unwrap();
        assert_eq!(named(&files), ["startup.efi", "radix", "archive", "firmware.env", "microcode"]);
        let mut partition = Fake::new("vda1");
        put_on(&mut partition, Slot::B, &files).unwrap();
        assert_eq!(partition.files["EFI/Dukovo/b/firmware.env"], set.encode());
        assert_eq!(partition.files["EFI/Dukovo/b/microcode"], microcode);

        // A set with no microcode names itself and nothing more.
        sets::name(&slot_dir, Some(&Named { set: "2026.11.12".into(), microcode: None })).unwrap();
        let files = prepare(&top, &slot_dir, &Listed::Held).unwrap();
        assert_eq!(named(&files), ["startup.efi", "radix", "archive", "firmware.env"]);
        sets::name(&slot_dir, None).unwrap();
        let files = prepare(&top, &slot_dir, &Listed::Held).unwrap();
        assert_eq!(named(&files), ["startup.efi", "radix", "archive"]);
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn too_little_room_is_upd_110_and_nothing_is_removed_or_written() {
        let (top, slot_dir) = slot("room");
        let files = prepare(&top, &slot_dir, &Listed::Held).unwrap();
        let mut partition = Fake::new("vda1");
        partition.files.insert("EFI/Dukovo/b/radix".into(), b"old".to_vec());
        partition.free = 100 << 10;
        let why = put_on(&mut partition, Slot::B, &files).unwrap_err().message;
        assert_eq!(
            why,
            "the EFI system partition vda1 has 0 MiB free, and slot B's startup files need 1 MiB \
             (UPD-110)"
        );
        assert_eq!(partition.files["EFI/Dukovo/b/radix"], b"old");
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn a_file_that_does_not_read_back_stops_the_stage_and_names_it() {
        let (top, slot_dir) = slot("readback");
        let files = prepare(&top, &slot_dir, &Listed::Held).unwrap();
        let mut partition = Fake::new("vda1");
        partition.corrupts = Some("EFI/Dukovo/b/archive".into());
        let why = put_on(&mut partition, Slot::B, &files).unwrap_err().message;
        assert!(why.contains("vda1: EFI/Dukovo/b/archive does not read back"), "{why}");
        partition.corrupts = None;
        partition.read_only = true;
        let why = put_on(&mut partition, Slot::B, &files).unwrap_err().message;
        assert!(why.contains("is full"), "{why}");
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn a_file_the_signed_list_does_not_name_is_not_written() {
        let (top, slot_dir) = slot("signed");
        let release = Release::of_tree(
            &slot_dir,
            system_release::list::About {
                version: "1.2.0".into(),
                commit: "01d66b7".into(),
                toolchain: "nightly".into(),
                built: 1_793_923_200,
                updates_from: "1.1.0".into(),
            },
        )
        .unwrap();
        assert_eq!(named(&prepare(&top, &slot_dir, &Listed::Release(&release)).unwrap()).len(), 3);
        std::fs::write(slot_dir.join("startup/radix"), "kernex").unwrap();
        let why = prepare(&top, &slot_dir, &Listed::Release(&release)).unwrap_err().message;
        assert!(
            why.contains("/system/startup/radix is not the file the signed list names"),
            "{why}"
        );
        std::fs::write(slot_dir.join("startup/radix"), "kernel").unwrap();
        let mut fewer = release.clone();
        fewer.files.retain(|entry| entry.path != "startup/archive");
        let why = prepare(&top, &slot_dir, &Listed::Release(&fewer)).unwrap_err().message;
        assert!(why.contains("lists no file /system/startup/archive"), "{why}");
        std::fs::remove_dir_all(&top).unwrap();
    }

    /// `image` with the signature of a key other than the test key, as the
    /// owner's is.
    fn signed_by_the_owner(image: &[u8]) -> Vec<u8> {
        use authenticode::auth2::Time;
        use authenticode::{pe, pkcs7};
        let made = Time { year: 2026, month: 12, day: 4, hour: 0, minute: 0, second: 0 };
        let owner = crate::secureboot::keygen::machine_key(made).unwrap();
        let signature = pkcs7::authenticode(&pe::image_hash(image).unwrap(), &owner, &[]).unwrap();
        pe::add_signature(image, &signature).unwrap()
    }

    #[test]
    fn a_folder_holds_the_slot_when_its_programs_are_the_slots_with_signatures_added() {
        let (top, slot_dir) = slot("holds");
        let release = crate::secureboot::own::testing::signed(&image(b"kernel", b"spark"));
        std::fs::write(slot_dir.join("startup/dukovo.efi"), &release).unwrap();
        let files = prepare(&top, &slot_dir, &Listed::Held).unwrap();
        let mut partition = Fake::new("vda1");
        assert!(holds(&partition, Slot::B, &files).unwrap_err().contains("is not there"));
        put_on(&mut partition, Slot::B, &files).unwrap();
        holds(&partition, Slot::B, &files).unwrap();
        // The owner's signature added to the startup image leaves it the slot's.
        let owned = signed_by_the_owner(&release);
        partition.files.insert("EFI/Dukovo/b/startup.efi".into(), owned);
        holds(&partition, Slot::B, &files).unwrap();
        // A file that is not a program is the slot's only as it is.
        partition.files.insert("EFI/Dukovo/b/radix".into(), b"kernex".to_vec());
        let why = holds(&partition, Slot::B, &files).unwrap_err();
        assert_eq!(why, "vda1: EFI/Dukovo/b/radix is not the file the slot holds");
        std::fs::remove_dir_all(&top).unwrap();
    }
}
