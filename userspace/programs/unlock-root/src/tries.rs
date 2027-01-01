// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The start's count, on the EFI system partitions beside the root's.
//!
//! The boot menu marks each start as not yet seen through, and takes one of
//! the tries of an update that is being tried (ADR 0451). A computer that
//! waits for its passphrase may be turned off and on any number of times,
//! which says nothing of the system on it. So the mark goes, and the try
//! comes back, before anyone is asked, and both are as the menu left them
//! once the disk is open.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek as _, SeekFrom};
use std::path::Path;

use disk::Device;
use slots::envblock::BLOCK;
use slots::rescue;
use slots::state::{self, COPIES, State};
use sysapi::mounts::disk_of;

use crate::opening::Tries;

/// The type of an EFI system partition, as `/kernel/block` gives it.
const EFI_SYSTEM: [&str; 2] = ["c12a7328-f81f-11d2-ba4b-00a0c93ec93b", "0xef"];

/// What one EFI system partition said before anyone was asked.
struct Before {
    /// The partition's name.
    name: String,
    state: State,
    /// Rescue's count.
    starts: u8,
}

/// The EFI system partitions beside the disks that the root is on.
pub struct OnDisk {
    partitions: Vec<String>,
    before: Vec<Before>,
}

impl OnDisk {
    /// Those on the disks that hold the partitions `members`.
    #[must_use]
    pub fn beside(members: &[String]) -> OnDisk {
        let mut partitions = Vec::new();
        for entry in fs::read_dir("/kernel/block").into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let kind = fs::read_to_string(entry.path().join("parttype")).unwrap_or_default();
            let on_one = members.iter().any(|member| disk_of(member) == disk_of(&name));
            if on_one && EFI_SYSTEM.contains(&kind.trim().to_ascii_lowercase().as_str()) {
                partitions.push(name);
            }
        }
        partitions.sort();
        OnDisk { partitions, before: Vec::new() }
    }
}

impl Tries for OnDisk {
    fn waiting(&mut self) {
        for name in &self.partitions {
            match set_aside(&Partition::named(name)) {
                Ok(Some((state, starts))) => {
                    self.before.push(Before { name: name.clone(), state, starts });
                }
                Ok(None) => {}
                Err(why) => println!("unlock-root: this start counts as one that failed: {why}"),
            }
        }
    }

    fn going_on(&mut self) {
        for before in self.before.drain(..) {
            if let Err(why) = put_back(&Partition::named(&before.name), before.state, before.starts)
            {
                println!("unlock-root: this start is not marked as one to see through: {why}");
            }
        }
    }
}

/// Reads the state of a start that the menu marked, and writes what it was
/// before. `None` if the menu marked none there.
fn set_aside(esp: &Partition) -> Result<Option<(State, u8)>, String> {
    let Some(state) = esp.state()?.filter(|state| state.boot.is_some()) else { return Ok(None) };
    let starts = esp.starts()?;
    esp.write(state.waiting())?;
    // The menu adds to it at the next start only if the last was marked,
    // but a count that is full starts Rescue whatever the mark says.
    esp.write_starts(starts.saturating_sub(1))?;
    Ok(Some((state, starts)))
}

/// Writes the state back as the menu left it.
fn put_back(esp: &Partition, state: State, starts: u8) -> Result<(), String> {
    esp.write_starts(starts)?;
    esp.write(state)
}

/// An EFI system partition, or a file that stands for one.
struct Partition(std::path::PathBuf);

impl Partition {
    fn named(name: &str) -> Partition {
        Partition(Path::new("/devices").join(name))
    }

    fn device(&self, write: bool) -> Result<Device, String> {
        let open = || -> io::Result<Device> {
            let mut file: File = OpenOptions::new().read(true).write(write).open(&self.0)?;
            let len = file.seek(SeekFrom::End(0))?;
            Ok(Device::whole(file, len, sector_of(&self.0)))
        };
        open().map_err(|err| self.named_in(&err.to_string()))
    }

    fn named_in(&self, why: &str) -> String {
        format!("{}: {why}", self.0.display())
    }

    fn read(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        disk::esp::read_file(self.device(false)?, path, BLOCK).map_err(|why| self.named_in(&why))
    }

    fn put(&self, path: &str, bytes: &[u8]) -> Result<(), String> {
        disk::esp::overwrite_file(self.device(true)?, path, bytes)
            .map_err(|why| self.named_in(&why))
    }

    /// The newer of the two copies, and which it is.
    fn newest(&self) -> Result<Option<(State, state::Copy)>, String> {
        let copy = |path| Ok::<_, String>(self.read(path)?.and_then(|bytes| State::decode(&bytes)));
        Ok(state::newest(copy(COPIES[0])?, copy(COPIES[1])?))
    }

    fn state(&self) -> Result<Option<State>, String> {
        Ok(self.newest()?.map(|(state, _)| state))
    }

    /// Writes `state` over the older copy, as the one after the newer.
    fn write(&self, state: State) -> Result<(), String> {
        let Some((newer, copy)) = self.newest()? else { return Ok(()) };
        let next = State { generation: newer.next().generation, ..state };
        self.put(copy.other().path(), &next.encode())
    }

    fn starts(&self) -> Result<u8, String> {
        Ok(self.read(rescue::COUNT)?.and_then(|block| rescue::decode(&block)).unwrap_or(0))
    }

    fn write_starts(&self, starts: u8) -> Result<(), String> {
        if self.starts()? == starts {
            return Ok(());
        }
        self.put(rescue::COUNT, &rescue::encode(starts))
    }
}

/// The bytes of a sector of the partition at `path`.
fn sector_of(path: &Path) -> u32 {
    let name = path.file_name().unwrap_or_default();
    let said = Path::new("/kernel/block").join(name).join("queue/logical_block_size");
    fs::read_to_string(said).ok().and_then(|text| text.trim().parse().ok()).unwrap_or(512)
}

#[cfg(test)]
mod tests {
    use slots::Slot;

    use super::*;

    /// A file that holds a FAT with the slot state `state` and the count
    /// `starts`.
    fn esp(name: &str, state: State, starts: u8) -> Partition {
        let path = std::env::temp_dir().join(format!("unlock-root-{}-{name}", std::process::id()));
        File::create(&path).unwrap().set_len(8 << 20).unwrap();
        let made = std::process::Command::new("mkfs.fat").arg(&path).output().unwrap();
        assert!(made.status.success());
        let esp = Partition(path);
        for copy in COPIES {
            esp.put(copy, &state.encode()).unwrap();
        }
        esp.put(rescue::COUNT, &rescue::encode(starts)).unwrap();
        esp
    }

    #[test]
    fn waiting_gives_the_try_back_and_going_on_takes_it() {
        let menu = State { trying: Some(Slot::B), tries: 2, ..State::installed() }.started();
        let esp = esp("try", menu, 2);
        let (state, starts) = set_aside(&esp).unwrap().unwrap();
        assert_eq!((state, starts), (menu, 2));
        let waiting = esp.state().unwrap().unwrap();
        assert_eq!((waiting.tries, waiting.boot, esp.starts().unwrap()), (2, None, 1));
        // Turned off and on: the menu finds the update with its tries.
        assert_eq!(waiting.starts(), (Slot::B, None));

        put_back(&esp, state, starts).unwrap();
        let now = esp.state().unwrap().unwrap();
        assert_eq!(State { generation: menu.generation, ..now }, menu);
        assert_eq!(esp.starts().unwrap(), 2);
        fs::remove_file(&esp.0).unwrap();
    }

    #[test]
    fn a_start_the_menu_did_not_mark_is_left_alone() {
        let esp = esp("none", State::installed(), 0);
        assert!(set_aside(&esp).unwrap().is_none());
        assert_eq!(esp.state().unwrap(), Some(State::installed()));
        fs::remove_file(&esp.0).unwrap();
        assert!(set_aside(&esp).is_err());
    }
}
