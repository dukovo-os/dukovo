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
//! threads or a shorter time of their own.

use radix_abi::capability::{self, ObjectKind};
use radix_abi::resource_domain::{self, NO_LIMIT, OomClass, WEIGHT_DEFAULT};
use radix_abi::{Status, directory, process, startup};
use sysapi::kernel::new_descriptor;

use super::folder::Dir;
use super::run::sandbox::failed;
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
                .map_err(failed("keeping it from your other programs".into()))?,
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
    pub(crate) fn processes(&self) -> Vec<u64> {
        let folder =
            new_descriptor(|to| resource_domain::processes(&SYS, self.slot(), to)).map(Dir::from);
        let names = folder.ok().and_then(|folder| folder.into_names().ok()).unwrap_or_default();
        names.iter().filter_map(|name| name.parse().ok()).collect()
    }

    /// Whether a program runs in it or below it.
    pub(crate) fn is_used(&self) -> bool {
        resource_domain::usage(&SYS, self.slot()).is_ok_and(|usage| usage.threads > 0)
    }

    /// Kills all that runs in it and below it, at once: nothing there can
    /// start a process that is missed.
    pub(crate) fn stop(&self) {
        // It fails for no domain that this holds with every right.
        let _ = resource_domain::stop(&SYS, self.slot());
    }
}

/// Makes a process in `to`, in the domain in slot `domain` if the run has
/// one.
///
/// # Errors
///
/// As radix-process(2)'s `create`.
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
    resource_domain::processes(&SYS, domain, scratch)
        .map_err(failed("listing its processes".into()))?;
    let at = PROC.trim_start_matches('/').as_bytes();
    let attached = directory::attach(&SYS, view, at, scratch, false);
    let _ = capability::delete(&SYS, scratch);
    attached.map_err(failed(format!("attaching {PROC}")))
}
