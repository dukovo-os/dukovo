// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the makers of views share (radix-directory(2)): an app's sandbox
//! ([`super::run`]), a child's with less than its app ([`super::less`]), and a
//! box ([`super::boxed`]).
//!
//! Each makes a view of its own and decides what goes into it. Here is how a
//! place is opened with no more rights than it is to have, how a folder that
//! is open already is attached, and which links every view has.
//!
//! A start that fails with "opening" or "attaching" and a path did so here or
//! where its maker names that path.

use std::os::fd::OwnedFd;

use radix_abi::Status;
use radix_abi::capability::{self, Rights};
use radix_abi::directory::{self, OpenFlags};

use crate::sys::{self, SYS};

/// To read, and to copy and pass on, as `fork` and `exec` need: never the
/// bypass right, and never control.
pub(crate) const READ_ONLY: Rights = Rights::READ.union(Rights::COPY).union(Rights::TRANSFER);
/// To change, too.
pub(crate) const GIVEN: Rights = Rights::WRITE.union(READ_ONLY);

/// The links by which a program finds its own descriptors, and where each
/// leads.
pub(crate) const STREAMS: [(&[u8], &[u8]); 4] = [
    (b"devices/stdin", b"/processes/self/fd/0"),
    (b"devices/stdout", b"/processes/self/fd/1"),
    (b"devices/stderr", b"/processes/self/fd/2"),
    (b"devices/fd", b"/processes/self/fd"),
];

/// What a call of the kernel's failed with, after `what` was tried.
pub(crate) fn failed(what: impl Into<String>) -> impl Fn(Status) -> String {
    let what = what.into();
    move |status| format!("{what}: {}", sys::status_name(status.0))
}

/// The links in `folders`, by their paths without the leading slash, so that
/// `/bin/sh` and `/usr/bin/env` lead where they do.
pub(crate) fn links(folders: &[&str]) -> Vec<(String, Vec<u8>)> {
    let mut links = Vec::new();
    for folder in folders {
        let Ok(entries) = std::fs::read_dir(folder) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(target) = std::fs::read_link(&path) else { continue };
            let Some(at) = path.to_str().map(|path| path.trim_start_matches('/')) else { continue };
            links.push((at.to_owned(), target.into_os_string().into_encoded_bytes()));
        }
    }
    links
}

/// Opens `path`, beneath the folder in slot `base`, in slot `to`, a step at a
/// time and through no link: a program that runs already could put one in a
/// folder on the way after the path was looked at. `between` are two empty
/// slots for the folders on the way, which are empty again after it.
///
/// # Errors
///
/// What opening a step fails with.
pub(crate) fn open(
    path: &str,
    rights: Rights,
    base: u32,
    to: u32,
    between: [u32; 2],
) -> Result<(), Status> {
    let folder = std::fs::symlink_metadata(path).is_ok_and(|found| found.is_dir());
    let mut steps = path.split('/').filter(|step| !step.is_empty()).peekable();
    let mut within = base;
    let [mut next, mut spare] = between;
    loop {
        let Some(step) = steps.next() else { return Ok(()) };
        let last = steps.peek().is_none();
        let kind = if last && !folder { OpenFlags::NONE } else { OpenFlags::DIRECTORY };
        let flags = OpenFlags(kind.bits() | OpenFlags::NO_FOLLOW.bits());
        let (to, allowed) = if last { (to, rights) } else { (next, GIVEN) };
        let opened =
            directory::open(&SYS, within, step.as_bytes(), flags, allowed, to, 0).map(drop);
        if within != base {
            let _ = capability::delete(&SYS, within);
        }
        if opened.is_err() || last {
            return opened;
        }
        within = to;
        std::mem::swap(&mut next, &mut spare);
    }
}

/// Attaches `folder`, open already, at `path` of the view in slot `view`, as
/// `has` says. `scratch` and `spare` are empty slots, and empty after it.
///
/// # Errors
///
/// When the kernel refuses, in words.
pub(crate) fn attach_handed(
    view: u32,
    [scratch, spare]: [u32; 2],
    path: &str,
    folder: &OwnedFd,
    has: Has,
) -> Result<(), String> {
    let rights = if has.write { GIVEN } else { READ_ONLY };
    capability::derive(&SYS, sysapi::kernel::slot_of(folder), scratch, rights, 0)
        .map_err(failed(path))?;
    let at = path.trim_start_matches('/').as_bytes();
    let barred = if has.sockets { Ok(()) } else { sys::bar_sockets(scratch, spare) };
    let attached = barred.and_then(|()| directory::attach(&SYS, view, at, scratch, false));
    let _ = capability::delete(&SYS, scratch);
    attached.map_err(failed(format!("attaching {path}")))
}

/// Attaches `folder`, open already, at `path` of the view in slot `view` whose
/// program runs: to be changed, and without the sockets in it. Each slot that
/// this takes is a descriptor of its own, as other threads open files
/// meanwhile.
///
/// # Errors
///
/// When the kernel refuses, in words.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub(crate) fn attach_later(view: u32, path: &str, folder: &OwnedFd) -> Result<(), String> {
    use sysapi::kernel::{narrowed, new_descriptor, slot_of};
    let given = narrowed(folder, GIVEN).map_err(failed(path))?;
    let barred = new_descriptor(|to| sys::without_sockets(slot_of(&given), to));
    let barred = barred.map_err(failed(path))?;
    let at = path.trim_start_matches('/').as_bytes();
    directory::attach(&SYS, view, at, slot_of(&barred), false)
        .map_err(failed(format!("attaching {path}")))
}

/// Takes what is attached at `path` out of the view in slot `view`.
///
/// # Errors
///
/// When the kernel refuses, in words.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub(crate) fn detach(view: u32, path: &str) -> Result<(), String> {
    let at = path.trim_start_matches('/').as_bytes();
    directory::detach(&SYS, view, at, false).map_err(failed(format!("detaching {path}")))
}

/// What a program has of a folder in its view.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Has {
    /// To change it. Else it is there to read.
    pub write: bool,
    /// To reach who listens at a socket in it: in the app's own folders
    /// alone, where its programs reach each other.
    pub sockets: bool,
}

impl Has {
    /// To read, without its sockets.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub(crate) const READ: Has = Has { write: false, sockets: false };
    /// All there is, which is for what is the app's own.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub(crate) const OWN: Has = Has { write: true, sockets: true };
}
