// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `/devices/tpm0`, the TPM for programs, as Linux's `/dev/tpm0` (ADR 0972;
//! radix-abi `tpm` says what it does).
//!
//! The TPM has one buffer (`crate::tpm`): a write copies its command there,
//! and the chip's answer takes its place until the holder has read it. The
//! holder is the first description to write, until it closes. It changes
//! only under the chip's lock; [`HOLDER`] and [`WAITING`] are kept beside
//! it, so that `poll`, `/kernel/tpm/held` and another's write never wait for
//! a command.

use core::any::Any;
use core::sync::atomic::{AtomicUsize, Ordering};

use radix_abi::Status;
use radix_abi::errors::{File, Kernel};
use radix_abi::tpm::{COMMAND_MAX, COMMAND_MIN};
use radix_klog::warn;
use radix_vfs::{Access, In, Kind, Node, NodeRef, Out, Stat, mem, next_id};
use zeroize::Zeroize;

use super::FileObject;
use crate::user::posix::poll::{self, Polled};

/// What polls of the file look at: an answer wakes them.
pub static POLLED: Polled = Polled::new();

/// The address of the description that holds the TPM; 0 while none does.
static HOLDER: AtomicUsize = AtomicUsize::new(0);
/// The bytes of the answer the holder has yet to read.
static WAITING: AtomicUsize = AtomicUsize::new(0);
/// The bytes of the last answer, whose last [`WAITING`] are unread.
static ANSWERED: AtomicUsize = AtomicUsize::new(0);

/// The node, numbered as its id.
pub struct Tpm(pub u64);

impl Node for Tpm {
    // Root's alone: a command can clear the TPM.
    fn access(&self) -> Access {
        Access { owner: 0, group: 0, mode: 0o600 }
    }

    fn stat(&self) -> Stat {
        Stat {
            kind: Kind::CharDevice,
            size: 0,
            allocated: 0,
            id: self.0,
            created: 0,
            modified: 0,
            accessed: 0,
            changed: 0,
            links: 1,
            device: 0,
        }
    }

    fn kind(&self) -> Kind {
        Kind::CharDevice
    }

    // The system calls go to `read` and `write` below, which know the
    // description.
    fn read(&self, _offset: u64, _out: &mut dyn Out) -> radix_vfs::Result<usize> {
        Err(radix_vfs::Error::NotSupported)
    }

    fn write(&self, _offset: u64, _data: &dyn In) -> radix_vfs::Result<usize> {
        Err(radix_vfs::Error::NotSupported)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Puts `tpm0` in `/devices`: a TPM has answered.
pub fn publish() {
    let added = mem::arc(Tpm(next_id()))
        .map_err(radix_vfs::Error::from)
        .and_then(|node| super::devfs::add("tpm0", node));
    if let Err(err) = added {
        warn!("TPM: could not add /devices/tpm0: {err}");
    }
}

/// Whether `node` is `/devices/tpm0`.
pub fn is_tpm(node: &NodeRef) -> bool {
    radix_vfs::downcast::<Tpm>(&**node).is_some()
}

/// Whether a description holds the TPM.
pub fn held() -> bool {
    HOLDER.load(Ordering::Acquire) != 0
}

fn busy() -> Status {
    Kernel::Busy.status(0)
}

/// Whether another description than `me` holds the TPM.
fn anothers(me: usize) -> bool {
    let holder = HOLDER.load(Ordering::Acquire);
    holder != 0 && holder != me
}

/// Sends the command in `data` for `file`, which holds the TPM from now on,
/// and keeps the answer.
///
/// # Errors
///
/// As radix-abi `tpm` says: invalid_argument for what is not one whole
/// command, busy while another holds the TPM, timed_out or io for a TPM that
/// fails, and bad_address for memory the program does not have.
pub fn write(file: &FileObject, data: &dyn In) -> Result<usize, Status> {
    let me = file.address();
    let len = data.len();
    if !(COMMAND_MIN as usize..=COMMAND_MAX as usize).contains(&len) {
        return Err(Kernel::InvalidArgument.status(0));
    }
    // Looked at before the lock too, so that the refusal does not wait for
    // the holder's command.
    if anothers(me) {
        return Err(busy());
    }
    let device = crate::tpm::device().ok_or_else(|| File::NoDevice.status(0))?;
    let mut device = device.lock();
    if anothers(me) {
        return Err(busy());
    }
    WAITING.store(0, Ordering::Release);
    device.buffer.zeroize();
    // The size is checked in the kernel's copy, which the program cannot
    // change any more.
    let copied = data.get(0, &mut device.buffer[..len]).map_err(super::status);
    let size = u32::from_be_bytes([
        device.buffer[2],
        device.buffer[3],
        device.buffer[4],
        device.buffer[5],
    ]);
    if copied.is_err() || size as usize != len {
        device.buffer.zeroize();
        return Err(copied.err().unwrap_or_else(|| Kernel::InvalidArgument.status(0)));
    }
    HOLDER.store(me, Ordering::Release);
    let answered = device.run(len).map_err(|err| {
        warn!("TPM: a program's command got no answer: {err}");
        match err {
            radix_tpm::Error::TimedOut => Kernel::TimedOut.status(0),
            radix_tpm::Error::BadCommand => Kernel::InvalidArgument.status(0),
            _ => File::Io.status(0),
        }
    })?;
    ANSWERED.store(answered, Ordering::Release);
    WAITING.store(answered, Ordering::Release);
    drop(device);
    POLLED.changed();
    Ok(len)
}

/// Gives `file` what it has yet to read of its answer, and wipes what it
/// has read. 0 bytes without one.
///
/// # Errors
///
/// bad_address for memory the program does not have.
pub fn read(file: &FileObject, out: &mut dyn Out) -> Result<usize, Status> {
    if HOLDER.load(Ordering::Acquire) != file.address() {
        return Ok(0);
    }
    let Some(device) = crate::tpm::device() else { return Ok(0) };
    let mut device = device.lock();
    let waiting = WAITING.load(Ordering::Acquire);
    let answered = ANSWERED.load(Ordering::Acquire);
    let start = answered - waiting;
    let n = out.len().min(waiting);
    if n > 0 {
        out.put(0, &device.buffer[start..start + n]).map_err(super::status)?;
        device.buffer[start..start + n].zeroize();
        WAITING.store(waiting - n, Ordering::Release);
    }
    Ok(n)
}

/// What a poll of `file` finds: readable while its answer waits.
pub fn events(file: &FileObject) -> u16 {
    let waiting =
        HOLDER.load(Ordering::Acquire) == file.address() && WAITING.load(Ordering::Acquire) > 0;
    if waiting { poll::READABLE | poll::WRITABLE } else { poll::WRITABLE }
}

/// The description at `file` has gone: if it held the TPM, its answer is
/// wiped and the TPM is free.
pub fn closed(file: &FileObject) {
    if HOLDER.load(Ordering::Acquire) != file.address() {
        return;
    }
    let Some(device) = crate::tpm::device() else { return };
    let mut device = device.lock();
    device.buffer.zeroize();
    WAITING.store(0, Ordering::Release);
    HOLDER.store(0, Ordering::Release);
}
