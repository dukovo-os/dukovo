// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One forwarded call, and what linuxd may do to the process that made it
//! (radix-linux-call(2), ADR 0618).
//!
//! The kernel gives each forwarded call a capability of its own, which
//! reaches the calling process until the call has its answer: its memory,
//! to read and write, and its descriptors, to give and to take. The
//! handlers of the calls work through [`Process`], so that the host's
//! tests run them against [`Fake`], a process in memory.

use std::sync::Arc;

use radix_abi::capability::{self, ObjectKind};
use radix_abi::errors::Kernel;
use radix_abi::file::{self, SocketOption};
use radix_abi::linux_call::{self, GiveFlags};
use radix_abi::{number_space, process, startup};

use crate::netlink::space::{KernelSpace, Space};
use crate::serve::CONNECTION;
use crate::sys::{SYS, errno_of};

/// What a handler answers: Linux's result, or the errno it fails with.
pub type Answer = Result<i64, i32>;

/// Who made a call: the process's and thread's numbers, and whether it is
/// root.
///
/// linuxd runs in the machine's number space, so `process` and `thread`
/// are machine numbers. A container's linuxd shows and takes only the
/// numbers of the container's space, `local_process` and `local_thread`
/// (radix-number-space(2)); outside a container they are the same
/// numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Who {
    /// The process's machine number.
    pub process: u64,
    /// The thread's machine number.
    pub thread: u64,
    /// The process's number in the container's space; 0 if it has none.
    pub local_process: u64,
    /// The thread's number in the container's space; 0 if it has none.
    pub local_thread: u64,
    /// Whether it acts for the machine's root and is in no container, as
    /// Linux's `capable` asks: no process in a container's user map has a
    /// capability over the machine, whoever's container it is.
    pub root: bool,
}

/// The process that made a call, as far as the call reaches it.
pub trait Process {
    /// Who made the call.
    fn who(&self) -> Who;

    /// Fills `buffer` from the caller's memory at `address`; EFAULT where
    /// it cannot be read.
    fn read(&mut self, address: u64, buffer: &mut [u8]) -> Result<(), i32>;

    /// Writes `bytes` to the caller's memory at `address`; EFAULT where
    /// it cannot be written.
    fn write(&mut self, address: u64, bytes: &[u8]) -> Result<(), i32>;

    /// The NUL-terminated string at `address`, without its NUL, of at
    /// most `max` bytes before it: ENAMETOOLONG if longer, EFAULT where it
    /// cannot be read.
    fn read_string(&mut self, address: u64, max: usize) -> Result<Vec<u8>, i32>;

    /// Gives the caller the capability in linuxd's slot `slot` as its
    /// lowest free descriptor, closed on exec if `cloexec`; returns the
    /// descriptor, or EMFILE.
    fn give(&mut self, slot: u32, cloexec: bool) -> Result<i32, i32>;

    /// Copies the capability of the caller's descriptor `fd` into
    /// linuxd's slot `slot`, and says what kind of object it is: EBADF if
    /// the descriptor is not open.
    fn take(&mut self, fd: i32, slot: u32) -> Result<ObjectKind, i32>;

    /// The node number (`st_ino`) of the file of linuxd's own filesystem
    /// that the caller's descriptor `fd` holds: EBADF if it is not open,
    /// ENOTSOCK if it holds anything else, a file that another filesystem
    /// gives the same number included. No filesystem is asked, so that one
    /// that does not answer holds no worker.
    fn node_of(&mut self, fd: i32) -> Result<u64, i32>;

    /// Whether the caller's descriptor `fd` is a socket of the kernel's, a
    /// network socket or a Unix one: EBADF if it is not open. A netlink
    /// socket is a file of linuxd's, which `node_of` finds, and no socket of
    /// the kernel's.
    fn is_kernel_socket(&mut self, fd: i32) -> Result<bool, i32>;

    /// The network space the caller's sockets are made in (ADR 0638), with
    /// the control right only if the caller has CAP_NET_ADMIN in it; none
    /// for a caller in the machine's. Each call holds a descriptor of its
    /// own, which `Netlinks` closes at once for a space it holds already.
    /// EMFILE if linuxd has no descriptor to hold it in.
    fn network_space(&mut self) -> Result<Option<Arc<dyn Space>>, i32>;
}

/// Reads a value of Linux's, laid out as the caller's memory holds it,
/// from `address`.
pub fn read_value<P: Process + ?Sized, const N: usize>(
    process: &mut P,
    address: u64,
) -> Result<[u8; N], i32> {
    let mut bytes = [0u8; N];
    process.read(address, &mut bytes)?;
    Ok(bytes)
}

/// A call the kernel forwarded: its capability, in linuxd's `slot`, and
/// a slot of the worker's own that is empty between uses.
pub struct Call {
    slot: u32,
    scratch: u32,
    who: Who,
}

impl Who {
    /// Who a call's `info` describes, its machine numbers `process` and
    /// `thread`, with the numbers `local` gives them in the container's
    /// space (0 for a number it has none for). `container` is whether linuxd
    /// serves one.
    pub fn of_info(
        call: &linux_call::InfoResults,
        container: bool,
        local: impl Fn(u64) -> Option<u64>,
    ) -> Who {
        Who {
            process: call.machine_process,
            thread: call.machine_thread,
            local_process: local(call.machine_process).unwrap_or(0),
            local_thread: local(call.machine_thread).unwrap_or(0),
            root: call.user == 0 && !container,
        }
    }
}

impl Call {
    /// The call the running thread received and has not answered yet, its
    /// capability taken into `slot`: refused unless the kernel forwarded
    /// it, as a message someone else sent on the endpoint reaches no
    /// process. `scratch` is an empty slot the call may use while it
    /// lasts. `container` is whether linuxd serves a container, whose
    /// number space is in SLOT_NUMBERS: the caller's local numbers are its
    /// numbers there. Returns the call and its number.
    pub fn received(slot: u32, scratch: u32, container: bool) -> Result<(Call, u64), i32> {
        process::forwarded_call(&SYS, startup::SLOT_PROCESS, slot).map_err(errno_of)?;
        let call = match linux_call::info(&SYS, slot) {
            Ok(call) => call,
            Err(status) => {
                let _ = capability::delete(&SYS, slot);
                return Err(errno_of(status));
            }
        };
        let who = Who::of_info(&call, container, |machine| {
            if container {
                number_space::local(&SYS, startup::SLOT_NUMBERS, machine).ok().map(|n| n.number)
            } else {
                Some(machine)
            }
        });
        Ok((Call { slot, scratch, who }, call.number))
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        let _ = capability::delete(&SYS, self.slot);
    }
}

/// The most bytes one method moves.
const STEP: usize = linux_call::COPY_MAX as usize;

/// Whether the object in `slot` is a socket of the kernel's, which is so if
/// it answers radix-file(2)'s `socket_option` for the kind of socket it is:
/// a network socket for `kind`, a Unix socket, which says that it has none,
/// for `unix_kind`. The kernel's table asks the same to tell the two apart
/// (`flavor` of sockets.rs); what refuses both, a file of linuxd's such as
/// a netlink socket among them, is not one.
fn answers_socket_kind(slot: u32) -> bool {
    let ask = |option| file::socket_option(&SYS, slot, option, false, 0);
    match ask(SocketOption::Kind) {
        Ok(_) => true,
        Err(status) if Kernel::from_status(status) == Some(Kernel::NotSupported) => {
            ask(SocketOption::UnixKind).is_ok()
        }
        Err(_) => false,
    }
}

impl Process for Call {
    fn who(&self) -> Who {
        self.who
    }

    fn read(&mut self, address: u64, buffer: &mut [u8]) -> Result<(), i32> {
        let mut at = address;
        for chunk in buffer.chunks_mut(STEP) {
            linux_call::read(&SYS, self.slot, at, chunk).map_err(errno_of)?;
            at = at.checked_add(chunk.len() as u64).ok_or(libc::EFAULT)?;
        }
        Ok(())
    }

    fn write(&mut self, address: u64, bytes: &[u8]) -> Result<(), i32> {
        let mut at = address;
        for chunk in bytes.chunks(STEP) {
            linux_call::write(&SYS, self.slot, at, chunk).map_err(errno_of)?;
            at = at.checked_add(chunk.len() as u64).ok_or(libc::EFAULT)?;
        }
        Ok(())
    }

    fn read_string(&mut self, address: u64, max: usize) -> Result<Vec<u8>, i32> {
        // Room for the NUL, which the kernel looks for within the buffer.
        let mut buffer = vec![0u8; max.min(STEP - 1) + 1];
        let len =
            linux_call::read_string(&SYS, self.slot, address, &mut buffer).map_err(errno_of)?.len;
        buffer.truncate(len as usize);
        Ok(buffer)
    }

    fn give(&mut self, slot: u32, cloexec: bool) -> Result<i32, i32> {
        let flags = if cloexec { GiveFlags::CLOSE_ON_EXEC } else { GiveFlags::NONE };
        match linux_call::give(&SYS, self.slot, slot, 0, flags) {
            Ok(given) => i32::try_from(given.descriptor).map_err(|_| libc::EMFILE),
            Err(status) => match errno_of(status) {
                libc::ENOSPC => Err(libc::EMFILE),
                errno => Err(errno),
            },
        }
    }

    fn take(&mut self, fd: i32, slot: u32) -> Result<ObjectKind, i32> {
        let fd = u32::try_from(fd).map_err(|_| libc::EBADF)?;
        linux_call::take(&SYS, self.slot, fd, slot).map(|taken| taken.kind).map_err(errno_of)
    }

    fn node_of(&mut self, fd: i32) -> Result<u64, i32> {
        let fd = u32::try_from(fd).map_err(|_| libc::EBADF)?;
        let connection = startup::SLOT_FD_BASE + CONNECTION.unsigned_abs();
        match linux_call::served_node(&SYS, self.slot, fd, connection) {
            Ok(found) => Ok(found.node),
            Err(status) => Err(match Kernel::from_status(status) {
                Some(Kernel::WrongKind) => libc::ENOTSOCK,
                Some(Kernel::EmptySlot | Kernel::NoSuchSlot) => libc::EBADF,
                _ => errno_of(status),
            }),
        }
    }

    fn is_kernel_socket(&mut self, fd: i32) -> Result<bool, i32> {
        self.take(fd, self.scratch)?;
        let socket = answers_socket_kind(self.scratch);
        let _ = capability::delete(&SYS, self.scratch);
        Ok(socket)
    }

    fn network_space(&mut self) -> Result<Option<Arc<dyn Space>>, i32> {
        let slot = self.slot;
        // The descriptor holds the capability for as long as the socket
        // does, and the space closes it.
        match sysapi::kernel::new_descriptor(|to| linux_call::network_space(&SYS, slot, to)) {
            Ok(fd) => Ok(Some(Arc::new(KernelSpace::new(fd)?))),
            // The caller is in the machine's network, which has no space.
            Err(status) if Kernel::from_status(status) == Some(Kernel::InvalidArgument) => Ok(None),
            Err(status) if Kernel::from_status(status) == Some(Kernel::NoRoom) => Err(libc::EMFILE),
            Err(status) => Err(errno_of(status)),
        }
    }
}

/// A process in memory, for the host's tests: its memory a list of
/// regions, its descriptors a table of kinds, and what was given to it.
#[cfg(test)]
pub struct Fake {
    /// Who it is.
    pub who: Who,
    /// Its memory: each region's address and bytes.
    pub regions: Vec<(u64, Vec<u8>)>,
    /// Its descriptors, by number: the kind of what each holds, and its
    /// node number if it is a file of linuxd's.
    pub descriptors: std::collections::BTreeMap<i32, (ObjectKind, Option<u64>)>,
    /// What linuxd's slots hold, for `give`, as the descriptors do.
    pub slots: std::collections::BTreeMap<u32, (ObjectKind, Option<u64>)>,
    /// The descriptors that hold a socket of the kernel's, which
    /// `open_socket` makes.
    pub sockets: std::collections::BTreeSet<i32>,
    /// What `network_space` answers: the space its sockets are made in, if
    /// it is in one, or the errno that fails the call.
    pub space: Result<Option<Arc<dyn Space>>, i32>,
}

#[cfg(test)]
impl Fake {
    /// A process of `who` with one region of `len` zeros at `address`.
    pub fn new(who: Who, address: u64, len: usize) -> Fake {
        Fake {
            who,
            regions: vec![(address, vec![0; len])],
            descriptors: std::collections::BTreeMap::new(),
            slots: std::collections::BTreeMap::new(),
            sockets: std::collections::BTreeSet::new(),
            space: Ok(None),
        }
    }

    /// Opens a socket of the kernel's as the lowest free descriptor, and
    /// gives its number, or EMFILE.
    pub fn open_socket(&mut self) -> Result<i32, i32> {
        let fd = (0..).find(|fd| !self.descriptors.contains_key(fd)).ok_or(libc::EMFILE)?;
        self.descriptors.insert(fd, (ObjectKind::File, None));
        self.sockets.insert(fd);
        Ok(fd)
    }

    /// The region and the offset in it of `len` bytes at `address`.
    fn find(&mut self, address: u64, len: usize) -> Result<(&mut Vec<u8>, usize), i32> {
        let end = address.checked_add(len as u64).ok_or(libc::EFAULT)?;
        self.regions
            .iter_mut()
            .find(|(start, bytes)| *start <= address && end <= start + bytes.len() as u64)
            .map(|(start, bytes)| {
                let offset = (address - *start) as usize;
                (bytes, offset)
            })
            .ok_or(libc::EFAULT)
    }
}

#[cfg(test)]
impl Process for Fake {
    fn who(&self) -> Who {
        self.who
    }

    fn read(&mut self, address: u64, buffer: &mut [u8]) -> Result<(), i32> {
        let len = buffer.len();
        let (bytes, at) = self.find(address, len)?;
        buffer.copy_from_slice(&bytes[at..at + len]);
        Ok(())
    }

    fn write(&mut self, address: u64, data: &[u8]) -> Result<(), i32> {
        let (bytes, at) = self.find(address, data.len())?;
        bytes[at..at + data.len()].copy_from_slice(data);
        Ok(())
    }

    fn read_string(&mut self, address: u64, max: usize) -> Result<Vec<u8>, i32> {
        let mut out = Vec::new();
        let mut at = address;
        loop {
            let mut byte = [0u8];
            self.read(at, &mut byte)?;
            if byte[0] == 0 {
                return Ok(out);
            }
            if out.len() == max {
                return Err(libc::ENAMETOOLONG);
            }
            out.push(byte[0]);
            at += 1;
        }
    }

    fn give(&mut self, slot: u32, _cloexec: bool) -> Result<i32, i32> {
        let held = *self.slots.get(&slot).ok_or(libc::EBADF)?;
        let fd = (0..).find(|fd| !self.descriptors.contains_key(fd)).ok_or(libc::EMFILE)?;
        self.descriptors.insert(fd, held);
        Ok(fd)
    }

    fn take(&mut self, fd: i32, slot: u32) -> Result<ObjectKind, i32> {
        let held = *self.descriptors.get(&fd).ok_or(libc::EBADF)?;
        self.slots.insert(slot, held);
        Ok(held.0)
    }

    fn node_of(&mut self, fd: i32) -> Result<u64, i32> {
        match *self.descriptors.get(&fd).ok_or(libc::EBADF)? {
            (ObjectKind::File, Some(node)) => Ok(node),
            _ => Err(libc::ENOTSOCK),
        }
    }

    fn is_kernel_socket(&mut self, fd: i32) -> Result<bool, i32> {
        if !self.descriptors.contains_key(&fd) {
            return Err(libc::EBADF);
        }
        Ok(self.sockets.contains(&fd))
    }

    fn network_space(&mut self) -> Result<Option<Arc<dyn Space>>, i32> {
        self.space.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> linux_call::InfoResults {
        linux_call::InfoResults {
            process: 80001,
            thread: 80003,
            user: 0,
            group: 0,
            number: 39,
            machine_process: 80001,
            machine_thread: 80003,
        }
    }

    #[test]
    fn a_caller_has_its_machine_numbers_and_its_numbers_in_the_container() {
        let local = |machine| match machine {
            80001 => Some(1),
            80003 => Some(3),
            _ => None,
        };
        let who = Who::of_info(&info(), true, local);
        assert_eq!((who.process, who.thread), (80001, 80003));
        assert_eq!((who.local_process, who.local_thread), (1, 3));
    }

    #[test]
    fn a_caller_outside_the_space_has_no_local_numbers() {
        let who = Who::of_info(&info(), true, |_| None);
        assert_eq!((who.process, who.local_process, who.local_thread), (80001, 0, 0));
    }

    #[test]
    fn outside_a_container_the_local_numbers_are_the_machines() {
        let who = Who::of_info(&info(), false, Some);
        assert_eq!((who.local_process, who.local_thread), (80001, 80003));
    }

    #[test]
    fn roots_program_is_root_outside_a_container_and_in_none() {
        assert!(Who::of_info(&info(), false, Some).root);
        assert!(!Who::of_info(&info(), true, |_| Some(1)).root);
        let persons = linux_call::InfoResults { user: 1000, ..info() };
        assert!(!Who::of_info(&persons, false, Some).root);
    }
}
