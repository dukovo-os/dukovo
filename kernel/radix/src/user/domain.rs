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
//! (`super::hold`), as Hull's `pause` freezes a container.

use radix_abi::errors::Kernel;
use radix_abi::resource_domain::{
    self as abi, CpuArgs, CpuResults, CpuUsageArgs, CpuUsageResults, CreateArgs, CreateProcessArgs,
    FreezingArgs, FreezingResults, InfoArgs, InfoResults, IoArgs, IoResults, NAME_MAX, NO_LIMIT,
    NO_QUOTA, NO_THREAD_LIMIT, OomClass as AbiClass, ProcessesArgs, SetCpuArgs, SetFrozenArgs,
    SetFrozenResults, SetIoArgs, SetLimitArgs, SetThreadsArgs, SetWeightArgs, ShareNamespaceArgs,
    StopArgs, StopResults, UsageArgs, UsageResults,
};
use radix_cap::{ObjectKind, Rights, SlotRef};
use radix_hal::UserMode;
use radix_klog::info;
use radix_vfs::mount::{Location, Mount};

use super::methods::{Answer, answer};
use super::{Result, UserRef, cap_error, error, hold};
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
            let name = core::str::from_utf8(&bytes[..len])
                .map_err(|_| Kernel::InvalidArgument.status(0))?;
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
        abi::SET_FROZEN => {
            let a = SetFrozenArgs::decode(args)?;
            let domain = domain(user, slot, Rights::CONTROL)?;
            let all_held = if a.frozen {
                hold::freeze(&domain, a.wait_ns).map_err(|_| error(Kernel::Interrupted))?
            } else {
                hold::thaw(&domain);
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
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}
