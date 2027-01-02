// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The C library and the kernel's own calls, behind safe functions (ADR
//! 0730). Every program of Dukovo's on Rust's standard library forbids
//! `unsafe` code, and calls what the standard library does not offer
//! through this crate: signals, terminals, descriptors passed over a
//! socket, a fork, folders reached without following links, the accounts'
//! entries, local time, the C library's patterns, what is mounted where, a
//! driver's card, the BMC's interface, a service offered on the local
//! networks through discoverd(8), mapped memory and accesses a test needs
//! to happen, memory shared with the kernel by a file, the kernel's own
//! interface, who connected to a local socket and who started it, the
//! sockets of a network space the program holds, the descriptor numbers a
//! shell keeps, the desktop a person is signed in to, jobs that borrow from
//! the thread that waits for them, files and folders that change, a daemon's
//! wait for its signals, the devices and who is at the screen, what an
//! app says of itself in its trace, a child with less than its app, and on
//! Linux what the lab's Linux programs need. It is the one place in user
//! space, beside the runtime, where such a call is written, so it is where a
//! review of how a program meets the system starts.
//!
//! Each function takes descriptors as `AsFd` and gives new ones as
//! `OwnedFd`, never as numbers, so that a program cannot close or use a
//! descriptor it does not hold; [`numbered`] alone takes numbers, and
//! only ones its table holds. Each opens what it opens with
//! close-on-exec, as the standard library does: [`fd::handed_down`]
//! relies on it. A call that fails returns the C library's errno as an
//! `io::Error`.
//!
//! The crate builds for the build machine too, where the unit tests of
//! the programs run: there it calls Linux's C library, and the kernel's
//! own calls fail with no_such_syscall. On macOS and Windows it holds
//! only the few calls that previewing an app there needs.

#[cfg(not(any(target_os = "linux", target_os = "radix")))]
mod elsewhere;

pub mod alloc_count;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod alloc_limit;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod alone;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod at_screen;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod cards;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod clock;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod deadline;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod desktop;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod device;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod device_changes;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod dir;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod discovery;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod domain;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod fd;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod firmware;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod fs;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod ipmi;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod kernel;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod less;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod lineage;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod marks;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod memory;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod mounts;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod net;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod numbered;
pub mod output;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod pattern;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod poll;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod process;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod prompt;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod random;
pub mod scope;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod serial_console;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod signal;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod space;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod subvolume;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod system;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod terminal;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod text;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod time;
pub mod tree_change;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod users;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod volatile;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod wake;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod walls;
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub mod watch;

#[cfg(not(any(target_os = "linux", target_os = "radix")))]
pub use elsewhere::{memory, random, time};

#[cfg(any(target_os = "linux", target_os = "radix"))]
use std::ffi::CString;
#[cfg(any(target_os = "linux", target_os = "radix"))]
use std::io;
#[cfg(any(target_os = "linux", target_os = "radix"))]
use std::os::unix::ffi::OsStrExt;
#[cfg(any(target_os = "linux", target_os = "radix"))]
use std::path::Path;

/// A process's number, as the C library gives it.
#[cfg(any(target_os = "linux", target_os = "radix"))]
pub type Pid = libc::pid_t;

/// The result of a C library call that returns -1 and sets errno when it
/// fails.
#[cfg(any(target_os = "linux", target_os = "radix"))]
fn checked(result: libc::c_int) -> io::Result<libc::c_int> {
    if result == -1 { Err(io::Error::last_os_error()) } else { Ok(result) }
}

/// An error's text without Rust's " (os error N)".
#[cfg(any(target_os = "linux", target_os = "radix"))]
#[must_use]
pub fn strip_os_error(error: &io::Error) -> String {
    let text = error.to_string();
    match text.find(" (os error ") {
        Some(at) => text[..at].to_string(),
        None => text,
    }
}

/// `path` as the C string the C library takes. A path with a NUL byte
/// names no file, and is refused as the standard library refuses it.
#[cfg(any(target_os = "linux", target_os = "radix"))]
fn c_path(path: &Path) -> io::Result<CString> {
    c_string(path.as_os_str().as_bytes())
}

/// `bytes` as a C string; bytes with a NUL in them are refused.
#[cfg(any(target_os = "linux", target_os = "radix"))]
fn c_string(bytes: &[u8]) -> io::Result<CString> {
    CString::new(bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "a name or path holds a NUL byte"))
}

/// The bytes of the C string at the start of `field`, a fixed array of the
/// C library's (`utsname`'s names), up to its NUL or its end.
#[cfg(any(target_os = "linux", target_os = "radix"))]
fn field_bytes(field: &[libc::c_char]) -> Vec<u8> {
    // c_char is i8 on x86-64: each is a byte of the name, taken as it is.
    field.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect()
}
