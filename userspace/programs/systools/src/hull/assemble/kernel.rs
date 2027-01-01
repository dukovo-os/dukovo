// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The real [`System`]: each method one call of radix-process(2),
//! radix-directory(2), radix-capability(2), radix-resource-domain(2),
//! radix-network(2) or radix-network-space(2), through `radix_abi`'s
//! wrappers, but linuxd's control socket, a Unix stream pair whose
//! requests wait at most [`LINUXD_WAIT`] for each part of their answer.
//! Every place Hull attaches is locked, so that no process of the
//! container, privileged or not, detaches a mask or a read-only place (ADR
//! 0639).
//!
//! Every object made is put in the slot of a new descriptor
//! (`sysapi::kernel::new_descriptor`), owned here until [`System::close`]
//! or the end of the [`Kernel`]: the C library sees the slot as taken, so
//! nothing it opens meanwhile lands on one, and closing it deletes the
//! capability. Built for another system, every call fails with
//! no_such_syscall, which the host's tests never reach: they use the fake
//! of `tests.rs`.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use radix_abi::capability::{self, ObjectKind, Rights};
use radix_abi::directory::{self, FileKind, MakeViewFlags, OpenFlags};
use radix_abi::errors::{File as FileError, Kernel as KernelError};
use radix_abi::network;
use radix_abi::network_space::{self, SpaceProtocol};
use radix_abi::process::{self, ExecFilterFlags, LimitKind, NamespaceKind, PipeFlags};
use radix_abi::resource_domain::{self, OomClass};
use radix_abi::{Status, number_space, startup};
use sysapi::cards::through_slots;
use sysapi::kernel::{io_error, new_descriptor, slot_of};

use super::{Failed, GIVEN, NotRun, READ_ONLY, Spaces, System};
use crate::hull::network::Prefixes;
use crate::hull::places::{self, Link, PlaceSpec, Route, SegmentSpec};
use crate::hull::plan::{CpuCap, Protocol, Publish};
use crate::hull::stats::Figures;
use crate::hull::top::{Files, Record};
use crate::proc;
use crate::signin::{self, Spares};
use crate::sys::{SYS, status_name};
use crate::util::strip_os_error;
use sysapi::deadline::Deadline;

/// The kernel, and the objects made through it.
#[derive(Debug, Default)]
pub struct Kernel {
    held: BTreeMap<u32, OwnedFd>,
    /// The slot of linuxd's control socket once a request on it failed, on
    /// which nothing more is asked.
    failed_control: Option<u32>,
}

/// The most bytes of a process's `status` file that `domain_figures` reads.
const STATUS_MAX: u64 = 1 << 16;

/// The bytes of a CPU mask that `resource_domain cpus` is given room for:
/// the buffer radix-process(2)'s `affinity` callers use.
const MASK_BYTES: usize = 512;

/// How long linuxd has to take a request, and to give each part of its
/// answer: its control thread answers at once, as it waits on no program.
const LINUXD_WAIT: Duration = Duration::from_secs(10);

/// The longest answer read from linuxd: the longest request it takes, as
/// the state it describes is the state it adopts.
const LINUXD_ANSWER_MAX: u64 = 1 << 27;

/// The host address of a publication as the kernel takes it: the family, 4
/// or 6, then 16 bytes of the address, zeros for all of the family's, and
/// nothing for all addresses.
fn publish_address(address: Option<IpAddr>) -> Vec<u8> {
    match address {
        None => Vec::new(),
        Some(IpAddr::V4(ip)) => [4].into_iter().chain(ip.octets()).chain([0; 12]).collect(),
        Some(IpAddr::V6(ip)) => [6].into_iter().chain(ip.octets()).collect(),
    }
}

/// What a published port carries, as the kernel names it.
fn protocol(kind: Protocol) -> SpaceProtocol {
    match kind {
        Protocol::Tcp => SpaceProtocol::Tcp,
        Protocol::Udp => SpaceProtocol::Udp,
    }
}

/// `what` failed with `status`, in the kernel's name for it.
pub(crate) fn failed(what: &str) -> impl Fn(Status) -> Failed + '_ {
    move |status| format!("{what}: {}", status_name(status.0))
}

/// How a name that the container's programs may change is opened: a pipe's
/// other end is not waited for, and a terminal does not become the one that
/// controls this process.
const WITHOUT_WAITING: OpenFlags =
    OpenFlags(OpenFlags::NON_BLOCKING.bits() | OpenFlags::NO_TERMINAL.bits());

/// Whether `status` says that a file's mode does not let the caller do
/// what it asked.
fn is_denied(status: Status) -> bool {
    FileError::from_status(status) == Some(FileError::Denied)
}

/// Why a program does not run, as runc words it: "permission denied".
fn runcs_words(error: &io::Error) -> Failed {
    let words = strip_os_error(error);
    let mut chars = words.chars();
    chars.next().map_or(words.clone(), |c| c.to_lowercase().chain(chars).collect())
}

impl Kernel {
    #[must_use]
    pub fn new() -> Kernel {
        Kernel::default()
    }

    /// Runs `call` with a new descriptor's slot, and keeps what it put
    /// there.
    pub(crate) fn make(
        &mut self,
        what: &str,
        call: impl FnMut(u32) -> Result<(), Status>,
    ) -> Result<u32, Failed> {
        let fd = new_descriptor(call).map_err(failed(what))?;
        Ok(self.hold(fd))
    }

    /// Keeps the capability of a descriptor: its slot.
    pub(crate) fn hold(&mut self, fd: OwnedFd) -> u32 {
        let slot = slot_of(&fd);
        self.held.insert(slot, fd);
        slot
    }

    /// Whether a request on linuxd's control socket in slot `control` has
    /// failed, after which [`System::ask_linuxd`] refuses every other.
    #[must_use]
    pub fn control_failed(&self, control: u32) -> bool {
        self.failed_control == Some(control)
    }

    /// The descriptor of the capability in `slot`, which it holds.
    pub(crate) fn held(&self, slot: u32) -> Option<BorrowedFd<'_>> {
        self.held.get(&slot).map(AsFd::as_fd)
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

    /// What `domain` keeps: its memory, threads, disk use and CPU time
    /// (`cpu_usage`, which keeps the time of processes that have ended).
    ///
    /// # Errors
    ///
    /// When a call fails.
    pub fn domain_figures(domain: u32) -> Result<Figures, Failed> {
        let info = resource_domain::info(&SYS, domain).map_err(failed("the domain"))?;
        let usage = resource_domain::usage(&SYS, domain).map_err(failed("the domain's usage"))?;
        let cpu =
            resource_domain::cpu_usage(&SYS, domain).map_err(failed("the domain's CPU time"))?;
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
            periods: cpu.periods,
            throttled_periods: cpu.throttled_periods,
            throttled_ns: cpu.throttled_ns,
            interfaces: Vec::new(),
        })
    }

    /// The `status` of each process of `domain` and the domains below it.
    ///
    /// # Errors
    ///
    /// When the folder cannot be had or read.
    pub fn domain_statuses(domain: u32) -> Result<Vec<proc::Process>, Failed> {
        let numbers = Kernel::domain_processes(domain)?;
        let processes = Kernel::processes_folder(domain)?;
        // A process that ended since the list was read has no file.
        let status = |number: &u64| {
            let folder = processes.dir_at(number.to_string()).ok()?;
            let (bytes, _) = folder.read("status", STATUS_MAX).ok()?;
            Some(proc::parse_status(*number, &bytes))
        };
        Ok(numbers.iter().filter_map(status).collect())
    }

    /// A record for each process of `domain` and the domains below it but
    /// the one numbered `skip` (linuxd), in the order of their machine
    /// numbers, with the numbers `numbers` gives in the container.
    ///
    /// # Errors
    ///
    /// When the folder cannot be had or read.
    pub fn domain_records(domain: u32, numbers: u32, skip: u64) -> Result<Vec<Record>, Failed> {
        let mut machine: Vec<u64> = Kernel::domain_processes(domain)?;
        machine.retain(|&number| number != skip);
        machine.sort_unstable();
        let processes = Kernel::processes_folder(domain)?;
        let local =
            |number: u64| number_space::local(&SYS, numbers, number).ok().map(|found| found.number);
        let mut records = Vec::new();
        for number in machine {
            let Ok(folder) = processes.dir_at(number.to_string()) else { continue };
            // A process that ended since the list was read has no file.
            let read = |name: &str| folder.read(name, STATUS_MAX).map(|(bytes, _)| bytes);
            let (Ok(status), Ok(threads), Ok(cmdline)) =
                (read("status"), read("threads"), read("cmdline"))
            else {
                continue;
            };
            let files = Files { number, status: &status, threads: &threads, cmdline: &cmdline };
            records.extend(Record::read(&files, &local));
        }
        Ok(records)
    }
}

/// A path as `directory open` takes it: relative to the capability.
pub(crate) fn relative(path: &str) -> &[u8] {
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

    fn publish(&mut self, space: u32, port: &Publish) -> Result<(), Failed> {
        let address = publish_address(port.address);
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

    fn unpublish(
        &mut self,
        space: u32,
        kind: Protocol,
        host: u16,
        address: Option<IpAddr>,
    ) -> Result<(), Failed> {
        let address = publish_address(address);
        network_space::unpublish(&SYS, space, protocol(kind), u32::from(host), &address)
            .map_err(failed(&format!("unpublishing {} port {host}", kind.name())))
    }

    fn make_segment(&mut self, spec: &SegmentSpec) -> Result<u32, Failed> {
        let options = spec.encode();
        self.make(&format!("making the network {}", spec.name), |to| {
            through_slots(|slot| network::make_segment(&SYS, slot, &options, to))
        })
    }

    fn join_place(&mut self, space: u32, segment: u32, place: &PlaceSpec) -> Result<u32, Failed> {
        network_space::join_place(&SYS, space, segment, &place.encode())
            .map(|joined| joined.index)
            .map_err(failed(&format!("joining the network as {}", place.name)))
    }

    fn leave_place(&mut self, space: u32, index: u32) -> Result<(), Failed> {
        network_space::leave_place(&SYS, space, index).map_err(failed("leaving its network"))
    }

    fn set_routes(&mut self, space: u32, index: u32, routes: &[Route]) -> Result<(), Failed> {
        network_space::set_routes(&SYS, space, index, &places::encode_routes(routes))
            .map_err(failed("setting its routes"))
    }

    fn places(&mut self, space: u32) -> Result<Vec<Link>, Failed> {
        let mut bytes = vec![0u8; places::BUFFER_BYTES];
        let listed = network_space::places(&SYS, space, &mut bytes)
            .map_err(failed("its places on its networks"))?;
        let count = usize::try_from(listed.count).unwrap_or(usize::MAX);
        places::parse(&bytes, count)
    }

    fn set_place_address(
        &mut self,
        space: u32,
        index: u32,
        lease: Option<(Ipv4Addr, u8, Option<Ipv4Addr>)>,
    ) -> Result<(), Failed> {
        let (address, prefix, gateway) = match lease {
            Some((address, prefix, gateway)) => {
                let gateway = gateway.map(|router| router.octets().to_vec());
                (address.octets().to_vec(), u32::from(prefix), gateway.unwrap_or_default())
            }
            None => (Vec::new(), 0, Vec::new()),
        };
        network_space::set_place_address(&SYS, space, index, &address, prefix, &gateway)
            .map_err(failed("setting its address"))
    }

    fn close(&mut self, slot: u32) {
        self.held.remove(&slot);
        // A later descriptor may get its number.
        self.failed_control.take_if(|failed| *failed == slot);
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
        let made = new_descriptor(|to| {
            resource_domain::create(
                &SYS,
                parent,
                name.as_bytes(),
                weight,
                limit_pages,
                OomClass::App,
                to,
            )
        });
        match made {
            Ok(fd) => Ok(self.hold(fd)),
            // A program a service runs without `domain`, or one started
            // with no domain to divide.
            Err(status) if KernelError::from_status(status) == Some(KernelError::EmptySlot) => {
                Err(format!(
                    "making the domain {name}: this process holds no resource domain to make it \
                     below, as a session's shell, an elevated command and a service with \
                     `domain = true` do (ADR 0630)"
                ))
            }
            Err(status) => Err(failed(&format!("making the domain {name}"))(status)),
        }
    }

    fn set_weight(&mut self, domain: u32, weight: u32) -> Result<(), Failed> {
        resource_domain::set_weight(&SYS, domain, weight).map_err(failed("its CPU weight"))
    }

    fn set_memory_limit(&mut self, domain: u32, pages: u64) -> Result<(), Failed> {
        resource_domain::set_limit(&SYS, domain, pages).map_err(failed("its memory limit"))
    }

    fn set_threads(&mut self, domain: u32, limit: u32) -> Result<(), Failed> {
        resource_domain::set_threads(&SYS, domain, limit).map_err(failed("its thread limit"))
    }

    fn set_io(&mut self, domain: u32, weight: u32, rates: [u64; 4]) -> Result<(), Failed> {
        let [read_bps, write_bps, read_iops, write_iops] = rates;
        resource_domain::set_io(&SYS, domain, weight, read_bps, write_bps, read_iops, write_iops)
            .map_err(failed("its disk weight and rates"))
    }

    fn io(&mut self, domain: u32) -> Result<(u32, [u64; 4]), Failed> {
        let now = resource_domain::io(&SYS, domain).map_err(failed("its disk weight and rates"))?;
        Ok((now.weight, [now.read_bps, now.write_bps, now.read_iops, now.write_iops]))
    }

    fn set_cpu(&mut self, domain: u32, cap: CpuCap) -> Result<(), Failed> {
        let CpuCap { quota_ns, period_ns, burst_ns, idle } = cap;
        resource_domain::set_cpu(&SYS, domain, quota_ns, period_ns, burst_ns, idle)
            .map_err(failed("its CPU time cap"))
    }

    fn cpu_cap(&mut self, domain: u32) -> Result<CpuCap, Failed> {
        let now = resource_domain::cpu(&SYS, domain).map_err(failed("its CPU time cap"))?;
        Ok(CpuCap {
            quota_ns: now.quota_ns,
            period_ns: now.period_ns,
            burst_ns: now.burst_ns,
            idle: now.idle,
        })
    }

    fn set_cpus(&mut self, domain: u32, cpus: &[u8], nodes: u64) -> Result<(), Failed> {
        resource_domain::set_cpus(&SYS, domain, cpus, nodes)
            .map_err(failed("its CPUs and memory nodes"))
    }

    fn cpu_sets(&mut self, domain: u32) -> Result<(Vec<u8>, u64), Failed> {
        let mut own = vec![0u8; MASK_BYTES];
        let mut effective = vec![0u8; MASK_BYTES];
        let now = resource_domain::cpus(&SYS, domain, &mut own, &mut effective)
            .map_err(failed("its CPUs and memory nodes"))?;
        own.truncate(usize::try_from(now.size).unwrap_or(MASK_BYTES));
        Ok((own, now.nodes))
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

    fn memory_filesystem(&mut self, of: u32, size: u64, domain: u32) -> Result<u32, Failed> {
        self.make("making a memory filesystem", |to| {
            directory::memory_filesystem(&SYS, of, to, size, domain)
        })
    }

    fn pts_instance(&mut self, of: u32) -> Result<u32, Failed> {
        self.make("making a folder of pseudo-terminals", |to| directory::pts_instance(&SYS, of, to))
    }

    fn open(&mut self, from: u32, path: &str, folder: bool, write: bool) -> Result<u32, Failed> {
        // What was a file or a folder when the view was laid out may be a
        // pipe by the time it is opened, and the open of one waits for its
        // other end; attaching it fails.
        let flags = if folder { OpenFlags::DIRECTORY } else { WITHOUT_WAITING };
        let flags = OpenFlags(flags.bits() | OpenFlags::NO_FOLLOW.bits());
        let rights = if write { GIVEN } else { READ_ONLY };
        // The root folder itself has no name to open by.
        let relative = if relative(path).is_empty() { b".".as_slice() } else { relative(path) };
        self.make(&format!("opening {path}"), |to| {
            directory::open(&SYS, from, relative, flags, rights, to, 0).map(drop)
        })
    }

    fn open_program(&mut self, from: u32, path: &str) -> Result<Option<u32>, Failed> {
        // The container's programs may have put anything at the name.
        let mut kind = None;
        let mut open = |rights| {
            new_descriptor(|to| {
                let opened =
                    directory::open(&SYS, from, relative(path), WITHOUT_WAITING, rights, to, 0)?;
                kind = Some(opened.kind);
                Ok(())
            })
        };
        // One this process may not read, as one of mode 4111 is, is opened
        // with no right to its contents: the kernel decides at the exec, by
        // the credentials of the process that runs it (ADR 1346).
        let opened = open(READ_ONLY)
            .or_else(|status| if is_denied(status) { open(Rights::NONE) } else { Err(status) });
        let file = match opened {
            Ok(fd) => File::from(fd),
            Err(status) => {
                let error = io_error(status);
                return if matches!(error.raw_os_error(), Some(libc::ENOENT | libc::ENOTDIR)) {
                    Ok(None)
                } else {
                    Err(runcs_words(&error))
                };
            }
        };
        if kind == Some(FileKind::Directory) {
            return Ok(None);
        }
        let mode = file.metadata().map_err(|error| runcs_words(&error))?.permissions().mode();
        if kind != Some(FileKind::File) || mode & 0o111 == 0 {
            return Err(runcs_words(&io::Error::from_raw_os_error(libc::EACCES)));
        }
        Ok(Some(self.hold(file.into())))
    }

    fn make_endpoint(&mut self) -> Result<u32, Failed> {
        self.make("making linuxd's endpoint", |to| {
            process::create(&SYS, startup::SLOT_PROCESS, ObjectKind::Endpoint, 0, to)
        })
    }

    fn serve_fuse(&mut self, connection: u32, map: u32) -> Result<u32, Failed> {
        self.make("serving linuxd's filesystem", |to| {
            directory::serve_fuse(&SYS, startup::SLOT_ROOT, connection, to, map)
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

    fn attach_folder(
        &mut self,
        view: u32,
        at: &str,
        what: u32,
        under: bool,
    ) -> Result<bool, Failed> {
        let attach = if under { directory::attach_under } else { directory::attach };
        match attach(&SYS, view, at.as_bytes(), what, true) {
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

    fn set_server(&mut self, domain: u32, child: u32) -> Result<(), Failed> {
        resource_domain::set_server(&SYS, domain, child).map_err(failed("making linuxd its server"))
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

    fn exec(
        &mut self,
        child: u32,
        program: u32,
        block: &[u8],
        umask: Option<u32>,
    ) -> Result<(), NotRun> {
        let run = || process::exec(&SYS, child, program, block);
        // The child takes the mask this process has as it starts.
        let started = match umask {
            Some(mask) => sysapi::process::with_umask(mask, run),
            None => run(),
        };
        started.map_err(|status| NotRun {
            denied: is_denied(status),
            why: runcs_words(&io_error(status)),
        })
    }

    fn stop(&mut self, domain: u32) {
        // Nothing may be running in it yet.
        let _ = resource_domain::stop(&SYS, domain);
    }

    fn socket_pair(&mut self) -> Result<(u32, u32), Failed> {
        let (one, other) = UnixStream::pair()
            .map_err(|error| format!("linuxd's control socket: {}", strip_os_error(&error)))?;
        Ok((self.hold(one.into()), self.hold(other.into())))
    }

    fn ask_linuxd(&mut self, control: u32, request: &[u8]) -> Result<Vec<u8>, Failed> {
        if self.control_failed(control) {
            return Err("an earlier request on linuxd's control socket failed".into());
        }
        let held = self.held(control).ok_or("linuxd's control socket is not open")?;
        let stream = held
            .try_clone_to_owned()
            .map_err(|error| format!("linuxd's control socket: {}", strip_os_error(&error)))?;
        let answered = exchange(&UnixStream::from(stream), request);
        if answered.is_err() {
            // linuxd may still answer, or read the rest of a request cut
            // short as the start of the next: the next request would take
            // that for its own answer. The socket stays open: its end tells
            // linuxd that the keeper has gone.
            self.failed_control = Some(control);
        }
        answered
    }
}

/// Sends linuxd `request` on its control socket `stream`, and reads its
/// answer: one line each, within [`LINUXD_WAIT`] for each part.
fn exchange(stream: &UnixStream, request: &[u8]) -> Result<Vec<u8>, Failed> {
    let failed =
        |error: std::io::Error| format!("linuxd's control socket: {}", strip_os_error(&error));
    let mut timed = Deadline::each(stream, LINUXD_WAIT).map_err(failed)?;
    timed.write_all(&[request, b"\n"].concat()).map_err(failed)?;
    let mut answer = Vec::new();
    BufReader::new(timed)
        .take(LINUXD_ANSWER_MAX + 1)
        .read_until(b'\n', &mut answer)
        .map_err(failed)?;
    if answer.ends_with(b"\n") {
        answer.pop();
        return Ok(answer);
    }
    Err(if answer.len() as u64 > LINUXD_ANSWER_MAX {
        format!("linuxd's answer is longer than {LINUXD_ANSWER_MAX} bytes")
    } else {
        "linuxd closed its control socket before it answered".into()
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_unspecified_address_is_published_as_every_one_of_its_family() {
        use super::{IpAddr, publish_address};

        assert!(publish_address(None).is_empty());
        for (all, family) in [("0.0.0.0", 4), ("::", 6)] {
            let sent = publish_address(Some(all.parse::<IpAddr>().unwrap()));
            assert_eq!((sent[0], &sent[1..]), (family, &[0; 16][..]), "{all}");
        }
        let one = publish_address(Some("10.0.0.1".parse().unwrap()));
        assert_eq!(one[..5], [4, 10, 0, 0, 1]);
        assert_eq!(one.len(), 17);
    }

    use super::*;

    #[test]
    fn an_answer_cut_short_leaves_linuxds_control_socket_open_and_unused() {
        let mut kernel = Kernel::new();
        let (keeper, linuxd) = UnixStream::pair().unwrap();
        let control = kernel.hold(keeper.into());
        // linuxd reads the request, starts an answer and ends.
        let ended = std::thread::spawn(move || {
            let mut request = Vec::new();
            BufReader::new(&linuxd).read_until(b'\n', &mut request).unwrap();
            (&linuxd).write_all(br#"{"ok":tr"#).unwrap();
            request
        });
        let why = kernel.ask_linuxd(control, br#"{"request":"describe"}"#).unwrap_err();
        assert_eq!(why, "linuxd closed its control socket before it answered");
        assert_eq!(ended.join().unwrap(), b"{\"request\":\"describe\"}\n");
        assert!(kernel.held(control).is_some() && kernel.control_failed(control));
        let why = kernel.ask_linuxd(control, br#"{"request":"describe"}"#).unwrap_err();
        assert_eq!(why, "an earlier request on linuxd's control socket failed");
        kernel.close(control);
        assert!(!kernel.control_failed(control));
    }

    #[test]
    fn a_whole_answer_leaves_linuxds_control_socket_open() {
        let mut kernel = Kernel::new();
        let (keeper, linuxd) = UnixStream::pair().unwrap();
        let control = kernel.hold(keeper.into());
        let answered = std::thread::spawn(move || {
            let mut reader = BufReader::new(&linuxd);
            let mut request = Vec::new();
            for _ in 0..2 {
                reader.read_until(b'\n', &mut request).unwrap();
                (&linuxd).write_all(b"{\"ok\":true}\n").unwrap();
            }
        });
        for _ in 0..2 {
            assert_eq!(kernel.ask_linuxd(control, b"{}").unwrap(), br#"{"ok":true}"#);
        }
        answered.join().unwrap();
        assert!(kernel.held(control).is_some() && !kernel.control_failed(control));
    }
}
