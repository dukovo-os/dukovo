// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What waits for the owner's signature (ADR 0967; design 1.2 step 1b,
//! 5.3). A machine whose db holds the owner's certificate without Dukovo's
//! starts only boot programs the owner signed ([`crate::secureboot::own`]),
//! so a stage, a newer boot manager and a newer Rescue each leave what they
//! would write on the EFI system partitions waiting, and write a note of
//! it here, whole, in sysupdate's state folder:
//!
//! - [`UPDATE`]: a spare slot built and written on the partitions that the
//!   slot state does not offer yet ([`Update`]);
//! - [`BOOT_MANAGER`]: the version of the running release's boot manager,
//!   which the partitions' is not ([`super::keep_boot`]);
//! - [`RESCUE`]: the version of the running release, whose Rescue is not
//!   written ([`super::keep_rescue`]).
//!
//! `secureboot sign` finishes each: the owner's signature is added to what
//! the partitions hold, and the functions of the three modules that
//! complete a note write what waited and remove it. `sysupdate status`
//! reads the notes to say what waits. Every function takes the folder, so
//! that the tests give one of their own; the real one is [`FOLDER`].
//! When an update does not start after `secureboot sign`, the notes
//! still there say which part did not finish.

use std::io;
use std::path::Path;

use slots::Slot;

use super::firmware;
use super::place::Root;
use crate::util;

/// Where the notes are kept, with the state of Rescue's write
/// ([`super::keep_rescue::HOLDS`]).
pub const FOLDER: &str = "/system/state/sysupdate";

/// The note of an update held, in [`FOLDER`].
pub const UPDATE: &str = "held-update";

/// The note of a boot manager held, in [`FOLDER`].
pub const BOOT_MANAGER: &str = "held-boot-manager";

/// The note of a Rescue held, in [`FOLDER`].
pub const RESCUE: &str = "held-rescue";

/// A spare slot that waits to be offered: what it holds, as its files say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    /// The spare slot.
    pub slot: Slot,
    /// The release the slot says it is.
    pub version: String,
    /// The firmware set it names, when it names one.
    pub firmware: Option<String>,
}

impl Update {
    /// What the slot `slot` at `dir` holds, if it says its version.
    #[must_use]
    pub fn of(slot: Slot, dir: &Path) -> Option<Update> {
        let about = std::fs::read(dir.join(slots::about::PATH)).ok()?;
        Some(Update {
            slot,
            version: slots::about::About::decode(&about)?.version,
            firmware: firmware::named(dir).map(|named| named.set),
        })
    }

    /// What the spare slot of `root` holds.
    #[must_use]
    pub fn of_spare(root: &Root) -> Option<Update> {
        let spare = root.running.other();
        Update::of(spare, &root.slot(spare))
    }

    /// What it is, as messages say it: `Dukovo 1.2.1 in slot B`, with its
    /// firmware set when it names one.
    #[must_use]
    pub fn describe(&self) -> String {
        let slot = self.slot.letter().to_ascii_uppercase();
        match &self.firmware {
            Some(set) => format!("Dukovo {} with firmware {set} in slot {slot}", self.version),
            None => format!("Dukovo {} in slot {slot}", self.version),
        }
    }

    /// The note's text.
    fn text(&self) -> String {
        let firmware =
            self.firmware.as_ref().map_or_else(String::new, |set| format!("firmware = {set}\n"));
        format!("slot = {}\nversion = {}\n{firmware}", self.slot.letter(), self.version)
    }

    /// What the note's `text` says, if it says a slot and a version.
    fn parse(text: &str) -> Option<Update> {
        let value = |key: &str| {
            text.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix(" = ")).map(str::trim)
        };
        let slot = match value("slot")? {
            "a" => Slot::A,
            "b" => Slot::B,
            _ => return None,
        };
        let version = value("version").filter(|version| !version.is_empty())?.to_string();
        Some(Update { slot, version, firmware: value("firmware").map(str::to_string) })
    }
}

/// The update held, from the note in `folder`; none when there is no note
/// or it says nothing sensible.
#[must_use]
pub fn update(folder: &Path) -> Option<Update> {
    Update::parse(&std::fs::read_to_string(folder.join(UPDATE)).ok()?)
}

/// Leaves the note that `held` waits, whole, in `folder`.
///
/// # Errors
///
/// If the folder or the note cannot be written.
pub fn hold_update(folder: &Path, held: &Update) -> io::Result<()> {
    write(folder, UPDATE, &held.text())
}

/// The version the note `name` in `folder` says waits, if there is one.
#[must_use]
pub fn version(folder: &Path, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(folder.join(name)).ok()?;
    let version = text.trim();
    (!version.is_empty()).then(|| version.to_string())
}

/// Leaves the note `name` in `folder` that the running release's `version`
/// waits, whole.
///
/// # Errors
///
/// If the folder or the note cannot be written.
pub fn hold_version(folder: &Path, name: &str, version: &str) -> io::Result<()> {
    write(folder, name, &format!("{version}\n"))
}

/// Writes the note `name` of `folder`, made first if need be.
fn write(folder: &Path, name: &str, text: &str) -> io::Result<()> {
    std::fs::create_dir_all(folder)?;
    util::replace_whole(&folder.join(name), text, 0o644)
}

/// Removes the note `name` of `folder`, saying whether it was there.
///
/// # Errors
///
/// If it is there and cannot be removed.
pub fn clear(folder: &Path, name: &str) -> io::Result<bool> {
    match std::fs::remove_file(folder.join(name)) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

/// What waits, for `sysupdate status`: each part, or none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Waiting {
    /// A spare slot not offered yet.
    pub update: Option<Update>,
    /// The version of the boot manager that waits.
    pub boot_manager: Option<String>,
    /// The version of Rescue that waits.
    pub rescue: Option<String>,
}

impl Waiting {
    /// What the notes in `folder` say waits.
    #[must_use]
    pub fn read(folder: &Path) -> Waiting {
        Waiting {
            update: update(folder),
            boot_manager: version(folder, BOOT_MANAGER),
            rescue: version(folder, RESCUE),
        }
    }

    /// Whether nothing waits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Waiting::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secureboot::own::testing as fixtures;
    use slots::firmware::Named;

    fn slot_dir(folder: &Path, version: &str, set: Option<&str>) -> std::path::PathBuf {
        let dir = folder.join("@system.b");
        std::fs::create_dir_all(dir.join("startup")).unwrap();
        let about = slots::about::About { version: version.into(), flags: String::new() };
        std::fs::write(dir.join(slots::about::PATH), about.encode()).unwrap();
        let named = set.map(|set| Named { set: set.into(), microcode: None });
        firmware::name(&dir, named.as_ref()).unwrap();
        dir
    }

    #[test]
    fn a_slot_is_what_its_version_and_its_firmware_set_say() {
        let folder = fixtures::scratch("held-of");
        let dir = slot_dir(&folder, "1.2.1", None);
        let plain = Update::of(Slot::B, &dir).unwrap();
        assert_eq!(plain.describe(), "Dukovo 1.2.1 in slot B");
        let dir = slot_dir(&folder, "1.2.1", Some("2026.11.12"));
        let with = Update::of(Slot::B, &dir).unwrap();
        assert_eq!(with.describe(), "Dukovo 1.2.1 with firmware 2026.11.12 in slot B");
        assert_ne!(with, plain);
        assert_eq!(Update::of(Slot::B, &folder.join("nothing")), None);
    }

    #[test]
    fn the_note_of_an_update_reads_back_as_written_and_whole() {
        let folder = fixtures::scratch("held-update");
        assert_eq!(update(&folder), None);
        let held = Update { slot: Slot::B, version: "1.2.1".into(), firmware: None };
        hold_update(&folder, &held).unwrap();
        assert_eq!(update(&folder), Some(held));
        let with =
            Update { slot: Slot::A, version: "1.2.2".into(), firmware: Some("2026.1".into()) };
        hold_update(&folder, &with).unwrap();
        assert_eq!(update(&folder), Some(with));
        assert!(!folder.join("held-update.partial").exists());
        assert!(clear(&folder, UPDATE).unwrap());
        assert!(!clear(&folder, UPDATE).unwrap());
        assert_eq!(update(&folder), None);
    }

    #[test]
    fn a_note_that_says_no_slot_or_no_version_is_no_update() {
        let folder = fixtures::scratch("held-odd");
        for text in ["", "slot = c\nversion = 1\n", "slot = a\n", "slot = a\nversion = \n", "soon"]
        {
            std::fs::write(folder.join(UPDATE), text).unwrap();
            assert_eq!(update(&folder), None, "{text:?}");
        }
    }

    #[test]
    fn what_waits_is_read_from_the_three_notes() {
        let folder = fixtures::scratch("held-waiting");
        assert!(Waiting::read(&folder).is_empty());
        hold_version(&folder, BOOT_MANAGER, "1.2.1").unwrap();
        hold_version(&folder, RESCUE, "1.2.1").unwrap();
        let waiting = Waiting::read(&folder);
        assert_eq!(waiting.boot_manager.as_deref(), Some("1.2.1"));
        assert_eq!(waiting.rescue.as_deref(), Some("1.2.1"));
        assert_eq!(waiting.update, None);
        assert!(!waiting.is_empty());
        std::fs::write(folder.join(RESCUE), "\n").unwrap();
        assert_eq!(version(&folder, RESCUE), None);
    }
}
