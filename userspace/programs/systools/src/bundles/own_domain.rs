// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The resource domain of a run's own (ADR 0630), and how it keeps a
//! bundle's program from the person's others (ADR 1481).
//!
//! A bundle's sandbox runs its program in `app-N`, and a Linux program
//! runs with its linuxd in `linux-N`, N the number of the process that
//! makes it. Both are below the session's domain in SLOT_DOMAIN,
//! `people/NAME`. What makes the domain has every right to it, so it can
//! make domains below it for parts of the run, with less memory, fewer
//! threads or a shorter time of their own. A [`Keeper`] ends what is in a domain
//! if its maker is killed.

use std::fs::File;
use std::io::{self, Read as _};
use std::os::fd::OwnedFd;

use radix_abi::capability::{self, ObjectKind};
use radix_abi::resource_domain::{self, NO_LIMIT, OomClass, WEIGHT_DEFAULT};
use radix_abi::{Status, directory, process, startup};
use sysapi::Pid;
use sysapi::kernel::new_descriptor;
use sysapi::process::Fork;

use super::folder::Dir;
use super::laying::failed;
use crate::proc::PROC;
use crate::signin::{self, Spares};
use crate::sys::SYS;

/// A run's domain, in a slot of its own for as long as this is kept. The
/// kernel's table holds the domain while a capability names it or a thread
/// runs in it: one without either takes no more part in a stop of the domain
/// above it or in the out-of-memory policy.
pub(crate) struct OwnDomain(Spares);

impl OwnDomain {
    /// Makes the run's domain, `KIND-N`, N this process's number. `None`
    /// where this process holds no domain to divide, as a service's program
    /// does not.
    ///
    /// # Errors
    ///
    /// When there is no slot for it or the kernel refuses, in words.
    pub(crate) fn make(kind: &str) -> Result<Option<OwnDomain>, String> {
        let held = capability::info(&SYS, startup::SLOT_DOMAIN);
        if !held.is_ok_and(|info| info.kind == ObjectKind::ResourceDomain) {
            return Ok(None);
        }
        let name = format!("{kind}-{}", std::process::id());
        let own = OwnDomain(Spares::new(1).map_err(|e| format!("no slot for its domain: {e}"))?);
        resource_domain::create(
            &SYS,
            startup::SLOT_DOMAIN,
            name.as_bytes(),
            WEIGHT_DEFAULT,
            NO_LIMIT,
            OomClass::App,
            own.slot(),
        )
        .map_err(failed(format!("making its domain {name}")))?;
        Ok(Some(own))
    }

    /// Makes the run's domain as [`OwnDomain::make`] does, for a program
    /// that may reach no other: its processes signal none outside it.
    ///
    /// # Errors
    ///
    /// As [`OwnDomain::make`]; and with `needed`, where this process holds no
    /// domain to divide, since the program would run among others.
    pub(crate) fn make_enclosed(kind: &str, needed: bool) -> Result<Option<OwnDomain>, String> {
        let own = OwnDomain::make(kind)?;
        match &own {
            Some(own) => resource_domain::enclose(&SYS, own.slot())
                .map_err(failed("keeping it from your other programs"))?,
            None if needed => {
                return Err("it cannot be kept from your other programs: this session holds no \
                            resource domain"
                    .into());
            }
            None => {}
        }
        Ok(own)
    }

    /// The slot that holds it, with every right.
    pub(crate) fn slot(&self) -> u32 {
        self.0.slot(0)
    }

    /// The numbers of the processes in it and below it, whoever started them.
    /// None while the kernel has no room to say. Their folder comes with the
    /// read right alone, so it is read itself and not by a copy.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub(crate) fn processes(&self) -> Vec<u64> {
        let folder =
            new_descriptor(|to| resource_domain::processes(&SYS, self.slot(), to)).map(Dir::from);
        let names = folder.ok().and_then(|folder| folder.into_names().ok()).unwrap_or_default();
        names.iter().filter_map(|name| name.parse().ok()).collect()
    }

    /// Whether a program runs in it or below it.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub(crate) fn is_used(&self) -> bool {
        resource_domain::usage(&SYS, self.slot()).is_ok_and(|usage| usage.threads > 0)
    }

    /// Kills all that runs in it and below it, at once: nothing there can
    /// start a process that is missed.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub(crate) fn stop(&self) {
        // It fails for no domain that this holds with every right.
        let _ = resource_domain::stop(&SYS, self.slot());
    }
}

/// A copy of the runner that ends whatever is in a domain once the runner is
/// gone, however it ended: a runner that is killed ends nothing itself, and
/// what runs there would go on with nobody to see it. It is in a session of its
/// own, so that what is sent to the runner's group or comes from its terminal
/// does not reach it.
pub(crate) struct Keeper {
    /// The runner's end of a pipe that nothing is written to. It closes with
    /// the runner.
    alive: Option<OwnedFd>,
    process: Pid,
    /// The slot of the domain.
    domain: u32,
}

impl Keeper {
    /// Starts it, for the domain in slot `domain`, which is there for longer
    /// than this. The runner has one thread until then. What it holds, such as
    /// a lock, this holds too, until it has ended the domain.
    ///
    /// # Errors
    ///
    /// When there is no room for a pipe or a process.
    pub(crate) fn start(domain: u32) -> io::Result<Keeper> {
        let (gone, alive) = sysapi::fd::pipe()?;
        let process = match sysapi::process::fork()? {
            Fork::Parent(process) => process,
            Fork::Child => {
                drop(alive);
                // It leads no group yet, so this cannot be refused.
                let _ = sysapi::process::new_session();
                // The end of the pipe, or no way to wait for it: both end the
                // domain.
                let _ = File::from(gone).read(&mut [0]);
                let _ = resource_domain::stop(&SYS, domain);
                sysapi::process::exit_now(0)
            }
        };
        Ok(Keeper { alive: Some(alive), process, domain })
    }

    /// Whether it still runs. Without it, what is in the domain would outlive
    /// a runner that is killed.
    pub(crate) fn is_there(&self) -> bool {
        // One that was waited for before is not.
        matches!(sysapi::process::try_wait(self.process), Ok(None))
    }
}

impl Drop for Keeper {
    /// Has it end, and waits: it has what the runner holds too, such as the
    /// lock of a box's name, which the next run takes.
    fn drop(&mut self) {
        drop(self.alive.take());
        let _ = sysapi::process::wait(self.process);
        // One that somebody killed has ended nothing.
        let _ = resource_domain::stop(&SYS, self.domain);
    }
}

/// Makes a process in `to`, in the domain in slot `domain` if the run has
/// one.
///
/// # Errors
///
/// As radix-process(2)'s `create`.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub(crate) fn make_process(domain: Option<u32>, to: u32) -> Result<(), Status> {
    match domain {
        Some(domain) => resource_domain::create_process(&SYS, domain, signin::SLOTS, to),
        None => {
            process::create(&SYS, startup::SLOT_PROCESS, ObjectKind::Process, signin::SLOTS, to)
        }
    }
}

/// Attaches `/processes` in the view `view` with the folders of the processes
/// in `domain` and below it alone, by way of the empty slot `scratch`.
///
/// # Errors
///
/// When the kernel refuses, in words.
pub(crate) fn attach_processes(domain: u32, view: u32, scratch: u32) -> Result<(), String> {
    resource_domain::processes(&SYS, domain, scratch).map_err(failed("listing its processes"))?;
    let at = PROC.trim_start_matches('/').as_bytes();
    let attached = directory::attach(&SYS, view, at, scratch, false);
    let _ = capability::delete(&SYS, scratch);
    attached.map_err(failed(format!("attaching {PROC}")))
}
