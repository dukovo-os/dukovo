// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The real [`System`]: each method one call of radix-process(2),
//! radix-directory(2), radix-capability(2) or
//! radix-resource-domain(2), through `radix_abi`'s wrappers.
//!
//! Every object made is put in the slot of a new descriptor
//! (`sysapi::kernel::new_descriptor`), owned here until [`System::close`]
//! or the end of the [`Kernel`]: the C library sees the slot as taken, so
//! nothing it opens meanwhile lands on one, and closing it deletes the
//! capability. Built for another system, every call fails with
//! no_such_syscall, which the host's tests never reach: they use the fake
//! of `tests.rs`.

use std::collections::BTreeMap;
use std::os::fd::OwnedFd;
use std::time::Duration;

use radix_abi::capability::{self, ObjectKind, Rights};
use radix_abi::directory::{self, OpenFlags};
use radix_abi::process::{self, ExecFilterFlags, LimitKind, NamespaceKind, PipeFlags};
use radix_abi::resource_domain::{self, OomClass};
use radix_abi::{Status, startup};
use sysapi::kernel::{io_error, new_descriptor, slot_of};

use super::{Failed, GIVEN, READ_ONLY, System};
use crate::signin::{self, Spares};
use crate::sys::{SYS, status_name};
use crate::util::strip_os_error;

/// The kernel, and the objects made through it.
#[derive(Debug, Default)]
pub struct Kernel {
    held: BTreeMap<u32, OwnedFd>,
}

/// `what` failed with `status`, in the kernel's name for it.
fn failed(what: &str) -> impl Fn(Status) -> Failed + '_ {
    move |status| format!("{what}: {}", status_name(status.0))
}

impl Kernel {
    #[must_use]
    pub fn new() -> Kernel {
        Kernel::default()
    }

    /// Runs `call` with a new descriptor's slot, and keeps what it put
    /// there.
    fn make(
        &mut self,
        what: &str,
        call: impl FnMut(u32) -> Result<(), Status>,
    ) -> Result<u32, Failed> {
        let fd = new_descriptor(call).map_err(failed(what))?;
        Ok(self.hold(fd))
    }

    /// Keeps the capability of a descriptor that came from elsewhere, such
    /// as the view the keeper sends: its slot.
    pub fn hold(&mut self, fd: OwnedFd) -> u32 {
        let slot = slot_of(&fd);
        self.held.insert(slot, fd);
        slot
    }

    /// `process namespace_of`: the number space, user map or host name
    /// that process `pid` (a machine number) is in.
    ///
    /// # Errors
    ///
    /// The kernel's refusal: not_permitted for another person's process.
    pub fn namespace_of(&mut self, pid: u64, kind: NamespaceKind) -> Result<u32, Failed> {
        self.make(&format!("the {kind:?} of process {pid}"), |to| {
            process::namespace_of(&SYS, startup::SLOT_PROCESS, pid, kind, to)
        })
    }

    /// `process process_file` of process `pid`: a descriptor that is
    /// readable once it has ended.
    ///
    /// # Errors
    ///
    /// no_such_process when there is none of that number.
    pub fn process_file(pid: u64) -> Result<OwnedFd, Failed> {
        new_descriptor(|to| {
            process::process_file(&SYS, startup::SLOT_PROCESS, pid, to, PipeFlags::CLOSE_ON_EXEC)
        })
        .map_err(failed(&format!("process {pid}")))
    }

    /// Whether process `pid` is there and has not ended.
    #[must_use]
    pub fn alive(pid: u64) -> bool {
        pid != 0
            && Kernel::process_file(pid).is_ok_and(|ended| {
                !sysapi::poll::wait_readable(&ended, Duration::ZERO).unwrap_or(true)
            })
    }

    /// The machine numbers of the processes in `domain` and the domains
    /// below it, from its `/processes` (`resource_domain processes`).
    ///
    /// # Errors
    ///
    /// When the folder cannot be had or read.
    pub fn domain_processes(domain: u32) -> Result<Vec<u64>, Failed> {
        let folder = new_descriptor(|to| resource_domain::processes(&SYS, domain, to))
            .map_err(failed("the domain's processes"))?;
        let names = sysapi::dir::Dir::from(folder)
            .names()
            .map_err(|error| format!("the domain's processes: {}", strip_os_error(&error)))?;
        Ok(names.iter().filter_map(|name| name.parse().ok()).collect())
    }
}

/// A path as `directory open` takes it: relative to the capability.
fn relative(path: &str) -> &[u8] {
    path.trim_start_matches('/').as_bytes()
}

impl System for Kernel {
    fn create_domain(
        &mut self,
        parent: u32,
        name: &str,
        weight: u32,
        limit_pages: u64,
    ) -> Result<u32, Failed> {
        self.make(&format!("making the domain {name}"), |to| {
            resource_domain::create(
                &SYS,
                parent,
                name.as_bytes(),
                weight,
                limit_pages,
                OomClass::App,
                to,
            )
        })
    }

    fn set_threads(&mut self, domain: u32, limit: u32) -> Result<(), Failed> {
        resource_domain::set_threads(&SYS, domain, limit).map_err(failed("its thread limit"))
    }

    fn set_io(&mut self, domain: u32, weight: u32, rates: [u64; 4]) -> Result<(), Failed> {
        let [read_bps, write_bps, read_iops, write_iops] = rates;
        resource_domain::set_io(&SYS, domain, weight, read_bps, write_bps, read_iops, write_iops)
            .map_err(failed("its disk weight and rates"))
    }

    fn processes(&mut self, domain: u32) -> Result<u32, Failed> {
        self.make("its processes", |to| resource_domain::processes(&SYS, domain, to))
    }

    fn make_number_space(&mut self) -> Result<u32, Failed> {
        self.make("making its number space", |to| {
            process::make_number_space(&SYS, startup::SLOT_PROCESS, to)
        })
    }

    fn make_user_map(&mut self, users: &[u8], groups: &[u8]) -> Result<u32, Failed> {
        self.make("making its user map", |to| {
            process::make_user_map(&SYS, startup::SLOT_PROCESS, users, groups, to)
        })
    }

    fn make_host_name(&mut self, name: &str, domain: &str) -> Result<u32, Failed> {
        self.make("making its host name", |to| {
            process::make_host_name(
                &SYS,
                startup::SLOT_PROCESS,
                name.as_bytes(),
                domain.as_bytes(),
                to,
            )
        })
    }

    fn narrow(&mut self, slot: u32, rights: Rights) -> Result<u32, Failed> {
        // What is not held cannot be given: a root without the write right
        // stays without it.
        let held = capability::info(&SYS, slot).map_err(failed("narrowing a capability"))?.rights;
        let narrowed = Rights(held.bits() & rights.bits());
        self.make("narrowing a capability", |to| capability::derive(&SYS, slot, to, narrowed, 0))
    }

    fn map_owners(&mut self, tree: u32, map: u32) -> Result<u32, Failed> {
        self.make("mapping the owners", |to| directory::map_owners(&SYS, tree, map, to))
    }

    fn memory_filesystem(&mut self, of: u32) -> Result<u32, Failed> {
        self.make("making a memory filesystem", |to| directory::memory_filesystem(&SYS, of, to))
    }

    fn open(&mut self, from: u32, path: &str, folder: bool, write: bool) -> Result<u32, Failed> {
        let flags = if folder {
            OpenFlags(OpenFlags::DIRECTORY.bits() | OpenFlags::NO_FOLLOW.bits())
        } else {
            OpenFlags::NO_FOLLOW
        };
        let rights = if write { GIVEN } else { READ_ONLY };
        // The root folder itself has no name to open by.
        let relative = if relative(path).is_empty() { b".".as_slice() } else { relative(path) };
        self.make(&format!("opening {path}"), |to| {
            directory::open(&SYS, from, relative, flags, rights, to, 0).map(drop)
        })
    }

    fn open_program(&mut self, from: u32, path: &str) -> Result<Option<u32>, Failed> {
        let opened = new_descriptor(|to| {
            directory::open(&SYS, from, relative(path), OpenFlags(0), READ_ONLY, to, 0).map(drop)
        });
        let fd = match opened {
            Ok(fd) => fd,
            Err(status) => {
                let errno = io_error(status).raw_os_error();
                return if matches!(errno, Some(libc::ENOENT | libc::ENOTDIR)) {
                    Ok(None)
                } else {
                    Err(failed(path)(status))
                };
            }
        };
        let slot = slot_of(&fd);
        if capability::info(&SYS, slot).is_ok_and(|info| info.kind == ObjectKind::Directory) {
            return Ok(None);
        }
        self.held.insert(slot, fd);
        Ok(Some(slot))
    }

    fn make_endpoint(&mut self) -> Result<u32, Failed> {
        self.make("making linuxd's endpoint", |to| {
            process::create(&SYS, startup::SLOT_PROCESS, ObjectKind::Endpoint, 0, to)
        })
    }

    fn serve_fuse(&mut self, connection: u32) -> Result<u32, Failed> {
        self.make("serving linuxd's filesystem", |to| {
            directory::serve_fuse(&SYS, startup::SLOT_ROOT, connection, to)
        })
    }

    fn make_view(&mut self, of: u32) -> Result<u32, Failed> {
        self.make("making a view", |to| directory::make_view(&SYS, of, to))
    }

    fn attach(&mut self, view: u32, at: &str, what: u32) -> Result<(), Failed> {
        directory::attach(&SYS, view, at.as_bytes(), what)
            .map_err(failed(&format!("attaching /{at}")))
    }

    fn attach_names(
        &mut self,
        view: u32,
        at: &str,
        what: u32,
        names: &[String],
    ) -> Result<(), Failed> {
        let list: Vec<u8> =
            names.iter().flat_map(|name| name.as_bytes().iter().copied().chain([0])).collect();
        directory::attach_names(&SYS, view, at.as_bytes(), what, &list)
            .map_err(failed(&format!("attaching /{at}")))
    }

    fn attach_link(&mut self, view: u32, at: &str, target: &str) -> Result<(), Failed> {
        directory::attach_link(&SYS, view, at.as_bytes(), target.as_bytes())
            .map_err(failed(&format!("linking /{at}")))
    }

    fn create_process(&mut self) -> Result<u32, Failed> {
        self.make("making a process", |to| {
            process::create(&SYS, startup::SLOT_PROCESS, ObjectKind::Process, signin::SLOTS, to)
        })
    }

    fn create_process_in(&mut self, domain: u32) -> Result<u32, Failed> {
        self.make("making a process in the domain", |to| {
            resource_domain::create_process(&SYS, domain, signin::SLOTS, to)
        })
    }

    fn join(&mut self, child: u32, what: u32) -> Result<(), Failed> {
        process::join(&SYS, startup::SLOT_PROCESS, child, what).map_err(failed("joining it"))
    }

    fn exec_filter(
        &mut self,
        child: u32,
        program: &[u8],
        flags: ExecFilterFlags,
    ) -> Result<(), Failed> {
        process::exec_filter(&SYS, startup::SLOT_PROCESS, child, program, flags)
            .map_err(failed("its seccomp filter"))
    }

    fn set_credentials(&mut self, child: u32, block: &[u8]) -> Result<(), Failed> {
        process::set_credentials(&SYS, startup::SLOT_PROCESS, child, block)
            .map_err(failed("its user, groups and capabilities"))
    }

    fn start_limit(
        &mut self,
        child: u32,
        kind: LimitKind,
        soft: u64,
        hard: u64,
    ) -> Result<(), Failed> {
        process::start_limit(&SYS, child, kind, soft, hard)
            .map_err(failed(&format!("its limit {kind:?}")))
    }

    fn share(&mut self, child: u32, from: u32, to: u32, rights: Rights) -> Result<(), Failed> {
        process::share(&SYS, child, from, to, rights, 0)
            .map_err(failed(&format!("giving it slot {to}")))
    }

    fn give_network(&mut self, child: u32) -> Result<(), Failed> {
        let scratch = Spares::new(1).map_err(|e| format!("its network: {}", strip_os_error(&e)))?;
        signin::give_network(child, scratch.slot(0), true).map_err(failed("its network"))
    }

    fn give_jit(&mut self, child: u32) -> Result<(), Failed> {
        signin::give_jit(child).map_err(failed("memory.jit"))
    }

    fn number(&mut self, child: u32) -> Result<u64, Failed> {
        process::info(&SYS, child).map(|info| info.number).map_err(failed("its number"))
    }

    fn exec(&mut self, child: u32, program: u32, block: &[u8]) -> Result<(), Failed> {
        process::exec(&SYS, child, program, block).map_err(|status| {
            // As runc words an exec that failed: "permission denied".
            let words = strip_os_error(&io_error(status));
            let mut chars = words.chars();
            chars.next().map_or(words.clone(), |c| c.to_lowercase().chain(chars).collect())
        })
    }

    fn stop(&mut self, domain: u32) {
        // Nothing may be running in it yet.
        let _ = resource_domain::stop(&SYS, domain);
    }

    fn close(&mut self, slot: u32) {
        self.held.remove(&slot);
    }
}
