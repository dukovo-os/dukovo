// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Encrypted volumes unlocked: each a device of its own named after the
//! one it is on, `sda2-unlocked`, from the key a program worked out
//! (unlock(8)): BitLocker's (ADR 0240), and the encrypted parts that LUKS
//! headers describe (ADR 0976). Locking one takes its device away again
//! and wipes its key.

use alloc::sync::Arc;
use core::fmt::Write;

use radix_abi::Status;
use radix_abi::block as request;
use radix_abi::errors::{File as FileError, Kernel};
use radix_block::{BlockDevice, DeviceRef};
use radix_hal::UserMode;
use radix_klog::info;
use zeroize::Zeroizing;

use super::{DISKS, Entry, Name, Size, UNLOCKED, block_status, for_each_find, in_use, name_of};
use crate::Arch;

/// The name of `device`, and the one it has unlocked; fails with in_use if
/// it is unlocked already, and not_supported if it is itself what an
/// unlocked volume reads as.
fn names(device: &DeviceRef) -> Result<(Name, Name), Status> {
    let Some(name) = name_of(device) else { return Err(Kernel::InvalidArgument.status(0)) };
    let mut unlocked = Name::new();
    if write!(unlocked, "{name}{UNLOCKED}").is_err() || name.as_str().ends_with(UNLOCKED) {
        return Err(Kernel::NotSupported.status(0));
    }
    if for_each_find(|entry| entry.name.as_str() == unlocked.as_str()) {
        return Err(FileError::InUse.status(0));
    }
    Ok((name, unlocked))
}

/// Registers `unlocked` under `name`.
fn register(name: Name, unlocked: impl BlockDevice + 'static) -> Result<(), Status> {
    let device: DeviceRef =
        radix_vfs::mem::arc(unlocked).map_err(|_| Kernel::NoMemory.status(0))?;
    super::register(Entry { name, device, place: None, transport: None, ident: None });
    Ok(())
}

/// What a program passes with a request, `N` bytes that hold a key: wiped
/// once read.
fn asked<const N: usize>(argument: u64) -> Result<Zeroizing<[u8; N]>, Status> {
    let mut asked = Zeroizing::new([0u8; N]);
    if !<Arch as UserMode>::copy_from_user(&mut *asked, argument) {
        return Err(Kernel::BadAddress.status(0));
    }
    Ok(asked)
}

/// The u32 at `at` of `bytes`, which has it.
fn word(bytes: &[u8], at: usize) -> u32 {
    bytes[at..].first_chunk().map_or(0, |bytes| u32::from_le_bytes(*bytes))
}

/// The u64 at `at` of `bytes`, which has it.
fn long(bytes: &[u8], at: usize) -> u64 {
    bytes[at..].first_chunk().map_or(0, |bytes| u64::from_le_bytes(*bytes))
}

/// UNLOCK: unlocks the BitLocker volume on `device` with the method and
/// key at the caller's `argument`, and registers it unlocked, as a device
/// of its own named after `device`'s (ADR 0240).
#[inline(never)]
pub(super) fn unlock(device: &DeviceRef, argument: u64, may_write: bool) -> Result<(), Status> {
    use radix_bitlocker::cipher::Method;
    use radix_bitlocker::device::Unlocked;

    let asked = asked::<{ request::UNLOCK_SIZE as usize }>(argument)?;
    let (method, flags) = (word(&*asked, 0), word(&*asked, 4));
    if flags & !request::UNLOCK_READ_ONLY != 0 {
        return Err(Kernel::InvalidArgument.status(0));
    }
    let read_only = flags & request::UNLOCK_READ_ONLY != 0;
    if !read_only && !may_write {
        return Err(Kernel::MissingRights.status(0));
    }
    let Some(method) = u16::try_from(method).ok().and_then(Method::from_number) else {
        return Err(Kernel::InvalidArgument.status(0));
    };
    let (name, unlocked_name) = names(device)?;
    let key = &asked[8..8 + method.key_bytes()];
    let unlocked = Unlocked::open(device.clone(), method.number(), key, read_only)
        .map_err(bitlocker_status)?;
    let note = match (unlocked.layout().whole(), unlocked.info().read_only) {
        (false, _) => ", read-only: Windows is still encrypting or decrypting it",
        (true, true) => ", read-only",
        (true, false) => "",
    };
    info!(
        "Disk: {unlocked_name}: the BitLocker volume on {name} unlocked, {}, {}{note}",
        method.name(),
        Size(unlocked.info().sectors * radix_block::SECTOR),
    );
    register(unlocked_name, unlocked)
}

/// Why UNLOCK failed, as radix-block(2) has it.
fn bitlocker_status(err: radix_bitlocker::device::OpenError) -> Status {
    use radix_bitlocker::Error;
    use radix_bitlocker::device::OpenError;
    match err {
        OpenError::BitLocker(Error::NotBitLocker) => FileError::UnknownFilesystem.status(0),
        OpenError::BitLocker(Error::NotSupported) => Kernel::NotSupported.status(0),
        OpenError::BitLocker(Error::Damaged) => FileError::Corrupt.status(0),
        OpenError::BitLocker(Error::WrongKey | Error::NoProtector) => {
            Kernel::InvalidArgument.status(1)
        }
        OpenError::Device(err) => block_status(err),
    }
}

/// OPEN_ENCRYPTED: registers the encrypted part of `device` that the
/// caller's `argument` describes, decrypted, as a device of its own named
/// after `device`'s (ADR 0976).
#[inline(never)]
pub(super) fn open_encrypted(
    device: &DeviceRef,
    argument: u64,
    may_write: bool,
) -> Result<(), Status> {
    use radix_block::SECTOR;
    use radix_crypt::device::{Encrypted, Lent, Spec};

    let invalid = || Kernel::InvalidArgument.status(0);
    let asked = asked::<{ request::OPEN_ENCRYPTED_SIZE as usize }>(argument)?;
    let (cipher, flags) = (word(&*asked, 0), word(&*asked, 4));
    let known = request::UNLOCK_READ_ONLY | request::UNLOCK_DISCARDS;
    if cipher != request::CIPHER_AES_XTS || flags & !known != 0 {
        return Err(invalid());
    }
    let read_only = flags & request::UNLOCK_READ_ONLY != 0;
    if !read_only && !may_write {
        return Err(Kernel::MissingRights.status(0));
    }
    if !read_only && device.info().read_only {
        return Err(FileError::ReadOnly.status(0));
    }
    let (start, size) = (long(&*asked, 8), long(&*asked, 16));
    if !start.is_multiple_of(SECTOR) || !size.is_multiple_of(SECTOR) {
        return Err(invalid());
    }
    let spec = Spec {
        start: start / SECTOR,
        sectors: size / SECTOR,
        first: long(&*asked, 24),
        unit: word(&*asked, 32),
        read_only,
        discards: flags & request::UNLOCK_DISCARDS != 0,
    };
    let key = asked[40..].get(..word(&*asked, 36) as usize).ok_or_else(invalid)?;
    let (name, unlocked_name) = names(device)?;
    if in_use(name.as_str()) {
        return Err(FileError::InUse.status(0));
    }
    // Swapping, and a program's own transfers, read and write by frames.
    let lent = Lent { from: Arch::frames_into, in_place: Arch::frames_in_place };
    let unlocked =
        Encrypted::open(device.clone(), spec, key).map_err(encrypted_status)?.with_lent(lent);
    info!(
        "Disk: {unlocked_name}: the encrypted volume on {name} unlocked, AES-XTS {} {}, {}{}",
        key.len() * 4,
        if unlocked.is_fast() { "with the processor's instructions" } else { "in software" },
        Size(unlocked.info().sectors * SECTOR),
        if read_only { ", read-only" } else { "" },
    );
    register(unlocked_name, unlocked)
}

/// Why an encrypted part was not opened, as radix-block(2) has it.
fn encrypted_status(err: radix_crypt::device::OpenError) -> Status {
    use radix_crypt::device::OpenError;
    use radix_crypt::xts::KeyError;
    match err {
        OpenError::NoMemory | OpenError::Key(KeyError::NoMemory) => Kernel::NoMemory.status(0),
        OpenError::Spec | OpenError::Key(KeyError::Length | KeyError::Same) => {
            Kernel::InvalidArgument.status(0)
        }
        OpenError::Record => FileError::Corrupt.status(0),
    }
}

/// OPEN_CONVERTING: as [`open_encrypted`], for a filesystem on `device` that
/// is being encrypted in place (ADR 0982).
#[inline(never)]
pub(super) fn open_converting(
    device: &DeviceRef,
    argument: u64,
    may_write: bool,
) -> Result<(), Status> {
    use radix_block::SECTOR;
    use radix_crypt::convert::Converting;

    let invalid = || Kernel::InvalidArgument.status(0);
    let asked = asked::<{ request::OPEN_CONVERTING_SIZE as usize }>(argument)?;
    let (cipher, flags) = (word(&*asked, 0), word(&*asked, 4));
    if cipher != request::CIPHER_AES_XTS
        || flags & !request::UNLOCK_DISCARDS != 0
        || word(&*asked, 12) != 0
    {
        return Err(invalid());
    }
    if !may_write {
        return Err(Kernel::MissingRights.status(0));
    }
    if device.info().read_only {
        return Err(FileError::ReadOnly.status(0));
    }
    let keys = asked[16..].split_at_checked(64).ok_or_else(invalid)?;
    let key = keys.0.get(..word(&*asked, 8) as usize).ok_or_else(invalid)?;
    let mac_key = keys.1.first_chunk().ok_or_else(invalid)?;
    let (name, unlocked_name) = names(device)?;
    if in_use(name.as_str()) {
        return Err(FileError::InUse.status(0));
    }
    let discards = flags & request::UNLOCK_DISCARDS != 0;
    let unlocked =
        Converting::open(device.clone(), key, mac_key, discards).map_err(encrypted_status)?;
    let record = unlocked.record();
    info!(
        "Disk: {unlocked_name}: the volume on {name} unlocked, AES-XTS {} {}, {}; {} of it to encrypt",
        key.len() * 4,
        if unlocked.is_fast() { "with the processor's instructions" } else { "in software" },
        Size(unlocked.info().sectors * SECTOR),
        Size(record.left()),
    );
    register(unlocked_name, unlocked)
}

/// CONVERT: encrypts the next piece of the filesystem on `device`, at most
/// as many bytes as the u64 at the caller's `argument` says, and puts how
/// far it has come there.
pub(super) fn convert(device: &DeviceRef, argument: u64, may_write: bool) -> Result<(), Status> {
    if !may_write {
        return Err(Kernel::MissingRights.status(0));
    }
    let most = long(&*asked::<8>(argument)?, 0);
    let converted = device.convert(most).map_err(block_status)?;
    let mut answer = [0u8; 16];
    answer[..8].copy_from_slice(&converted.left.to_le_bytes());
    answer[8..].copy_from_slice(&converted.all.to_le_bytes());
    if !<Arch as UserMode>::copy_to_user(argument, &answer) {
        return Err(Kernel::BadAddress.status(0));
    }
    Ok(())
}

/// LOCK: takes the unlocked volume `device` away, once its disk has what
/// was written to it. Its key is wiped as the last reference to it goes,
/// and until then it reads and writes nothing more.
pub(super) fn lock(device: &DeviceRef, may_write: bool) -> Result<(), Status> {
    let Some(name) = name_of(device).filter(|name| name.as_str().ends_with(UNLOCKED)) else {
        return Err(Kernel::InvalidArgument.status(0));
    };
    if !may_write && !device.info().read_only {
        return Err(Kernel::MissingRights.status(0));
    }
    if crate::fs::uses(device) != 0 {
        return Err(FileError::InUse.status(0));
    }
    device.flush().map_err(block_status)?;
    let entry = {
        let mut disks = DISKS.lock();
        let disks = disks.as_mut().ok_or(Kernel::InvalidArgument.status(0))?;
        let at = disks.iter().position(|listed| Arc::ptr_eq(&listed.entry.device, device));
        // Locked by another meanwhile.
        disks.remove(at.ok_or(Kernel::InvalidArgument.status(0))?).entry
    };
    crate::fs::devfs::remove_block(name.as_str());
    entry.device.retire();
    info!("Disk: {name}: locked");
    Ok(())
}
