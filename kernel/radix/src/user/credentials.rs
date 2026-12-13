// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A process's credentials: the name it acts for, which the real gate
//! checks (ADR 0214), and its place in a user map with its Linux
//! credentials there (ADR 0632), in one record.
//!
//! As Linux's `struct cred`, a record never changes once a process has
//! it. It is shared by the processes whose credentials are the same (a
//! child `fork` makes shares its parent's, a process `create` makes its
//! maker's), and a change makes a new record and puts it in place of the
//! old one whole, so a call that copied the pointer (the file calls'
//! [`super::users::Caller`]) keeps the credentials it began with. The
//! record is on the heap: the process object is built on the stack (ADR
//! 0058), and holds a pointer to its record whatever the record comes to
//! hold.
//!
//! The process's lock over the pointer is held only to copy it or to put
//! a new one in place, never across an allocation or a walk:
//! [`change_inside`] makes the new record with no lock held, and puts it
//! in place only if no other change came first.

use alloc::sync::Arc;

use radix_abi::errors::Kernel;
use radix_checkpoint::Writer;
use radix_checkpoint::tags::process as tag;
use radix_linux::credentials::{BLOCK_SIZE, Credentials as Linux};
use radix_linux::errno::{EINVAL, ENOMEM, EPERM};
use radix_mm::{Flags, HEAP, Kmalloc};

use super::names::Identity;
use super::process::ProcessObject;
use super::users::Inside;
use super::{Result, error};

/// A process's credentials, shared. Its allocator is a reference, so that
/// the process object holds it in 16 bytes.
pub type CredentialsRef = Arc<Credentials, &'static Kmalloc>;

/// Writes `process`'s credentials in its user map as its checkpoint
/// record's, as `set_credentials` takes them. A process in no map has
/// none to write: its identity is the one its keeper makes it with.
pub fn save(process: &ProcessObject, writer: &mut Writer<'_>) {
    let now = process.credentials();
    // The identity in the machine's map is the keeper's to give the
    // restored process, as it gave the first.
    let Credentials { identity: _, inside } = &*now;
    // The map is the one the restored process is made in.
    if let Some(Inside { map: _, credentials }) = inside {
        let mut block = [0u8; BLOCK_SIZE];
        credentials.write(&mut block);
        writer.bytes(tag::CREDENTIALS, &block);
    }
}

/// Gives `process`, which has not started, the credentials `block` of
/// its checkpoint record, as `set_credentials` sets another process's:
/// each id in its user map, and the capability sets Linux allows; and no
/// capability outside the bounding set it has, which its keeper gave it
/// from the container's spec before the restore, so that an image gives
/// back none the spec dropped.
///
/// # Errors
///
/// invalid_argument for credentials that do not fit the map, or a
/// process in no map; not_permitted for a capability outside its bounding
/// set; no_memory.
pub fn load(process: &ProcessObject, block: &[u8]) -> Result<()> {
    let block: &[u8; BLOCK_SIZE] = block.try_into().map_err(|_| error(Kernel::InvalidArgument))?;
    let new = Linux::read(block);
    change_inside(process, |inside| {
        if !new.fit(&*inside.map) {
            Err(EINVAL)
        } else if !new.bounded_by(inside.credentials.bounding) {
            Err(EPERM)
        } else {
            Ok(((), new))
        }
    })
    .map_err(|errno| match errno {
        ENOMEM => error(Kernel::NoMemory),
        EPERM => Kernel::NotPermitted.status(tag::CREDENTIALS),
        _ => Kernel::InvalidArgument.status(tag::CREDENTIALS),
    })
}

/// The heap records are made on.
static RECORDS: Kmalloc = HEAP.with(Flags::MAY_SLEEP);

/// The credentials of a process.
pub struct Credentials {
    /// The name it acts for (ADR 0214), which `create` gives a process from
    /// its maker's and radix-names(2)'s `name_process` before it starts.
    pub identity: Identity,
    /// Its place in a user map, which `fork` passes on and `exec` keeps,
    /// changing the Linux credentials there; `None` for a process in none.
    pub inside: Option<Inside>,
}

impl Credentials {
    /// A record of `identity` and `inside`.
    ///
    /// # Errors
    ///
    /// no_memory.
    pub fn record(identity: Identity, inside: Option<Inside>) -> Result<CredentialsRef> {
        Arc::try_new_in(Credentials { identity, inside }, &RECORDS)
            .map_err(|_| error(Kernel::NoMemory))
    }

    /// The credentials of a process `create` makes for a maker with
    /// `maker`'s: the name it acts for and no place in a user map, which
    /// only `fork` passes on. The maker's own record when it is in no map.
    ///
    /// # Errors
    ///
    /// no_memory.
    pub fn of_made(maker: &CredentialsRef) -> Result<CredentialsRef> {
        if maker.inside.is_none() {
            return Ok(maker.clone());
        }
        Credentials::record(maker.identity.clone(), None)
    }
}

/// Changes the Linux credentials of `process` inside its user map to what
/// `change` makes of them, and answers what `change` answers, or the errno
/// it fails with: EINVAL for a process in no map, and ENOMEM with no
/// memory for the new record, as Linux's `prepare_creds` can fail. If
/// another change is put in place while this one is made, `change` is
/// called again with the credentials that change left, so that no change
/// is lost.
pub fn change_inside<T>(
    process: &ProcessObject,
    change: impl Fn(&Inside) -> core::result::Result<(T, Linux), i32>,
) -> core::result::Result<T, i32> {
    loop {
        let now = process.credentials();
        let Some(inside) = &now.inside else { return Err(EINVAL) };
        let (answer, credentials) = change(inside)?;
        if credentials == inside.credentials {
            return Ok(answer);
        }
        let inside = Inside { map: inside.map.clone(), credentials };
        let new = Credentials::record(now.identity.clone(), Some(inside)).map_err(|_| ENOMEM)?;
        if process.replace_credentials(&now, new).is_ok() {
            return Ok(answer);
        }
    }
}
