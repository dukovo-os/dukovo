// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Starts a child with less than its app, with the kernel's own calls.
//!
//! All of an app's children are in one domain, `less-N`, which an app cannot
//! reach, and which a [`Keeper`] empties if this process is killed. Each child
//! has a domain `less-N/K` below it, with its limits, enclosed, so that it
//! signals nobody outside it. Its view is made from nothing: the system's own
//! places to read, a `/tmp` in memory that is charged to its domain, and the
//! folders that its app handed over. It is given that view, its three streams
//! and random numbers, and the app's network if the app asked for it; no memory
//! that it could run, no domain to divide, and not the system's log, where it
//! could write what reads like another program's.
//!
//! If one of these cannot be made no child starts: none is left out. The
//! sentence that the app gets names the step, and the kernel's word for why.

use std::os::fd::OwnedFd;
use std::os::unix::process::ExitStatusExt;

use radix_abi::capability::{self, ObjectKind, Rights};
use radix_abi::directory::{self, FileKind, OpenFlags};
use radix_abi::errors::Kernel as Error;
use radix_abi::resource_domain::{self, NO_LIMIT, OomClass, WEIGHT_DEFAULT};
use radix_abi::{Status, file, network, process, startup};
use sysapi::Pid;
use sysapi::dir::Dir;
use sysapi::kernel::{new_descriptor, slot_of};
use sysapi::less::{Ended, HOME, MEMORY_MOST, Refused, Signal, THREADS_MOST, Why};

use super::serving::Children;
use super::{Given, Plan};
use crate::bundled;
use crate::bundles::laying::{self, GIVEN, Has, READ_ONLY};
use crate::bundles::own_domain::{self, Keeper, OwnDomain};
use crate::bundles::run;
use crate::signin::{self, Spares};
use crate::sys::{SYS, status_name};

/// A page of memory, in which a domain's limit counts.
const PAGE: u64 = 4096;

/// The share of a child that gives way, at the processors and the disks: a
/// tenth of what each other child has where there is not enough for all.
const GIVES_WAY: u32 = WEIGHT_DEFAULT / 10;

/// The system's places in a child's view: whether each is a folder, and
/// whether it may be written to. It is what an app finds too
/// ([`run::ALWAYS`]), without what starts other programs for it.
pub(super) const PLACES: [(&str, bool, bool); 11] = [
    ("/system/commands", true, false),
    ("/system/libraries", true, false),
    ("/system/resources", true, false),
    ("/system/settings", true, false),
    ("/system/live/network", true, false),
    ("/kernel", true, false),
    ("/devices/null", false, true),
    ("/devices/zero", false, false),
    ("/devices/random", false, false),
    ("/devices/urandom", false, false),
    ("/devices/memory", false, true),
];

/// Opens what may be a pipe, which would wait for its other end.
const WITHOUT_WAITING: OpenFlags =
    OpenFlags(OpenFlags::NON_BLOCKING.bits() | OpenFlags::NO_TERMINAL.bits());

/// What starts an app's children.
pub(super) struct Kernel {
    /// None where this session holds no domain to divide.
    all: Option<All>,
    /// The root, to read and to change, without control or the bypass right.
    root: OwnedFd,
    /// The links that every view has.
    links: Vec<(String, Vec<u8>)>,
    /// What every child's environment has.
    environment: Vec<String>,
    network: bool,
    /// How many were started.
    count: u64,
}

/// The domain of an app's children.
struct All {
    /// It goes first: it empties the domain, which has to be there.
    keeper: Keeper,
    domain: OwnDomain,
}

/// A child that was started.
pub(super) struct Started {
    domain: OwnedFd,
    number: Pid,
    /// It was waited for: its number may be another's.
    waited: bool,
}

/// The slots that a child is made in. Nothing else is opened while they are
/// empty, as it would land in one.
struct Slots {
    view: u32,
    given: u32,
    scratch: u32,
    memory: u32,
    program: u32,
    child: u32,
}

/// The child that could not be started for `why`, after `what` was tried.
fn refused(why: Why, what: impl Into<String>) -> impl FnOnce(Status) -> Refused {
    let what = what.into();
    move |status| Refused::new(why, format!("{what}: {}", status_name(status.0)))
}

fn failed(what: &str) -> impl FnOnce(Status) -> Refused {
    refused(Why::Failed, what)
}

/// `path` as a view has it, from its root.
fn beneath(path: &str) -> &[u8] {
    match path.trim_start_matches('/') {
        "" => b".",
        path => path.as_bytes(),
    }
}

impl Kernel {
    /// Gets ready to start children with the network that is asked for, which
    /// is the app's. This process lets go of any other, so that no mistake
    /// gives it to a child. It has one thread until then.
    ///
    /// # Errors
    ///
    /// What cannot be made, in words.
    pub(super) fn new(outbound: bool, local: bool) -> Result<Kernel, String> {
        let all = match OwnDomain::make_enclosed("less", false)? {
            Some(domain) => {
                let slot = domain.slot();
                resource_domain::set_limit(&SYS, slot, MEMORY_MOST / PAGE)
                    .and_then(|()| resource_domain::set_threads(&SYS, slot, THREADS_MOST))
                    .map_err(laying::failed("limiting its children"))?;
                let keeper =
                    Keeper::start(slot).map_err(|err| format!("what ends its children: {err}"))?;
                Some(All { keeper, domain })
            }
            None => None,
        };
        keep_network(outbound, local)?;
        let rights =
            capability::info(&SYS, startup::SLOT_ROOT).map_err(laying::failed("the root"))?.rights;
        let narrowed = Rights(rights.bits() & GIVEN.bits());
        let root =
            new_descriptor(|to| capability::derive(&SYS, startup::SLOT_ROOT, to, narrowed, 0))
                .map_err(laying::failed("narrowing the root"))?;
        let user = bundled::account(sysapi::process::uid())?;
        // A child has no terminal, whatever this one was started at.
        let mut caller = run::caller_environment();
        caller.retain(|(name, _)| name != "TERM");
        Ok(Kernel {
            all,
            root,
            links: laying::links(&["/", "/system"]),
            environment: run::environment(&user, HOME, &caller),
            network: outbound || local,
            count: 0,
        })
    }

    /// The child's domain, with its limits, which nothing in it can change.
    fn make_domain(&mut self, plan: &Plan) -> Result<OwnedFd, Refused> {
        let Some(all) = &self.all else {
            return Err(Refused::new(
                Why::NotHere,
                "a child cannot be kept apart here: this session holds no resource domain",
            ));
        };
        self.count += 1;
        let (name, within) = (self.count.to_string(), all.domain.slot());
        let pages = plan.memory.div_ceil(PAGE);
        let weight = if plan.gives_way { GIVES_WAY } else { WEIGHT_DEFAULT };
        let domain = new_descriptor(|to| {
            let class = OomClass::App;
            let name = name.as_bytes();
            resource_domain::create(&SYS, within, name, weight, pages, class, to)
        });
        let domain = domain.map_err(|status| {
            // The tree of domains is as deep as it may be.
            let deep = Error::from_status(status) == Some(Error::InvalidArgument);
            let why = if deep { Why::NotHere } else { Why::Failed };
            refused(why, "making a child's domain")(status)
        })?;
        resource_domain::set_threads(&SYS, slot_of(&domain), plan.threads)
            .map_err(failed("limiting its threads"))?;
        if plan.gives_way {
            let (slot, free) = (slot_of(&domain), NO_LIMIT);
            resource_domain::set_io(&SYS, slot, GIVES_WAY, free, free, free, free)
                .map_err(failed("having it give way at the disks"))?;
        }
        resource_domain::enclose(&SYS, slot_of(&domain)).map_err(failed("keeping it apart"))?;
        Ok(domain)
    }

    /// Makes the view in `s.view`, all but the app's folders.
    fn lay_out(&self, plan: &Plan, domain: u32, s: &Slots) -> Result<(), Refused> {
        let root = slot_of(&self.root);
        directory::make_view(&SYS, root, s.view).map_err(failed("making its view"))?;
        for (path, folder, write) in PLACES {
            self.lay(path, folder, write, s)?;
        }
        for path in run::NETWORK.iter().filter(|_| plan.network && self.network) {
            self.lay(path, true, false, s)?;
        }
        own_domain::attach_processes(domain, s.view, s.scratch)
            .map_err(|why| Refused::new(Why::Failed, why))?;
        for (at, target) in laying::STREAMS {
            directory::attach_link(&SYS, s.view, at, target)
                .map_err(failed("linking its streams"))?;
        }
        self.make_memory(plan, domain, s)?;
        for (at, target) in &self.links {
            // A name the view has already keeps what it has.
            let _ = directory::attach_link(&SYS, s.view, at.as_bytes(), target);
        }
        Ok(())
    }

    /// Attaches the system's place `path`, unless this system lacks it.
    fn lay(&self, path: &str, folder: bool, write: bool, s: &Slots) -> Result<(), Refused> {
        let kind = if folder { OpenFlags::DIRECTORY } else { OpenFlags::NONE };
        let flags = kind.union(OpenFlags::NO_FOLLOW);
        let rights = if write { GIVEN } else { READ_ONLY };
        match directory::open(&SYS, slot_of(&self.root), beneath(path), flags, rights, s.scratch, 0)
        {
            Ok(_) => {}
            Err(status) if is_missing(status) => return Ok(()),
            Err(status) => return Err(failed(&format!("opening {path}"))(status)),
        }
        directory::attach(&SYS, s.view, beneath(path), s.scratch, false)
            .map_err(failed(&format!("attaching {path}")))?;
        empty(s.scratch)
    }

    /// Makes the child's `/tmp`, with its home and the small files, and
    /// attaches it. What is in it is the child's memory, and half of that is
    /// left to its programs.
    fn make_memory(&self, plan: &Plan, domain: u32, s: &Slots) -> Result<(), Refused> {
        let root = slot_of(&self.root);
        directory::temporary_filesystem(&SYS, root, s.memory, plan.memory / 2, domain)
            .map_err(failed("making its /tmp"))?;
        make_folders(HOME, s.memory)?;
        for file in &plan.files {
            if let Some((folders, _)) = file.at.rsplit_once('/') {
                make_folders(folders, s.memory)?;
            }
            let what = format!("making {}", file.at);
            let flags = OpenFlags::CREATE.union(OpenFlags::EXCLUSIVE).union(OpenFlags::NO_FOLLOW);
            let at = in_tmp(&file.at);
            directory::open(&SYS, s.memory, at, flags, Rights::WRITE, s.scratch, 0o600)
                .map_err(refused(Why::Wrong, &*what))?;
            write_whole(s.scratch, file.text.as_bytes()).map_err(failed(&what))?;
            empty(s.scratch)?;
        }
        directory::attach(&SYS, s.view, b"tmp", s.memory, false)
            .map_err(failed("attaching its /tmp"))
    }

    /// Makes the child in `s`, and starts it: its process's number.
    fn make(&self, plan: &Plan, given: &Given, domain: u32, s: &Slots) -> Result<Pid, Refused> {
        self.lay_out(plan, domain, s)?;
        let (streams, folders) = given;
        for (place, folder) in plan.folders.iter().zip(folders) {
            // A folder that is the app's view's own, on the way to a place
            // that is covered there, is refused: it would show what the app
            // does not see. Who listens in one, the app itself too, is not
            // for the child to speak with.
            let has = Has { write: place.change, sockets: false };
            laying::attach_handed(s.view, [s.scratch, s.given], &place.at, folder, has)
                .map_err(|why| Refused::new(Why::Folder, why))?;
        }
        // Only through the view, by which the child reaches no program that
        // its app does not.
        let program = &plan.program;
        let why = || refused(Why::Program, &**program);
        let opened = directory::open(
            &SYS,
            s.view,
            beneath(program),
            WITHOUT_WAITING,
            READ_ONLY,
            s.program,
            0,
        );
        if opened.map_err(why())?.kind != FileKind::File {
            return Err(Refused::new(Why::Program, format!("{program} is no program")));
        }
        let folder = beneath(&plan.starts_in);
        directory::open(&SYS, s.view, folder, OpenFlags::DIRECTORY, READ_ONLY, s.scratch, 0)
            .map_err(refused(Why::Folder, &*plan.starts_in))?;
        empty(s.scratch)?;
        resource_domain::create_process(&SYS, domain, signin::SLOTS, s.child)
            .map_err(failed("making its process"))?;
        let number = process::info(&SYS, s.child).map_err(failed("its number"))?.number;
        let number = number.try_into().map_err(|_| Refused::new(Why::Failed, "its number"))?;
        // Without control: nothing more is attached to it.
        capability::derive(&SYS, s.view, s.given, GIVEN, 0)
            .map_err(failed("narrowing its view"))?;
        let mut shares =
            vec![(s.given, startup::SLOT_ROOT), (startup::SLOT_RANDOM, startup::SLOT_RANDOM)];
        shares.extend(streams.iter().map(slot_of).zip(startup::SLOT_FD_BASE..));
        if plan.network {
            let held = network_slots().filter(|slot| capability::info(&SYS, *slot).is_ok());
            shares.extend(held.map(|slot| (slot, slot)));
        }
        for (from, to) in shares {
            process::share(&SYS, s.child, from, to, Rights::ALL, 0)
                .map_err(failed("giving it its capabilities"))?;
        }
        let words = std::iter::once(program).chain(&plan.arguments);
        let words: Vec<&[u8]> = words.map(String::as_bytes).collect();
        let environment = self.environment_for(plan);
        let block = signin::exec_block_in(
            plan.starts_in.as_bytes(),
            program.as_bytes(),
            &words,
            &environment,
        );
        process::exec(&SYS, s.child, s.program, &block).map_err(why())?;
        Ok(number)
    }

    /// What every child has, but for what the app set otherwise.
    fn environment_for(&self, plan: &Plan) -> Vec<String> {
        let asked = &plan.environment;
        let is_asked = |setting: &&String| {
            asked.iter().any(|(name, _)| {
                setting.strip_prefix(name.as_str()).is_some_and(|rest| rest.starts_with('='))
            })
        };
        let kept = self.environment.iter().filter(|setting| !is_asked(setting)).cloned();
        kept.chain(asked.iter().map(|(name, value)| format!("{name}={value}"))).collect()
    }
}

impl Children for Kernel {
    type Child = Started;

    fn start(&mut self, plan: &Plan, given: Given) -> Result<Started, Refused> {
        let domain = self.make_domain(plan)?;
        // Whatever is in them goes with them, and with `given` what came from
        // the app.
        let spares =
            Spares::new(6).map_err(|err| Refused::new(Why::Failed, format!("no slots: {err}")))?;
        let [view, given_view, scratch, memory, program, child] =
            [0, 1, 2, 3, 4, 5].map(|index| spares.slot(index));
        let slots = Slots { view, given: given_view, scratch, memory, program, child };
        let number = self.make(plan, &given, slot_of(&domain), &slots)?;
        Ok(Started { domain, number, waited: false })
    }

    fn signal(&mut self, child: &Started, signal: Signal) {
        if child.waited {
            return;
        }
        let number = match signal {
            Signal::Interrupt => libc::SIGINT,
            Signal::End => libc::SIGTERM,
            Signal::Kill => libc::SIGKILL,
        };
        // One that is ending hears nothing.
        let _ = sysapi::process::kill(child.number, number);
    }

    fn ended(&mut self, child: &mut Started) -> Option<Ended> {
        // One that cannot be waited for is gone.
        let status = sysapi::process::try_wait(child.number).transpose()?;
        child.waited = true;
        let refused = resource_domain::info(&SYS, slot_of(&child.domain)).map(|info| info.refused);
        let status = status.ok();
        Some(Ended {
            status: status.and_then(|status| status.code()),
            signal: status.and_then(|status| status.signal()),
            out_of_memory: refused.is_ok_and(|refused| refused > 0),
            out_of_time: false,
        })
    }

    fn end(&mut self, child: &Started) {
        let domain = slot_of(&child.domain);
        let listed = new_descriptor(|to| resource_domain::processes(&SYS, domain, to));
        // Without the list they are stopped when their time is over.
        // It comes with the read right alone, so it is read itself, not by a copy.
        let Ok(names) =
            listed.map_err(sysapi::kernel::io_error).map(Dir::from).and_then(Dir::into_names)
        else {
            return;
        };
        for number in names.iter().filter_map(|name| name.parse().ok()) {
            let _ = sysapi::process::kill(number, libc::SIGTERM);
        }
    }

    fn stop(&mut self, child: &Started) {
        let _ = resource_domain::stop(&SYS, slot_of(&child.domain));
    }

    fn is_empty(&mut self, child: &Started) -> bool {
        // Only a domain that is gone says nothing.
        resource_domain::usage(&SYS, slot_of(&child.domain))
            .map_or(true, |usage| usage.threads == 0)
    }

    fn are_kept(&mut self) -> bool {
        // Without a domain there are none.
        self.all.as_ref().is_none_or(|all| all.keeper.is_there())
    }
}

/// Makes the folder `path` of `/tmp`, and those on the way, for its owner
/// alone in the memory in slot `memory`.
fn make_folders(path: &str, memory: u32) -> Result<(), Refused> {
    let below = path.strip_prefix("/tmp/").unwrap_or_default();
    let ends = below.match_indices('/').map(|(end, _)| end).chain([below.len()]);
    for folder in ends.map(|end| &below[..end]).filter(|folder| !folder.is_empty()) {
        match directory::make_directory(&SYS, memory, folder.as_bytes(), 0o700) {
            Err(status) if !is_there(status) => {
                return Err(refused(Why::Wrong, format!("making /tmp/{folder}"))(status));
            }
            _ => {}
        }
    }
    Ok(())
}

/// `path` from `/tmp` on.
fn in_tmp(path: &str) -> &[u8] {
    path.strip_prefix("/tmp/").unwrap_or(path).as_bytes()
}

/// Writes all of `bytes` to the file in slot `to`.
fn write_whole(to: u32, mut bytes: &[u8]) -> Result<(), Status> {
    let mut at = 0;
    while !bytes.is_empty() {
        let written = file::write(&SYS, to, at, bytes)?.count;
        if written == 0 {
            // No room, or there would be no end to this.
            return Err(Error::NoMemory.status(0));
        }
        at += written;
        bytes =
            usize::try_from(written).ok().and_then(|written| bytes.get(written..)).unwrap_or(&[]);
    }
    Ok(())
}

/// Lets go of what is in `slot`.
fn empty(slot: u32) -> Result<(), Refused> {
    capability::delete(&SYS, slot).map_err(failed("letting go of a place"))
}

fn is_missing(status: Status) -> bool {
    sysapi::kernel::io_error(status).raw_os_error() == Some(libc::ENOENT)
}

fn is_there(status: Status) -> bool {
    sysapi::kernel::io_error(status).raw_os_error() == Some(libc::EEXIST)
}

fn network_slots() -> std::ops::Range<u32> {
    startup::SLOT_NETWORK..startup::SLOT_NETWORK + startup::NETWORK_SLOTS
}

/// Keeps of this process's network what its app has: to connect beyond this
/// computer's networks (`outbound`) and to them (`local`), and no port to
/// listen on.
fn keep_network(outbound: bool, local: bool) -> Result<(), String> {
    let reach = (if outbound { Rights::SEND.bits() } else { 0 })
        | (if local { Rights::LOCAL.bits() } else { 0 });
    let spare = Spares::new(1).map_err(|err| format!("no slot: {err}"))?;
    let narrowed = spare.slot(0);
    let fails = || laying::failed("narrowing its network");
    for slot in network_slots() {
        let Ok(held) = capability::info(&SYS, slot) else { continue };
        // In a box, all of the network that there is.
        if held.kind == ObjectKind::NetworkSpace && reach != 0 {
            continue;
        }
        let rights = Rights::from_bits(held.rights.bits() & reach).filter(|has| !has.is_empty());
        if let Some(rights) = rights.filter(|_| held.kind == ObjectKind::Network) {
            let rights = rights.union(Rights::COPY).union(Rights::TRANSFER);
            let ports = network::ports(&SYS, slot).map_err(fails())?;
            network::restrict(&SYS, slot, narrowed, ports.first, ports.count, rights)
                .map_err(fails())?;
            capability::delete(&SYS, slot).map_err(fails())?;
            capability::derive(&SYS, narrowed, slot, rights, 0).map_err(fails())?;
            capability::delete(&SYS, narrowed).map_err(fails())?;
        } else {
            capability::delete(&SYS, slot).map_err(fails())?;
        }
    }
    Ok(())
}
