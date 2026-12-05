// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The real [`System`]: each method one call of radix-process(2),
//! radix-directory(2), radix-capability(2), radix-resource-domain(2),
//! radix-network(2) or radix-network-space(2), through `radix_abi`'s
//! wrappers. Every place Hull attaches is locked, so that no process of
//! the container, privileged or not, detaches a mask or a read-only
//! place (ADR 0639).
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
use radix_abi::directory::{self, MakeViewFlags, OpenFlags};
use radix_abi::errors::Kernel as KernelError;
use radix_abi::network;
use radix_abi::network_space::{self, SpaceInfo, SpaceProtocol};
use radix_abi::process::{self, ExecFilterFlags, LimitKind, NamespaceKind, PipeFlags};
use radix_abi::resource_domain::{self, OomClass};
use radix_abi::{Status, number_space, startup};
use sysapi::kernel::{io_error, new_descriptor, slot_of};

use super::{Failed, GIVEN, READ_ONLY, Spaces, System};
use crate::hull::network::{Place, Prefixes};
use crate::hull::plan::{Protocol, Publish};
use crate::hull::stats::{Figures, cpu_time};
use crate::ip::through_slots;
use crate::signin::{self, Spares};
use crate::sys::{SYS, status_name};
use crate::util::strip_os_error;

/// The kernel, and the objects made through it.
#[derive(Debug, Default)]
pub struct Kernel {
    held: BTreeMap<u32, OwnedFd>,
}

/// The most bytes of a process's `status` file that `domain_figures` reads.
const STATUS_MAX: u64 = 1 << 16;

/// What a published port carries, as the kernel names it.
fn protocol(kind: Protocol) -> SpaceProtocol {
    match kind {
        Protocol::Tcp => SpaceProtocol::Tcp,
        Protocol::Udp => SpaceProtocol::Udp,
    }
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

    /// Keeps the capability of a descriptor: its slot.
    fn hold(&mut self, fd: OwnedFd) -> u32 {
        let slot = slot_of(&fd);
        self.held.insert(slot, fd);
        slot
    }

    /// Takes the capability in `slot` out of what the kernel holds, as a
    /// descriptor that closes it when it is dropped: for a program that
    /// keeps a space as long as its sockets.
    pub fn take(&mut self, slot: u32) -> Option<OwnedFd> {
        self.held.remove(&slot)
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
        let names = Kernel::process_names(domain)?;
        Ok(names.iter().filter_map(|name| name.parse().ok()).collect())
    }

    /// The domain's `/processes`, open.
    fn processes_folder(domain: u32) -> Result<sysapi::dir::Dir, Failed> {
        new_descriptor(|to| resource_domain::processes(&SYS, domain, to))
            .map(sysapi::dir::Dir::from)
            .map_err(failed("the domain's processes"))
    }

    /// The names in the domain's `/processes`, read through a folder of its
    /// own: the domain gives it with the read right alone, which no copy of
    /// the descriptor can be made of, as [`sysapi::dir::Dir::names`] makes.
    fn process_names(domain: u32) -> Result<Vec<String>, Failed> {
        Kernel::processes_folder(domain)?
            .into_names()
            .map_err(|error| format!("the domain's processes: {}", strip_os_error(&error)))
    }

    /// What `domain` keeps: its memory, threads and disk use, and the CPU
    /// time of the processes in its `/processes` but the one numbered
    /// `skip` (linuxd, which `cpu.stat` leaves out as well).
    ///
    /// # Errors
    ///
    /// When a call fails or the folder cannot be had or read.
    pub fn domain_figures(domain: u32, skip: u64) -> Result<Figures, Failed> {
        let info = resource_domain::info(&SYS, domain).map_err(failed("the domain"))?;
        let usage = resource_domain::usage(&SYS, domain).map_err(failed("the domain's usage"))?;
        let names = Kernel::process_names(domain)?;
        let processes = Kernel::processes_folder(domain)?;
        // A process that ended since the list was read has no file.
        let cpu = cpu_time(&names, skip, |name| {
            let (status, _) = processes.dir_at(name).ok()?.read("status", STATUS_MAX).ok()?;
            Some(status)
        });
        // linuxd's threads are none of the container's, as its CPU time is not.
        let (threads, thread_limit) = sysapi::domain::container_threads(
            usage.threads,
            usage.thread_limit,
            resource_domain::NO_THREAD_LIMIT,
        );
        Ok(Figures {
            user_ns: cpu.user_ns,
            system_ns: cpu.system_ns,
            usage_pages: info.usage_pages,
            peak_pages: info.peak_pages,
            limit_pages: info.limit_pages,
            threads,
            thread_limit,
            read_bytes: usage.read_bytes,
            written_bytes: usage.written_bytes,
        })
    }
}

/// A path as `directory open` takes it: relative to the capability.
fn relative(path: &str) -> &[u8] {
    path.trim_start_matches('/').as_bytes()
}

impl Spaces for Kernel {
    fn namespace_of(&mut self, pid: u64, kind: NamespaceKind) -> Result<u32, Failed> {
        let name = match kind {
            NamespaceKind::Numbers => "pid",
            NamespaceKind::Users => "user",
            NamespaceKind::Host => "uts",
            NamespaceKind::Network => "network",
            NamespaceKind::Ipc => "ipc",
            NamespaceKind::Mount => "mount",
            NamespaceKind::Cgroup => "cgroup",
        };
        self.make(&format!("joining the {name} namespace of process {pid}"), |to| {
            process::namespace_of(&SYS, startup::SLOT_PROCESS, pid, kind, to)
        })
    }

    fn open_segment(&mut self, name: &str, prefixes: &Prefixes) -> Result<u32, Failed> {
        self.make(&format!("opening the network {name}"), |to| {
            through_slots(|slot| {
                network::open_segment(&SYS, slot, name.as_bytes(), &prefixes.v4, &prefixes.v6, to)
            })
        })
    }

    fn join_segment(
        &mut self,
        space: u32,
        segment: u32,
        v4: &[u8],
        v6: &[u8],
    ) -> Result<(), Failed> {
        network_space::join_segment(&SYS, space, segment, v4, v6)
            .map_err(failed("joining its network"))
    }

    fn leave_segment(&mut self, space: u32) -> Result<(), Failed> {
        network_space::leave_segment(&SYS, space).map_err(failed("leaving its network"))
    }

    fn publish(&mut self, space: u32, port: &Publish) -> Result<(), Failed> {
        // The family, 4 or 6, then 16 bytes of the address; empty for all.
        let address: Vec<u8> = match port.address {
            None => Vec::new(),
            Some(std::net::IpAddr::V4(ip)) => {
                [4].into_iter().chain(ip.octets()).chain([0; 12]).collect()
            }
            Some(std::net::IpAddr::V6(ip)) => [6].into_iter().chain(ip.octets()).collect(),
        };
        network_space::publish(
            &SYS,
            space,
            protocol(port.protocol),
            u32::from(port.host),
            u32::from(port.container),
            &address,
        )
        .map_err(failed(&format!(
            "publishing {} port {}",
            port.protocol.name(),
            port.host
        )))
    }

    fn unpublish(&mut self, space: u32, kind: Protocol, host: u16) -> Result<(), Failed> {
        network_space::unpublish(&SYS, space, protocol(kind), u32::from(host))
            .map_err(failed(&format!("unpublishing {} port {host}", kind.name())))
    }

    fn place(&mut self, space: u32) -> Result<Option<Place>, Failed> {
        let mut bytes = [0u8; SpaceInfo::SIZE];
        let info = network_space::info(&SYS, space, &mut bytes)
            .map_err(failed("its place on its network"))?;
        if !info.has_place {
            return Ok(None);
        }
        let octets = |at: usize| -> [u8; 16] { bytes[at..at + 16].try_into().unwrap_or_default() };
        let v4 = std::net::Ipv4Addr::new(bytes[0], bytes[1], bytes[2], bytes[3]);
        let v6 = std::net::Ipv6Addr::from(octets(SpaceInfo::OFFSET_V6));
        let length = usize::from(bytes[SpaceInfo::OFFSET_NAME_LEN]).min(16);
        let name = &bytes[SpaceInfo::OFFSET_NAME..SpaceInfo::OFFSET_NAME + length];
        Ok(Some(Place {
            segment: String::from_utf8_lossy(name).into_owned(),
            ipv4: Some(v4).filter(|ip| !ip.is_unspecified()),
            ipv6: Some(v6).filter(|ip| !ip.is_unspecified()),
        }))
    }

    fn close(&mut self, slot: u32) {
        self.held.remove(&slot);
    }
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

    fn share_cgroup_namespace(&mut self, domain: u32, with: u32) -> Result<(), Failed> {
        resource_domain::share_namespace(&SYS, domain, with)
            .map_err(failed("sharing its maker's cgroup namespace"))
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

    fn make_network_space(&mut self) -> Result<u32, Failed> {
        self.make("making its network space", |to| {
            through_slots(|slot| network::make_space(&SYS, slot, to))
        })
    }

    fn set_setting(&mut self, space: u32, name: &str, value: &str) -> Result<(), Failed> {
        let mut shown = [0u8; 64];
        network_space::setting(&SYS, space, name.as_bytes(), value.as_bytes(), true, &mut shown)
            .map(drop)
            .map_err(failed(&format!("setting {name}")))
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

    fn make_view_shared(&mut self, of: u32) -> Result<u32, Failed> {
        self.make("making a view in its maker's mount namespace", |to| {
            directory::make_view_as(&SYS, of, to, MakeViewFlags::SHARED_NAMESPACE)
        })
    }

    fn attach(&mut self, view: u32, at: &str, what: u32) -> Result<(), Failed> {
        directory::attach(&SYS, view, at.as_bytes(), what, true)
            .map_err(failed(&format!("attaching /{at}")))
    }

    fn attach_folder(&mut self, view: u32, at: &str, what: u32) -> Result<bool, Failed> {
        match directory::attach(&SYS, view, at.as_bytes(), what, true) {
            Ok(()) => Ok(true),
            Err(status) if KernelError::from_status(status) == Some(KernelError::NotSupported) => {
                Ok(false)
            }
            Err(status) => Err(failed(&format!("attaching /{at}"))(status)),
        }
    }

    fn attach_under(&mut self, view: u32, at: &str, what: u32) -> Result<(), Failed> {
        let shown = if at == "." { "" } else { at };
        directory::attach_under(&SYS, view, at.as_bytes(), what, true)
            .map_err(failed(&format!("putting a folder under /{shown}")))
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
        directory::attach_names(&SYS, view, at.as_bytes(), what, &list, true)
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

    fn local_number(&mut self, numbers: u32, machine: u64) -> Result<u64, Failed> {
        number_space::local(&SYS, numbers, machine)
            .map(|found| found.number)
            .map_err(failed("its number in the container"))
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
}
