// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A root on an encrypted disk (ADR 0978): Spark runs unlock-root(8)
//! before it mounts any disk, if one holds LUKS2 at all, and keeps on the
//! root what that program could not, as the root was still locked. What
//! opens a disk is that program's alone.

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use libradix::abi::block;
use libradix::abi::capability::Rights;
use libradix::abi::directory::{FileKind, OpenFlags};
use libradix::abi::startup::SLOT_RANDOM;
use libradix::abi::{file, random};
use radix_rt::fs::Dir;
use radix_rt::{SYS, println};

use crate::supervisor::Program;
use crate::{Given, run_posix};

/// The program, in the startup archive.
const UNLOCKER: &str = "/system/commands/unlock-root";

/// How a LUKS2 header starts: its magic and its version.
const LUKS2: &[u8; 8] = b"LUKS\xba\xbe\x00\x02";

/// What the kernel puts after the name of a device for the one that what is
/// encrypted on it has once it is unlocked.
pub const UNLOCKED: &str = "-unlocked";

/// Where the unlocker leaves the machine's own key when it made one, and
/// where the root has it (encrypt(8)).
const HANDED: &str = "tmp/unlock-root";
const KEPT: &str = "system/state/encryption";
const KEY: &str = "machine.key";

/// The bytes of a page, and of a unit of the encrypted swap.
const PAGE: usize = 4096;

/// Where the encrypted swap starts on its partition, whose own swap header
/// before it says what the partition is for, and keeps its name.
const SWAP_START: u64 = 1 << 20;

/// Opens the disks of an encrypted root, which may take as long as whoever
/// is asked for the passphrase does. With no LUKS2 on any disk it costs a
/// read of each.
pub fn unlock(root: &Dir) {
    if !any_luks2(root) {
        return;
    }
    let given = Given { network: None, names: None, firewall: None, jit: None };
    match run_posix(root, UNLOCKER, &[UNLOCKER], given) {
        Ok(program) => {
            if let Err(why) = Program::finish(program) {
                println!("spark: {UNLOCKER} {why}");
            }
        }
        Err(why) => println!("spark: cannot unlock the disks: {why}"),
    }
}

/// Whether a disk or partition starts as LUKS2 does.
fn any_luks2(root: &Dir) -> bool {
    let devices = match root.open_dir("devices", Rights::READ).and_then(|dir| dir.entries()) {
        Ok(devices) => devices,
        Err(err) => {
            println!("spark: cannot list /devices to unlock one: {err}");
            return false;
        }
    };
    let mut block = vec![0u8; PAGE];
    devices.iter().filter(|entry| entry.kind == FileKind::BlockDevice).any(|entry| {
        root.open(&format!("devices/{}", entry.name), OpenFlags::NONE, Rights::READ)
            .and_then(|device| device.read_at(0, &mut block))
            .is_ok_and(|read| read == PAGE && block.starts_with(LUKS2))
    })
}

/// Whether what is encrypted on `name` is unlocked, as another of
/// `devices`: that is what is mounted then.
pub fn is_unlocked(devices: &[String], name: &str) -> bool {
    devices.iter().any(|other| other.strip_suffix(UNLOCKED) == Some(name))
}

/// Puts the machine's own key on the root, if the unlocker made one, for
/// root alone. Once the root has it, it is nowhere else but in the kernel.
pub fn keep_machine_key(root: &Dir) {
    let handed = format!("{HANDED}/{KEY}");
    let Ok(key) = root.read_file(&handed) else { return };
    let keep = || {
        if root.stat(KEPT).is_err() {
            root.make_dir(KEPT)?;
        }
        root.set_access(KEPT, None, None, Some(0o700))?;
        // Nothing else runs yet that could read it before it is narrowed.
        let new = format!("{KEPT}/{KEY}.new");
        root.write_file(&new, &key)?;
        root.set_access(&new, None, None, Some(0o600))?;
        root.open_read(&new)?.sync()?;
        root.rename(&new, root, &format!("{KEPT}/{KEY}"))
    };
    match keep() {
        Ok(()) => println!("spark: kept the key with which updates unlock this computer"),
        Err(err) => println!("spark: cannot keep the machine's key in /{KEPT}: {err}"),
    }
    if let Err(err) = root.remove(&handed).and_then(|()| root.remove(HANDED)) {
        println!("spark: cannot remove /{handed}: {err}");
    }
}

/// Opens the swap partition `name` with a key that nobody knows and that
/// goes with this start, so that no memory is ever on the disk in the
/// clear, and makes an empty swap area in it. Returns that one's name.
pub fn open_swap(root: &Dir, name: &str) -> Result<String, String> {
    let sectors = root.read_file(&format!("kernel/block/{name}/size")).ok();
    let sectors: Option<u64> = sectors.and_then(|size| {
        core::str::from_utf8(&size).ok().and_then(|size| size.trim().parse().ok())
    });
    let room = sectors.unwrap_or(0).saturating_mul(512).saturating_sub(SWAP_START);
    let length = room - room % PAGE as u64;
    let last_page = u32::try_from(length / PAGE as u64).unwrap_or(u32::MAX).saturating_sub(1);
    if last_page == 0 {
        return Err("it is too small to encrypt".into());
    }
    let key = random::words(&SYS, SLOT_RANDOM)
        .map_err(|status| format!("there is no random key for it ({:#x})", status.0))?;
    let mut value = Vec::with_capacity(block::OPEN_ENCRYPTED_SIZE as usize);
    for word in [block::CIPHER_AES_XTS, block::UNLOCK_DISCARDS] {
        value.extend_from_slice(&word.to_le_bytes());
    }
    for word in [SWAP_START, length, 0] {
        value.extend_from_slice(&word.to_le_bytes());
    }
    for word in [PAGE as u32, 64] {
        value.extend_from_slice(&word.to_le_bytes());
    }
    for word in key.words {
        value.extend_from_slice(&word.to_le_bytes());
    }
    let rights = Rights::READ.union(Rights::WRITE);
    let device = root
        .open(&format!("devices/{name}"), OpenFlags::NONE, rights)
        .map_err(|err| format!("cannot open it: {err}"))?;
    let address = value.as_mut_ptr() as u64;
    let opened = file::control(
        &SYS,
        device.slot(),
        block::OPEN_ENCRYPTED,
        address,
        address,
        value.len() as u64,
    );
    opened.map_err(|status| format!("the kernel did not encrypt it ({:#x})", status.0))?;

    let opened = format!("{name}{UNLOCKED}");
    // As mkswap(8) makes one: version 1, its last page, and no bad pages.
    let mut header = vec![0u8; PAGE];
    header[1024..1028].copy_from_slice(&1u32.to_le_bytes());
    header[1028..1032].copy_from_slice(&last_page.to_le_bytes());
    header[PAGE - crate::swap::MAGIC.len()..].copy_from_slice(crate::swap::MAGIC);
    root.open(&format!("devices/{opened}"), OpenFlags::NONE, rights)
        .and_then(|area| area.write_all_at(0, &header))
        .map_err(|err| format!("cannot write to it once encrypted: {err}"))?;
    Ok(opened)
}
