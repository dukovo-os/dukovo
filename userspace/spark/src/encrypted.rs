// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A root on an encrypted disk (ADR 0978): Spark runs unlock-root(8)
//! before it mounts any disk, if one holds LUKS2 at all, and keeps on the
//! root what that program could not, as the root was still locked. What
//! opens a disk is that program's alone.

use alloc::format;
use alloc::string::String;
use alloc::vec;

use libradix::abi::block;
use libradix::abi::capability::Rights;
use libradix::abi::directory::{FileKind, FilesystemKind, MountFlags, OpenFlags};
use libradix::abi::startup::SLOT_RANDOM;
use libradix::abi::{file, power, random};
use radix_rt::fs::Dir;
use radix_rt::{SYS, println};
use spark_api::swap;

use crate::{Given, NETWORK, POWER, run_posix};

/// The program, in the startup archive.
const UNLOCKER: &str = "/system/commands/unlock-root";

/// Where the startup archive goes for it.
const SYSTEM: &str = "system";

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

/// What the unlocker exits with when somebody pressed the power key instead
/// of typing the passphrase.
const POWER_OFF: u32 = 3;

/// The bytes read of a device to tell whether it starts as LUKS2 does.
const PAGE: usize = 4096;

/// Opens the disks of an encrypted root, which may take as long as whoever
/// is asked for the passphrase does. With no LUKS2 on any disk it costs a
/// read of each. The startup archive, which the program is in, is on
/// `/system` meanwhile, and gone when this returns: the root that was
/// opened is mounted there.
pub fn unlock(root: &Dir) {
    if !any_luks2(root) {
        return;
    }
    if let Err(err) = root.mount(SYSTEM, FilesystemKind::Bootfs, None, MountFlags::READ_ONLY) {
        println!(
            "spark: cannot unlock the disks: cannot mount the startup archive on /{SYSTEM}: {err}"
        );
        return;
    }
    run_unlocker(root);
    if let Err(err) = root.unmount(SYSTEM) {
        println!("spark: cannot unmount the startup archive from /{SYSTEM}: {err}");
    }
}

/// Runs the unlocker to its end. The machine is turned off if the person who
/// is asked presses the power key: no disk is mounted yet.
fn run_unlocker(root: &Dir) {
    // For the key servers the disks may be bound to (ADR 0983).
    let given = Given { network: Some(NETWORK), names: None, firewall: None, jit: None };
    match run_posix(root, UNLOCKER, &[UNLOCKER], given) {
        Ok(program) => match program.finish() {
            Ok(0) => {}
            Ok(POWER_OFF) => {
                println!("spark: turning the computer off, as its power key was pressed");
                if let Err(status) = power::power_off(&SYS, POWER) {
                    println!("spark: it cannot be turned off: {:#x}", status.0);
                }
            }
            Ok(code) => println!("spark: {UNLOCKER} exited with code {code}"),
            Err(why) => println!("spark: {UNLOCKER} {why}"),
        },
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

/// Opens the swap partition `name` with a key that goes with this start,
/// and makes an empty swap area in it ([`spark_api::swap`]). Returns that
/// one's name.
pub fn open_swap(root: &Dir, name: &str) -> Result<String, String> {
    let sectors = root.read_file(&format!("kernel/block/{name}/size")).ok();
    let sectors: Option<u64> = sectors.and_then(|size| {
        core::str::from_utf8(&size).ok().and_then(|size| size.trim().parse().ok())
    });
    let random = random::words(&SYS, SLOT_RANDOM)
        .map_err(|status| format!("there is no random key for it ({:#x})", status.0))?;
    let mut key = [0; 64];
    for (bytes, word) in key.as_chunks_mut::<8>().0.iter_mut().zip(random.words) {
        *bytes = word.to_le_bytes();
    }
    let mut area = swap::encrypted(sectors.unwrap_or(0), &key)
        .ok_or_else(|| String::from("it is too small to encrypt"))?;
    let rights = Rights::READ.union(Rights::WRITE);
    let device = root
        .open(&format!("devices/{name}"), OpenFlags::NONE, rights)
        .map_err(|err| format!("cannot open it: {err}"))?;
    let address = area.request.as_mut_ptr() as u64;
    let opened = file::control(
        &SYS,
        device.slot(),
        block::OPEN_ENCRYPTED,
        address,
        address,
        area.request.len() as u64,
    );
    opened.map_err(|status| format!("the kernel did not encrypt it ({:#x})", status.0))?;

    let opened = format!("{name}{UNLOCKED}");
    // Synced, as the kernel reads the header from the device itself when it
    // turns the area on, past what a cache still holds.
    root.open(&format!("devices/{opened}"), OpenFlags::NONE, rights)
        .and_then(|device| device.write_all_at(0, &area.header).and_then(|()| device.sync()))
        .map_err(|err| format!("cannot write to it once encrypted: {err}"))?;
    Ok(opened)
}
