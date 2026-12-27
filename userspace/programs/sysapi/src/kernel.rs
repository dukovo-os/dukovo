// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The kernel's own interface (radix-ipc(7)), for what the C library does
//! not wrap: `radix_abi`'s wrappers, generated from `abi/*.ridl`, call the
//! kernel through [`SYS`]; [`control`] sends a device a request with a
//! buffer; and [`new_descriptor`] owns a file a call puts in a
//! descriptor's slot. Built for another system (the unit tests run on the
//! build machine), every call fails with no_such_syscall.

use std::io;
use std::os::fd::{AsFd, AsRawFd, IntoRawFd, OwnedFd};

use radix_abi::capability::{self, Rights};
use radix_abi::errors::{File, Kernel};
use radix_abi::{Status, Syscalls, file, startup};

/// The kernel, through the `syscall` instruction.
pub struct Sys;

impl Syscalls for Sys {
    #[cfg(target_os = "radix")]
    #[inline(always)]
    fn syscall(&self, number: u64, args: [u64; 10]) -> (u64, [u64; 10]) {
        let mut r = args;
        let status: u64;
        // SAFETY: the kernel reads only these registers, writes only these
        // and rcx and r11 (declared clobbered), and touches no memory of
        // the program's but the buffers the arguments name, which the
        // wrappers pass from references they hold; it does not use the
        // program's stack.
        unsafe {
            std::arch::asm!(
                "syscall",
                inlateout("rax") number => status,
                inlateout("rdi") r[0],
                inlateout("rsi") r[1],
                inlateout("rdx") r[2],
                inlateout("r10") r[3],
                inlateout("r8") r[4],
                inlateout("r9") r[5],
                inlateout("r12") r[6],
                inlateout("r13") r[7],
                inlateout("r14") r[8],
                inlateout("r15") r[9],
                out("rcx") _,
                out("r11") _,
                options(nostack),
            );
        }
        (status, r)
    }

    #[cfg(not(target_os = "radix"))]
    fn syscall(&self, _number: u64, args: [u64; 10]) -> (u64, [u64; 10]) {
        (Kernel::NoSuchSyscall.status(0).0, args)
    }
}

/// The kernel, for `radix_abi`'s wrappers.
pub static SYS: Sys = Sys;

/// Sends the device open as `fd` its request `request` with `argument`,
/// and `buffer` for it to read or fill (radix-file(2)'s `control`); what
/// each request reads or writes is the device's page's (radix-input(2),
/// radix-framebuffer(2)). Returns the request's result.
///
/// # Errors
///
/// The kernel's status: `file.not_supported` for a request the device does
/// not take; [`io_error`] gives it as an errno.
pub fn control(
    fd: impl AsFd,
    request: u32,
    argument: u64,
    buffer: &mut [u8],
) -> Result<u64, Status> {
    let slot = slot_of(&fd);
    let address = if buffer.is_empty() { 0 } else { buffer.as_mut_ptr() as u64 };
    file::control(&SYS, slot, request, argument, address, buffer.len() as u64)
        .map(|done| done.result)
}

/// The slot of descriptor `fd`'s capability (radix-posix(7)), for a call
/// of `radix_abi`'s on the file it holds. It is only borrowed, since a file
/// that was given away here would be closed before that call.
#[must_use]
pub fn slot_of(fd: &impl AsFd) -> u32 {
    slot_of_number(fd.as_fd().as_raw_fd())
}

/// The null device, which [`new_descriptor`] opens to take the lowest
/// free descriptor.
#[cfg(target_os = "radix")]
const NULL: &str = "/devices/null";
#[cfg(not(target_os = "radix"))]
const NULL: &str = "/dev/null";

/// Runs `call`, a kernel call that puts a new file in the slot it is given
/// (`open_tunnel`, `trace`), with the slot of the lowest free descriptor,
/// and owns the descriptor it made, closed on exec.
///
/// The C library holds the number taken from before the call until the
/// descriptor is closed: the null device is opened in it and its
/// capability deleted, which leaves the slot empty for `call`. Were the
/// number free in the C library's table while the kernel's file is in its
/// slot, the process's next open would be given it, open its file, be
/// refused with `occupied` as it put the file in the slot, and close the
/// file again, which a file that acts on its last close, as linuxd's
/// netlink socket does, does not survive.
///
/// # Errors
///
/// `no_room` when the process can open no more descriptors; what emptying
/// the slot or `call` fails with.
pub fn new_descriptor(call: impl FnOnce(u32) -> Result<(), Status>) -> Result<OwnedFd, Status> {
    in_null_slot(|slot| capability::delete(&SYS, slot), call)
}

/// [`new_descriptor`], with `empty` emptying the null device's slot: the
/// kernel's `delete`, or nothing in the host's tests, whose slots are not
/// the kernel's.
fn in_null_slot(
    empty: impl FnOnce(u32) -> Result<(), Status>,
    call: impl FnOnce(u32) -> Result<(), Status>,
) -> Result<OwnedFd, Status> {
    let null = std::fs::File::open(NULL).map_err(|_| Kernel::NoRoom.status(0))?;
    let fd = OwnedFd::from(null);
    let slot = slot_of(&fd);
    // A slot that could not be emptied still holds the null device, which
    // dropping the descriptor closes.
    empty(slot)?;
    if let Err(status) = call(slot) {
        // The slot is empty: the close gives the number back to the C
        // library, which then answers that the slot had nothing to delete.
        // SAFETY: the number is this descriptor's, closed once, here.
        unsafe { libc::close(fd.into_raw_fd()) };
        return Err(status);
    }
    // SAFETY: fcntl sets the flags of a descriptor held here.
    unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
    Ok(fd)
}

/// A new descriptor of the file `fd` is a descriptor of, whose capability
/// has only `rights` of `fd`'s own: one to give a program that is to name
/// the file and do no more with it. `Rights::COPY` alone is the least a
/// descriptor passed over a socket needs.
///
/// # Errors
///
/// `missing_rights` if `fd`'s capability lacks one of `rights` or may not
/// be copied; `no_room` when the process can open no more descriptors.
pub fn narrowed(fd: impl AsFd, rights: Rights) -> Result<OwnedFd, Status> {
    let from = slot_of(&fd);
    new_descriptor(|to| capability::derive(&SYS, from, to, rights, 0))
}

/// The slot of descriptor number `number`: the capability of a
/// descriptor is in the slot of its number past the base, and a
/// descriptor is never negative.
fn slot_of_number(number: libc::c_int) -> u32 {
    startup::SLOT_FD_BASE + number.unsigned_abs()
}

/// A status from the kernel as an I/O error, with the errno the C library
/// maps it to; EIO for one it has none for.
#[must_use]
pub fn io_error(status: Status) -> io::Error {
    let errno = if let Some(error) = Kernel::from_status(status) {
        error.errno()
    } else if let Some(error) = File::from_status(status) {
        error.errno()
    } else {
        libc::EIO
    };
    io::Error::from_raw_os_error(errno)
}

/// Writes `text` to the kernel log at `priority` (syslog(3)'s facility
/// times 8 plus its level), through the kernel log capability every
/// program starts with (radix-kernel-log(2)), which marks the record with
/// the program's process and thread. It needs no file: a program whose
/// view has no `/devices/kmsg`, as an app's sandbox, writes it too. Text
/// longer than the kernel keeps of one record goes as several.
///
/// # Errors
///
/// The kernel's status, as [`io_error`] gives it; built for another
/// system, always.
pub fn log(priority: u8, text: &str) -> io::Result<()> {
    for record in records(priority, text) {
        radix_abi::syscalls::debug_log(&SYS, startup::SLOT_LOG, record.as_bytes())
            .map_err(io_error)?;
    }
    Ok(())
}

/// The records [`log`] writes `text` as: each `<priority>` and as much of
/// the text as fits the kernel's most, cut between characters.
fn records(priority: u8, text: &str) -> Vec<String> {
    let mark = format!("<{priority}>");
    let room = usize::try_from(radix_abi::kernel_log::WRITE_MAX).unwrap_or(usize::MAX) - mark.len();
    let mut records = Vec::new();
    let mut rest = text;
    loop {
        let mut end = rest.len().min(room);
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        let (piece, after) = rest.split_at(end);
        records.push(format!("{mark}{piece}"));
        rest = after;
        if rest.is_empty() {
            return records;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsRawFd;

    use radix_abi::errors::Kernel;

    use super::{in_null_slot, records, slot_of};

    #[test]
    fn the_number_stays_taken_while_the_call_runs_and_after() {
        let mut during = None;
        let fd = in_null_slot(
            |_| Ok(()),
            |_| {
                during = Some(std::fs::File::open("/dev/null").unwrap());
                Ok(())
            },
        )
        .unwrap();
        let after = std::fs::File::open("/dev/null").unwrap();
        assert_ne!(slot_of(&fd), slot_of(during.as_ref().unwrap()));
        assert_ne!(slot_of(&fd), slot_of(&after));
        // SAFETY: fcntl reads the flags of a descriptor held here.
        let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFD) };
        assert_eq!(flags & libc::FD_CLOEXEC, libc::FD_CLOEXEC);
    }

    #[test]
    fn the_call_is_given_the_slot_it_owns_and_its_failure_is_given() {
        let mut given = None;
        let error = in_null_slot(
            |_| Ok(()),
            |slot| {
                given = Some(slot);
                Err(Kernel::NoSuchSyscall.status(0))
            },
        )
        .unwrap_err();
        assert!(given.is_some_and(|slot| slot >= radix_abi::startup::SLOT_FD_BASE));
        assert_eq!(Kernel::from_status(error), Some(Kernel::NoSuchSyscall));
    }

    #[test]
    fn a_slot_that_cannot_be_emptied_is_not_given_to_the_call() {
        let mut called = false;
        let error = in_null_slot(
            |_| Err(Kernel::NoSuchSyscall.status(0)),
            |_| {
                called = true;
                Ok(())
            },
        )
        .unwrap_err();
        assert!(!called);
        assert_eq!(Kernel::from_status(error), Some(Kernel::NoSuchSyscall));
    }

    #[test]
    fn a_descriptor_s_slot_is_past_the_base() {
        let file = std::fs::File::open("/dev/null").unwrap();
        let number = std::os::fd::AsRawFd::as_raw_fd(&file).unsigned_abs();
        assert_eq!(slot_of(&file), radix_abi::startup::SLOT_FD_BASE + number);
    }

    /// A record holds at most what the kernel keeps of one, so a long
    /// line goes as several, each at its priority, never cutting a
    /// character in two.
    #[test]
    fn a_long_line_goes_to_the_kernel_log_as_records_the_kernel_keeps_whole() {
        let most = usize::try_from(radix_abi::kernel_log::WRITE_MAX).unwrap();
        assert_eq!(records(11, "app: cannot start"), ["<11>app: cannot start"]);
        let long = "\u{e9}".repeat(most);
        let written = records(11, &long);
        assert!(written.iter().all(|r| r.len() <= most && r.starts_with("<11>")));
        let joined: String = written.iter().map(|r| &r["<11>".len()..]).collect();
        assert_eq!(joined, long);
        assert_eq!(records(6, ""), ["<6>"]);
    }
}
