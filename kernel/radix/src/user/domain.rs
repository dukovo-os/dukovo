// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The methods of resource domains (Phase 9, radix-resource-domain(2)):
//! what Spark uses to give each service a domain of its own, with a CPU
//! weight, a memory limit and an out-of-memory class (`crate::domains`),
//! and since ADR 0476 a thread limit, a disk I/O weight and rates, and
//! what its threads read from disks and wrote to them. Since ADR 0630 the
//! write right divides a domain (`create`, `create_process`) without
//! changing it, as each person's sessions do in `people/NAME`. Since ADR
//! 0940 a domain has a CPU quota (`set_cpu`) and counts its CPU time
//! (`cpu_usage`), and since ADR 0941 `set_frozen` freezes it
//! (`super::hold`), as Hull's `pause` freezes a container. Since ADR 0942
//! `set_cpus` gives it CPUs and memory nodes: its threads are placed again
//! at once (`sched::place_within`) and its pages moved after the call
//! (`super::memory::migrate`). Since ADR 0953 a domain has a server,
//! which no freeze holds, and a frozen domain settles for a checkpoint
//! (`set_server`, `settle`); since ADR 0954 `process_of` gives a
//! capability to a process of it by its machine number, which checkpoint
//! reads through. Since ADR 1481 `enclose` keeps its processes from
//! reaching those outside it, as an app's are kept.

use radix_abi::UserBuffer;
use radix_abi::errors::Kernel;
use radix_abi::resource_domain::{
    self as abi, CpuArgs, CpuResults, CpuUsageArgs, CpuUsageResults, CpusArgs, CpusResults,
    CreateArgs, CreateProcessArgs, EncloseArgs, FreezingArgs, FreezingResults, InfoArgs,
    InfoResults, IoArgs, IoResults, NAME_MAX, NO_LIMIT, NO_QUOTA, NO_THREAD_LIMIT,
    OomClass as AbiClass, ProcessOfArgs, ProcessesArgs, SetCpuArgs, SetCpusArgs, SetFrozenArgs,
    SetFrozenResults, SetIoArgs, SetLimitArgs, SetServerArgs, SetThreadsArgs, SetWeightArgs,
    SettleArgs, SettleResults, ShareNamespaceArgs, StopArgs, StopResults, UsageArgs, UsageResults,
};
use radix_abi::startup::SLOT_PROCESS;
use radix_cap::{Derivation, ObjectKind, Rights, SlotRef};
use radix_hal::{MAX_CPUS, UserMode};
use radix_klog::info;
use radix_sched::CpuSet;
use radix_vfs::mount::{Location, Mount};

use super::methods::{Answer, answer};
use super::objects::{self, Object};
use super::process::ProcessRef;
use super::{Result, UserRef, cap_error, error, hold, memory};
use crate::domains::{CpuSettings, DomainError, DomainRef, IoRates, OomClass, Settings};
use crate::fs::FileObject;
use crate::{Arch, caps, oom, sched};

fn class_of(class: AbiClass) -> OomClass {
    match class {
        AbiClass::App => OomClass::App,
        AbiClass::Service => OomClass::Service,
        AbiClass::System => OomClass::System,
    }
}

fn abi_class(class: OomClass) -> AbiClass {
    match class {
        OomClass::App => AbiClass::App,
        OomClass::Service => AbiClass::Service,
        OomClass::System => AbiClass::System,
    }
}

/// The bytes of a CPU mask: a bit for each CPU the kernel can have.
const MASK_BYTES: usize = MAX_CPUS / 8;

/// The longest CPU mask a domain takes: 32,768 CPUs, more than Linux's
/// most (8,192), so that checking the bytes past the kernel's CPUs is
/// bounded.
const MASK_MAX: u64 = 4096;

/// The CPU mask in `cpus`, as radix-process(2)'s `set_affinity` takes one,
/// but for a CPU the kernel cannot have, which fails with invalid_argument
/// (argument `arg`) rather than being left out: a domain's CPUs are
/// checked, as Linux checks `cpuset.cpus`.
fn read_mask(cpus: UserBuffer, arg: u32) -> Result<CpuSet> {
    if cpus.len > MASK_MAX {
        return Err(Kernel::InvalidArgument.status(arg));
    }
    if !radix_ipc::range::user_bytes(cpus.address, cpus.len) {
        return Err(error(Kernel::BadAddress));
    }
    let mut bytes = [0u8; MASK_BYTES];
    let len = (cpus.len as usize).min(MASK_BYTES);
    if !Arch::copy_from_user(&mut bytes[..len], cpus.address) {
        return Err(error(Kernel::BadAddress));
    }
    let mut past = [0u8; 64];
    let mut at = len as u64;
    while at < cpus.len {
        let n = ((cpus.len - at) as usize).min(past.len());
        if !Arch::copy_from_user(&mut past[..n], cpus.address + at) {
            return Err(error(Kernel::BadAddress));
        }
        if past[..n].iter().any(|&byte| byte != 0) {
            return Err(Kernel::InvalidArgument.status(arg));
        }
        at += n as u64;
    }
    Ok(CpuSet::from_words(core::array::from_fn(|i| {
        u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap_or([0; 8]))
    })))
}

/// Copies `set` to `to` as radix-process(2)'s `affinity` copies a mask: a
/// smaller buffer fails with invalid_argument (argument `arg`).
fn write_mask(to: UserBuffer, set: &CpuSet, arg: u32) -> Result<()> {
    if to.len < MASK_BYTES as u64 {
        return Err(Kernel::InvalidArgument.status(arg));
    }
    let mut bytes = [0u8; MASK_BYTES];
    for (chunk, word) in bytes.chunks_mut(8).zip(set.words()) {
        chunk.copy_from_slice(&word.to_le_bytes());
    }
    if !radix_ipc::range::user_bytes(to.address, MASK_BYTES as u64)
        || !Arch::copy_to_user(to.address, &bytes)
    {
        return Err(error(Kernel::BadAddress));
    }
    Ok(())
}

/// The domain the capability in `slot` names, if it has `needs` on it.
fn domain(user: &UserRef, slot: u32, needs: Rights) -> Result<DomainRef> {
    caps::domain_at(SlotRef::new(user.cspace, slot), needs).map_err(cap_error)
}

/// The domain the capability in `slot` names, if it may be divided: with
/// the write right, which a person's session holds on their own domain
/// and which lets them make domains and processes below it but change
/// nothing of it (ADR 0630), or with control.
fn domain_to_divide(user: &UserRef, slot: u32) -> Result<DomainRef> {
    let at = SlotRef::new(user.cspace, slot);
    let held = caps::store()
        .and_then(|store| store.lookup(at, ObjectKind::ResourceDomain, Rights::NONE))
        .map_err(cap_error)?
        .rights();
    let needs = if held.contains(Rights::CONTROL) { Rights::CONTROL } else { Rights::WRITE };
    domain(user, slot, needs)
}

/// The domain that memory `user`'s thread asks for is charged to: the one
/// in `slot`, which it could as well make a process in, or its own for
/// slot 0.
pub fn to_charge(user: &UserRef, slot: u32) -> Result<DomainRef> {
    match slot {
        0 => Ok(user.process.account().domain().clone()),
        slot => domain_to_divide(user, slot),
    }
}

/// A method of the resource domain in `slot`, called by `user`'s thread,
/// kept out of line, as [`super::methods::call`] says.
#[inline(never)]
pub fn method(user: &UserRef, slot: u32, label: u32, args: &[u64; 8]) -> Result<Answer> {
    match label {
        abi::CREATE => {
            let a = CreateArgs::decode(args)?;
            let parent = domain_to_divide(user, slot)?;
            if a.name.len > NAME_MAX || a.name.len == 0 {
                return Err(Kernel::InvalidArgument.status(0));
            }
            let len = a.name.len as usize;
            let mut bytes = [0u8; NAME_MAX as usize];
            if !radix_ipc::range::user_bytes(a.name.address, a.name.len)
                || !Arch::copy_from_user(&mut bytes[..len], a.name.address)
            {
                return Err(error(Kernel::BadAddress));
            }
            // Its path is one line of names and slashes wherever it is
            // read, so a name with either in it could pass for another.
            let name = core::str::from_utf8(&bytes[..len])
                .ok()
                .filter(|name| !name.contains(|c: char| c == '/' || c.is_control()))
                .ok_or(Kernel::InvalidArgument.status(0))?;
            let settings = Settings {
                weight: a.weight,
                limit_pages: (a.limit_pages != NO_LIMIT).then_some(a.limit_pages),
                class: class_of(a.oom_class),
                supervisor: None,
                thread_limit: None,
            };
            let at = SlotRef::new(user.cspace, a.to);
            let made = caps::create_domain(at, &parent, name, settings).map_err(cap_error)?;
            info!(
                "Domains: `{}` made domain `{}` below `{}` ({} class, weight {})",
                user.process.name(),
                made.name(),
                parent.name(),
                made.class().name(),
                made.weight()
            );
            answer(label, 0, [0; 8])
        }
        abi::SHARE_NAMESPACE => {
            let a = ShareNamespaceArgs::decode(args)?;
            let domain = domain(user, slot, Rights::CONTROL)?;
            let with = self::domain(user, a.with, Rights::READ)?;
            domain.share_namespace(&with).map_err(|_| error(Kernel::InvalidArgument))?;
            answer(label, 0, [0; 8])
        }
        abi::ENCLOSE => {
            EncloseArgs::decode(args)?;
            domain(user, slot, Rights::CONTROL)?.enclose();
            answer(label, 0, [0; 8])
        }
        abi::SET_WEIGHT => {
            let a = SetWeightArgs::decode(args)?;
            let domain = domain(user, slot, Rights::CONTROL)?;
            domain.set_weight(a.weight).map_err(|err| match err {
                DomainError::InvalidArgument => Kernel::InvalidArgument.status(0),
                _ => error(Kernel::NoMemory),
            })?;
            answer(label, 0, [0; 8])
        }
        abi::SET_LIMIT => {
            let a = SetLimitArgs::decode(args)?;
            let domain = domain(user, slot, Rights::CONTROL)?;
            domain.set_limit_pages((a.limit_pages != NO_LIMIT).then_some(a.limit_pages));
            answer(label, 0, [0; 8])
        }
        abi::INFO => {
            InfoArgs::decode(args)?;
            let domain = domain(user, slot, Rights::READ)?;
            let results = InfoResults {
                oom_class: abi_class(domain.class()),
                weight: domain.weight(),
                threads: domain.threads(),
                oom_stops: domain.oom_stops(),
                usage_pages: domain.usage_pages(),
                peak_pages: domain.peak_pages(),
                limit_pages: domain.limit_pages(),
                refused: domain.refused(),
            };
            answer(label, InfoResults::WORDS, results.encode())
        }
        abi::CREATE_PROCESS => {
            let a = CreateProcessArgs::decode(args)?;
            let domain = domain_to_divide(user, slot)?;
            let to = SlotRef::new(user.cspace, a.to);
            super::process::create_in(&user.process, domain, a.slots, to)?;
            answer(label, 0, [0; 8])
        }
        abi::STOP => {
            StopArgs::decode(args)?;
            let domain = domain(user, slot, Rights::CONTROL)?;
            let threads = oom::stop_threads(&domain, false);
            info!(
                "Domains: `{}` stopped domain `{}` ({threads} threads)",
                user.process.name(),
                domain.name()
            );
            answer(label, StopResults::WORDS, StopResults { threads }.encode())
        }
        abi::PROCESSES => {
            let a = ProcessesArgs::decode(args)?;
            let domain = domain(user, slot, Rights::CONTROL)?;
            let to = SlotRef::new(user.cspace, a.to);
            let no_memory = |_| error(Kernel::NoMemory);
            let fs = crate::fs::procfs::make_scoped(domain).map_err(no_memory)?;
            let mount = Mount::apart(fs.clone(), "processes").map_err(no_memory)?;
            let at = Location::new(mount, fs.root());
            let object =
                FileObject::new(at, user.process.identity()).ok_or(error(Kernel::NoMemory))?;
            super::files::install_file(
                user,
                to,
                ObjectKind::Directory,
                Rights::READ,
                object,
                false,
            )?;
            answer(label, 0, [0; 8])
        }
        abi::SET_IO => {
            let a = SetIoArgs::decode(args)?;
            let domain = domain(user, slot, Rights::CONTROL)?;
            let rates = IoRates {
                read_bps: a.read_bps,
                write_bps: a.write_bps,
                read_iops: a.read_iops,
                write_iops: a.write_iops,
            };
            domain.set_io(a.weight, rates).map_err(|_| Kernel::InvalidArgument.status(0))?;
            answer(label, 0, [0; 8])
        }
        abi::SET_THREADS => {
            let a = SetThreadsArgs::decode(args)?;
            let domain = domain(user, slot, Rights::CONTROL)?;
            domain.set_thread_limit((a.limit != NO_THREAD_LIMIT).then_some(a.limit));
            answer(label, 0, [0; 8])
        }
        abi::USAGE => {
            UsageArgs::decode(args)?;
            let domain = domain(user, slot, Rights::READ)?;
            let used = domain.disk_use();
            let results = UsageResults {
                read_bytes: used.read_bytes,
                written_bytes: used.written_bytes,
                reads: used.reads,
                writes: used.writes,
                wait_ns: used.wait_ns,
                throttled_ns: used.throttled_ns,
                threads: domain.threads_within(),
                thread_limit: domain.thread_limit(),
            };
            answer(label, UsageResults::WORDS, results.encode())
        }
        abi::IO => {
            IoArgs::decode(args)?;
            let domain = domain(user, slot, Rights::READ)?;
            let IoRates { read_bps, write_bps, read_iops, write_iops } = domain.io_rates();
            let results = IoResults {
                weight: domain.io_weight(),
                read_bps,
                write_bps,
                read_iops,
                write_iops,
            };
            answer(label, IoResults::WORDS, results.encode())
        }
        abi::SET_CPU => {
            let a = SetCpuArgs::decode(args)?;
            let domain = domain(user, slot, Rights::CONTROL)?;
            let settings = CpuSettings {
                quota_ns: (a.quota_ns != NO_QUOTA).then_some(a.quota_ns),
                period_ns: a.period_ns,
                burst_ns: a.burst_ns,
                idle: a.idle,
            };
            let runs = domain.set_cpu(settings).map_err(|_| error(Kernel::InvalidArgument))?;
            if runs {
                hold::release(&domain);
            }
            sched::renew_grants(&domain);
            answer(label, 0, [0; 8])
        }
        abi::CPU => {
            CpuArgs::decode(args)?;
            let domain = domain(user, slot, Rights::READ)?;
            let settings = domain.cpu_settings();
            let results = CpuResults {
                quota_ns: settings.quota_ns.unwrap_or(NO_QUOTA),
                period_ns: settings.period_ns,
                burst_ns: settings.burst_ns,
                idle: settings.idle,
                weight: domain.weight(),
            };
            answer(label, CpuResults::WORDS, results.encode())
        }
        abi::CPU_USAGE => {
            CpuUsageArgs::decode(args)?;
            let domain = domain(user, slot, Rights::READ)?;
            let (user_ns, system_ns) = sched::domain_cpu_times(&domain);
            let counts = domain.quota_counts();
            let results = CpuUsageResults {
                user_ns,
                system_ns,
                periods: counts.periods,
                throttled_periods: counts.throttled_periods,
                throttled_ns: counts.throttled_ns,
                bursts: counts.bursts,
                burst_ns: counts.burst_ns,
            };
            answer(label, CpuUsageResults::WORDS, results.encode())
        }
        abi::SET_CPUS => {
            let a = SetCpusArgs::decode(args)?;
            let domain = domain(user, slot, Rights::CONTROL)?;
            let cpus = read_mask(a.cpus, 0)?;
            let nodes_changed =
                domain.set_cpus(&cpus, a.nodes).map_err(|_| Kernel::InvalidArgument.status(1))?;
            sched::place_within(&domain);
            if nodes_changed {
                memory::migrate::request(&domain);
            }
            answer(label, 0, [0; 8])
        }
        abi::CPUS => {
            let a = CpusArgs::decode(args)?;
            let domain = domain(user, slot, Rights::READ)?;
            let (own, nodes) = domain.own_cpus();
            write_mask(a.cpus, &own, 0)?;
            write_mask(a.effective, &domain.effective_cpus(&sched::online()), 1)?;
            let results = CpusResults {
                size: MASK_BYTES as u64,
                nodes: nodes.into(),
                effective_nodes: domain.effective_nodes().into(),
                unmoved_pages: memory::migrate::unmoved_pages(&domain),
            };
            answer(label, CpusResults::WORDS, results.encode())
        }
        abi::SET_FROZEN => {
            let a = SetFrozenArgs::decode(args)?;
            let domain = domain(user, slot, Rights::CONTROL)?;
            let all_held = if a.frozen {
                hold::freeze(&domain, a.wait_ns).map_err(|_| error(Kernel::Interrupted))?
            } else {
                hold::thaw(&domain);
                // A checkpoint of its spaces is over.
                super::memory::checkpoint::forget(&domain);
                true
            };
            answer(label, SetFrozenResults::WORDS, SetFrozenResults { all_held }.encode())
        }
        abi::FREEZING => {
            FreezingArgs::decode(args)?;
            let domain = domain(user, slot, Rights::READ)?;
            let (asked, effective) = domain.frozen();
            let frozen = effective && hold::all_frozen(&domain);
            answer(
                label,
                FreezingResults::WORDS,
                FreezingResults { asked, effective, frozen }.encode(),
            )
        }
        abi::SET_SERVER => {
            let a = SetServerArgs::decode(args)?;
            let domain = domain(user, slot, Rights::CONTROL)?;
            let process = process_in(user, a.process)?;
            if !DomainRef::ptr_eq(process.domain(), &domain) {
                return Err(Kernel::InvalidArgument.status(0));
            }
            if !hold::set_server(&domain, process.number()) {
                return Err(error(Kernel::Occupied));
            }
            process.account().set_serves(true);
            if let Some(space) = process.space() {
                space.set_serves();
            }
            info!("Domains: process {} serves domain `{}`", process.number(), domain.name());
            answer(label, 0, [0; 8])
        }
        abi::SETTLE => {
            let a = SettleArgs::decode(args)?;
            let domain = domain(user, slot, Rights::CONTROL)?;
            if !domain.frozen().1 {
                return Err(Kernel::InvalidArgument.status(0));
            }
            if user.process.domain().is_within(&domain) {
                return Err(Kernel::InvalidArgument.status(1));
            }
            // Pages its spaces' saves wrote before are written again.
            super::memory::checkpoint::forget(&domain);
            let (settled, unsettled) =
                hold::settle(&domain, a.wait_ns).map_err(|_| error(Kernel::Interrupted))?;
            answer(label, SettleResults::WORDS, SettleResults { settled, unsettled }.encode())
        }
        abi::PROCESS_OF => {
            let a = ProcessOfArgs::decode(args)?;
            let domain = domain(user, slot, Rights::CONTROL)?;
            // A zombie is in the tree alone once its own capability has
            // gone with its end.
            let process = objects::process_by_number(a.machine)
                .or_else(|| super::posix::member(a.machine))
                .filter(|process| process.domain().is_within(&domain))
                .ok_or(error(Kernel::NoSuchProcess))?;
            if process.has_exited() {
                give_ended(user, &process, a.to)?;
            } else {
                give_process(user, &process, a.to)?;
            }
            answer(label, 0, [0; 8])
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}

/// The process in `user`'s slot `slot`, with the control right.
fn process_in(user: &UserRef, slot: u32) -> Result<ProcessRef> {
    let (_, Object::Process(process)) =
        objects::lookup(user.cspace, slot, ObjectKind::Process, Rights::CONTROL)?
    else {
        return Err(error(Kernel::Gone));
    };
    Ok(process)
}

/// Puts in `user`'s slot `to` a capability to `process`, with the read
/// and control rights: a copy of the one the process holds to itself, so
/// that the process still ends when its own capabilities go, never when
/// this one does. A process made by `fork` holds its original there, with
/// every right; one whose own capability may not be passed on, or that
/// put another process's there, is refused as gone.
fn give_process(user: &UserRef, process: &ProcessRef, to: u32) -> Result<()> {
    let own = SlotRef::new(process.cspace(), SLOT_PROCESS);
    let is_own = |at: SlotRef| {
        matches!(objects::object_of(&caps::get(at).map_err(cap_error)?)?,
            Object::Process(found) if ProcessRef::ptr_eq(&found, process))
        .then_some(())
        .ok_or(error(Kernel::NoSuchProcess))
    };
    is_own(own)?;
    let to = SlotRef::new(user.cspace, to);
    let how = Derivation { rights: Rights::READ.union(Rights::CONTROL), ..Derivation::COPY };
    caps::derive(own, to, how).map_err(|err| match err {
        radix_cap::CapError::MissingRights(_) => error(Kernel::NoSuchProcess),
        err => cap_error(err),
    })?;
    // The process may have put another capability in its slot meanwhile.
    if let Err(err) = is_own(to) {
        let _ = caps::delete(to);
        return Err(err);
    }
    Ok(())
}

/// Puts in `user`'s slot `to` a capability to `process`, which has
/// exited, with the read and control rights. Its own capability space went
/// with its end, so the capability is one made for it here, as a process's
/// is made: no end waits on its capabilities any more, and the release of
/// this one ends nothing (`process::released`).
fn give_ended(user: &UserRef, process: &ProcessRef, to: u32) -> Result<()> {
    let mut object = Some(Object::Process(process.clone()));
    let rights = Rights::READ.union(Rights::CONTROL);
    let at = SlotRef::new(user.cspace, to);
    objects::create(at, ObjectKind::Process, rights, &mut object, None)?;
    Ok(())
}
