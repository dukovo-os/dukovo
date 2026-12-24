// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Host names (Phase 18, radix-host-name(2), ADR 0634): the name and the
//! NIS domain a container's programs see, as Linux's UTS namespaces give
//! them.
//!
//! A program holds one in its SLOT_HOST (radix-startup(2)), where its
//! maker put it or radix-process(2)'s `join` did; `fork` copies the slot
//! and `exec` keeps it, as a Linux child shares its parent's UTS
//! namespace. The Linux table's `uname` gives what the object in that slot
//! holds ([`held`]), and its `sethostname` and `setdomainname` change it
//! with the write right on the slot and CAP_SYS_ADMIN over the user map
//! that owns the name ([`changeable`]). A program that holds none sees the
//! machine's name.
//! `/processes/<n>/hostname` shows the one a process holds.
//!
//! Locking: an object's names are behind one spin lock, held only to copy
//! them in or out; nothing is allocated, copied from or to a program, or
//! locked under it.

use alloc::sync::Arc;

use radix_abi::UserBuffer;
use radix_abi::errors::Kernel;
use radix_abi::host_name::{self as abi, GetArgs, GetResults, LENGTH_MAX, SetArgs};
use radix_abi::process::MakeHostNameArgs;
use radix_abi::startup::SLOT_HOST;
use radix_cap::{ObjectKind, Rights, SlotRef};
use radix_hal::UserMode;
use radix_klog::info;
use radix_linux::magic::Namespace;
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_sync::SpinLock;

use super::linux::namespaces::{admin_over, linked};
use super::methods::{Answer, answer};
use super::objects::{self, Object};
use super::process::ProcessObject;
use super::{Result, UserRef, error};
use crate::Arch;

/// A host name, shared. Its allocator is a reference, so that it is held
/// in 16 bytes.
pub type HostNameRef = Arc<HostName, &'static Kmalloc>;

/// The heap host names are made on.
static RECORDS: Kmalloc = HEAP.with(Flags::MAY_SLEEP);

/// The longest name or domain, in bytes.
const LENGTH: usize = LENGTH_MAX as usize;

/// A host name object.
pub struct HostName {
    names: SpinLock<Names>,
    /// Its id, which a Linux program's `/proc/self/ns/uts` shows.
    id: u64,
}

/// A host name's name and domain, as a copy taken out of its lock.
#[derive(Clone, Copy)]
pub struct Names {
    name: [u8; LENGTH],
    name_len: u8,
    domain: [u8; LENGTH],
    domain_len: u8,
}

impl Names {
    /// Names of `name` and `domain`, which the caller has checked are at
    /// most LENGTH_MAX bytes each.
    pub(crate) fn of(name: &[u8], domain: &[u8]) -> Names {
        let mut names =
            Names { name: [0; LENGTH], name_len: 0, domain: [0; LENGTH], domain_len: 0 };
        names.set_name(name);
        names.set_domain(domain);
        names
    }

    /// The name.
    pub fn name(&self) -> &[u8] {
        &self.name[..usize::from(self.name_len)]
    }

    /// The NIS domain.
    pub fn domain(&self) -> &[u8] {
        &self.domain[..usize::from(self.domain_len)]
    }

    fn set_name(&mut self, name: &[u8]) {
        self.name[..name.len()].copy_from_slice(name);
        // At most LENGTH_MAX, which a byte holds.
        self.name_len = name.len() as u8;
    }

    fn set_domain(&mut self, domain: &[u8]) {
        self.domain[..domain.len()].copy_from_slice(domain);
        // At most LENGTH_MAX, which a byte holds.
        self.domain_len = domain.len() as u8;
    }
}

impl HostName {
    /// Its id, which a Linux program's `/proc/self/ns/uts` shows.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Its name and domain as they are now.
    pub fn names(&self) -> Names {
        *self.names.lock()
    }

    /// Gives it the name `name`, at most LENGTH_MAX bytes.
    pub fn set_name(&self, name: &[u8]) {
        self.names.lock().set_name(name);
    }

    /// Gives it the domain `domain`, at most LENGTH_MAX bytes.
    pub fn set_domain(&self, domain: &[u8]) {
        self.names.lock().set_domain(domain);
    }
}

/// A host name of its own with the names `names`, as a Linux
/// `unshare(CLONE_NEWUTS)` copies the names it leaves.
///
/// # Errors
///
/// no_memory.
pub fn copy(names: Names) -> Result<HostNameRef> {
    let host = HostName { names: SpinLock::new(names), id: super::memberships::next_id() };
    Arc::try_new_in(host, &RECORDS).map_err(|_| error(Kernel::NoMemory))
}

/// The host name `process` holds in its SLOT_HOST, whatever the slot's
/// rights: what its programs' `uname` gives. `None` if the slot holds none.
pub fn held(process: &ProcessObject) -> Option<HostNameRef> {
    match objects::lookup(process.cspace(), SLOT_HOST, ObjectKind::HostName, Rights::NONE) {
        Ok((_, Object::HostName(host))) => Some(host),
        _ => None,
    }
}

/// The host name `process` holds in its SLOT_HOST with the rights of the
/// capability that holds it.
pub fn held_rights(process: &ProcessObject) -> Option<(HostNameRef, Rights)> {
    match objects::lookup(process.cspace(), SLOT_HOST, ObjectKind::HostName, Rights::NONE) {
        Ok((cap, Object::HostName(host))) => Some((host, cap.rights())),
        _ => None,
    }
}

/// The host name in `user`'s SLOT_HOST, if a program in a user map may
/// change it: it holds the write right, and its process has CAP_SYS_ADMIN
/// over the map that owns the name, as Linux asks of a UTS namespace's
/// owner, whatever map the process has entered since. None for a process
/// in no map.
pub fn changeable(user: &UserRef) -> Option<HostNameRef> {
    let held = objects::lookup(user.cspace, SLOT_HOST, ObjectKind::HostName, Rights::WRITE);
    let Ok((_, Object::HostName(host))) = held else { return None };
    let guard = linked(&user.process, Namespace::Uts).guard;
    admin_over(user, guard.as_ref()).then_some(host)
}

/// Copies the caller's `buffer`, at most LENGTH_MAX bytes, into `out`, and
/// returns how many there were.
fn read_name(buffer: UserBuffer, out: &mut [u8; LENGTH]) -> Result<usize> {
    let len = usize::try_from(buffer.len).map_err(|_| error(Kernel::InvalidArgument))?;
    if len > LENGTH {
        return Err(error(Kernel::InvalidArgument));
    }
    if len > 0
        && (!radix_ipc::range::user_bytes(buffer.address, buffer.len)
            || !Arch::copy_from_user(&mut out[..len], buffer.address))
    {
        return Err(error(Kernel::BadAddress));
    }
    Ok(len)
}

/// Copies as much of `bytes` as `buffer` holds to it.
fn write_name(bytes: &[u8], buffer: UserBuffer) -> Result<()> {
    let fit = bytes.len().min(usize::try_from(buffer.len).unwrap_or(usize::MAX));
    if fit > 0
        && (!radix_ipc::range::user_bytes(buffer.address, fit as u64)
            || !Arch::copy_to_user(buffer.address, &bytes[..fit]))
    {
        return Err(error(Kernel::BadAddress));
    }
    Ok(())
}

/// The names a caller's `name` and `domain` buffers give.
fn read_names(name: UserBuffer, domain: UserBuffer) -> Result<Names> {
    let (mut name_bytes, mut domain_bytes) = ([0u8; LENGTH], [0u8; LENGTH]);
    let name_len = read_name(name, &mut name_bytes)?;
    let domain_len = read_name(domain, &mut domain_bytes)?;
    Ok(Names::of(&name_bytes[..name_len], &domain_bytes[..domain_len]))
}

/// radix-process(2)'s `make_host_name`: a host name of the caller's
/// `name` and `domain`, whose capability, with every right, goes in the
/// caller's slot `to`.
#[inline(never)]
pub fn make_in(user: &UserRef, a: &MakeHostNameArgs) -> Result<()> {
    let names = read_names(a.name, a.domain)?;
    let host = HostName { names: SpinLock::new(names), id: super::memberships::next_id() };
    let host = Arc::try_new_in(host, &RECORDS).map_err(|_| error(Kernel::NoMemory))?;
    let kind = ObjectKind::HostName;
    let mut object = Some(Object::HostName(host));
    objects::create(SlotRef::new(user.cspace, a.to), kind, kind.rights(), &mut object, None)?;
    info!("Host names: process {} made one in slot {}", user.process.number(), a.to);
    Ok(())
}

/// The host_name interface, on the capability in `user`'s slot `slot`.
#[inline(never)]
pub fn method(user: &UserRef, slot: u32, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let lookup = |needs| match objects::lookup(user.cspace, slot, ObjectKind::HostName, needs)? {
        (_, Object::HostName(host)) => Ok(host),
        _ => Err(error(Kernel::Gone)),
    };
    match label {
        abi::GET => {
            let a = GetArgs::decode(args)?;
            let names = lookup(Rights::READ)?.names();
            write_name(names.name(), a.name)?;
            write_name(names.domain(), a.domain)?;
            let results = GetResults {
                name_len: u32::from(names.name_len),
                domain_len: u32::from(names.domain_len),
            };
            answer(label, GetResults::WORDS, results.encode())
        }
        abi::SET => {
            let a = SetArgs::decode(args)?;
            let host = lookup(Rights::WRITE)?;
            // A program in a user map changes its container's name by
            // Linux's rule, not by what its slot holds alone.
            if user.process.in_user_map()
                && !changeable(user).is_some_and(|held| Arc::ptr_eq(&held, &host))
            {
                return Err(error(Kernel::NotPermitted));
            }
            let names = read_names(a.name, a.domain)?;
            *host.names.lock() = names;
            answer(label, 0, [0; 8])
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}
