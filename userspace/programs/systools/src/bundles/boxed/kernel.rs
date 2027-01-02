// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Makes a box of what [`super::layout`] planned, with the kernel's own
//! calls, and runs its program.
//!
//! The view is a new one (radix-directory(2)), with every place locked, and
//! no socket in a folder of the person's is reached (ADR 1482). The program
//! is in a resource domain of the run's, so that `/processes` has the box's
//! processes alone, and all of them end with the program. The domain is
//! enclosed (ADR 1481), and the program leads a session on the box's own
//! terminal ([`super::terminal`]), so that a signal from the box, which
//! reaches the processes of its domain and of its session (ADR 0526), reaches
//! none outside. A process of the runner's own ([`Keeper`]) ends the domain if
//! the runner is killed. The program is in a network space with a loopback of
//! its own (ADR 0638), and on a segment that leads to the internet only if the
//! box has it, and never to this computer. It is given
//! no capability of the runner's but the view, its streams that are no
//! terminal, the network space and the one that lets a program ask for
//! executable memory.
//!
//! If one of these cannot be made the box does not start: none is left out.
//! The sentence names the step, and the kernel's word for why.

use std::fs::File;
use std::io::{self, Read as _};
use std::os::fd::OwnedFd;

use radix_abi::capability::{self, ObjectKind, Rights};
use radix_abi::directory::{self, OpenFlags};
use radix_abi::resource_domain::{self, NO_LIMIT, OomClass, WEIGHT_DEFAULT};
use radix_abi::{Status, network, network_space, process, startup};
use sysapi::Pid;
use sysapi::cards::through_slots;
use sysapi::process::Fork;

use super::relay::Served;
use super::terminal::Terminal;
use super::{From, Laid};
use crate::elevate;
use crate::signin::{self, Spares};
use crate::sys::{self, SYS};

/// The shell that starts what runs in the box.
const SHELL: &str = "/system/commands/nukesh";

/// To copy and pass on, as `fork` and `exec` need.
const KEPT: Rights = Rights::COPY.union(Rights::TRANSFER);
/// To read, too: never the bypass right, and never control.
const READ_ONLY: Rights = Rights::READ.union(KEPT);
/// To change, too.
const GIVEN: Rights = Rights::WRITE.union(READ_ONLY);

/// A box to start.
pub(super) struct Start<'a> {
    pub(super) view: &'a [Laid],
    pub(super) arguments: &'a [String],
    pub(super) environment: &'a [String],
    /// The folder the program starts in.
    pub(super) folder: &'a str,
    pub(super) internet: bool,
}

/// The slots that the box is made in.
struct Slots {
    base: u32,
    view: u32,
    given: u32,
    scratch: u32,
    domain: u32,
    child: u32,
    network: u32,
    space: u32,
}

fn failed(what: &str) -> impl Fn(Status) -> String {
    move |status| format!("{what}: {}", sys::status_name(status.0))
}

/// A copy of the runner that ends whatever is in the box's domain once the
/// runner is gone, however it ended: a runner that is killed ends nothing
/// itself, and what runs in the box would go on with nobody to see it. It is in
/// a session of its own, so that what is sent to the runner's group or comes
/// from its terminal does not reach it.
struct Keeper {
    /// The runner's end of a pipe that nothing is written to. It closes with
    /// the runner.
    alive: Option<OwnedFd>,
    process: Pid,
}

impl Keeper {
    /// Starts it, for the domain in slot `domain`. The runner has one thread
    /// until then, and holds nothing but its lock and its own streams.
    fn start(domain: u32) -> io::Result<Keeper> {
        let (gone, alive) = sysapi::fd::pipe()?;
        let process = match sysapi::process::fork()? {
            Fork::Parent(process) => process,
            Fork::Child => {
                drop(alive);
                // It leads no group yet, so this cannot be refused.
                let _ = sysapi::process::new_session();
                // The end of the pipe, or no way to wait for it: both end the
                // box.
                let _ = File::from(gone).read(&mut [0]);
                let _ = resource_domain::stop(&SYS, domain);
                sysapi::process::exit_now(0)
            }
        };
        Ok(Keeper { alive: Some(alive), process })
    }
}

impl Drop for Keeper {
    /// Has it end, and waits: it has the lock of the box's name too, which the
    /// next run takes.
    fn drop(&mut self) {
        drop(self.alive.take());
        // One that somebody killed is gone as well.
        let _ = sysapi::process::wait(self.process);
    }
}

/// Runs the box, with the relay that `serves` starts: the exit status of its
/// program, as a shell gives it.
///
/// # Errors
///
/// Which step of making it failed, and why.
pub(super) fn run(
    start: &Start<'_>,
    serves: impl FnOnce() -> Result<Served, String>,
) -> Result<i32, String> {
    let no_slots = |err: io::Error| format!("no slots: {err}");
    let own = Spares::new(1).map_err(no_slots)?;
    let domain = own.slot(0);
    make_domain(domain)?;
    let _keeper = Keeper::start(domain).map_err(|err| format!("what ends it: {err}"))?;
    // The relay has a thread, and a process with two makes no copy of itself.
    let served = serves()?;
    // Opened before the slots are taken: an empty one is a free descriptor
    // to the C library.
    let shell = File::open(SHELL).map_err(|err| format!("{SHELL}: {err}"))?;
    let terminal =
        Terminal::open(elevate::standard()).map_err(|err| format!("its terminal: {err}"))?;
    let links = root_links();
    let spares = Spares::new(7).map_err(no_slots)?;
    let [base, view, given, scratch, child, network, space] =
        [0, 1, 2, 3, 4, 5, 6].map(|index| spares.slot(index));
    let s = Slots { base, view, given, scratch, domain, child, network, space };
    let made = lay_out(start, &links, &s)
        .and_then(|()| make_network(start.internet, &s))
        .and_then(|()| start_program(start, &shell, &terminal, &s));
    let code = made.and_then(|number| {
        // From here on no slot of these is made or let go of until the
        // runner ends, so a connection that lands in an empty one stays.
        served.open();
        let number = number.try_into().map_err(|_| "its number is none".to_owned())?;
        terminal.relay(number).map_err(|err| format!("its terminal: {err}"))
    });
    // Whatever is left in the box ends with its program. None is left in one
    // whose program never started.
    let _ = resource_domain::stop(&SYS, s.domain);
    code
}

/// The run's domain, below the session's and enclosed, in the slot `domain`.
fn make_domain(domain: u32) -> Result<(), String> {
    let name = format!("box-{}", std::process::id());
    resource_domain::create(
        &SYS,
        startup::SLOT_DOMAIN,
        name.as_bytes(),
        WEIGHT_DEFAULT,
        NO_LIMIT,
        OomClass::App,
        domain,
    )
    .map_err(failed("a box starts only in a session: making its domain"))?;
    resource_domain::enclose(&SYS, domain).map_err(failed("keeping it from your other programs"))
}

/// The links of the root, by name, so that `/bin/sh` and `/usr/bin/env`
/// lead where they do.
fn root_links() -> Vec<(String, Vec<u8>)> {
    let Ok(entries) = std::fs::read_dir("/") else { return Vec::new() };
    let entries = entries.flatten().filter_map(|entry| {
        let target = std::fs::read_link(entry.path()).ok()?;
        let name = entry.file_name().into_string().ok()?;
        Some((name, target.into_os_string().into_encoded_bytes()))
    });
    entries.collect()
}

/// Makes the view in `s.view`, and in `s.given` what the program gets of it.
fn lay_out(start: &Start<'_>, links: &[(String, Vec<u8>)], s: &Slots) -> Result<(), String> {
    let rights = capability::info(&SYS, startup::SLOT_ROOT).map_err(failed("the root"))?.rights;
    let narrowed = Rights(rights.bits() & GIVEN.bits());
    capability::derive(&SYS, startup::SLOT_ROOT, s.base, narrowed, 0)
        .map_err(failed("narrowing the root"))?;
    directory::make_view(&SYS, s.base, s.view).map_err(failed("making its view"))?;
    for place in start.view {
        lay(place, s)?;
    }
    let devices = [
        (&b"devices/ptmx"[..], &b"pts/ptmx"[..]),
        (b"devices/tty", b"../system/live/box/devices/tty"),
        (b"devices/stdin", b"/processes/self/fd/0"),
        (b"devices/stdout", b"/processes/self/fd/1"),
        (b"devices/stderr", b"/processes/self/fd/2"),
        (b"devices/fd", b"/processes/self/fd"),
    ];
    for (at, target) in devices {
        directory::attach_link(&SYS, s.view, at, target).map_err(failed("linking its terminal"))?;
    }
    for (at, target) in links {
        // A link of the root's to a place the box does not have leads
        // nowhere, and a name the view has already keeps what it has.
        let _ = directory::attach_link(&SYS, s.view, at.as_bytes(), target);
    }
    // Without control: nothing more is attached to it.
    capability::derive(&SYS, s.view, s.given, GIVEN, 0).map_err(failed("narrowing its view"))
}

/// Attaches one place.
fn lay(place: &Laid, s: &Slots) -> Result<(), String> {
    let rights = if place.write { GIVEN } else { READ_ONLY };
    let at = place.at.trim_start_matches('/').as_bytes();
    match &place.from {
        From::Processes => resource_domain::processes(&SYS, s.domain, s.scratch),
        From::Terminals => directory::pts_instance(&SYS, startup::SLOT_ROOT, s.scratch),
        From::Path(path) | From::Names(path, _) => open(path, rights, s),
    }
    // Empty again once what it is was opened.
    .and_then(|()| if place.given { sys::bar_sockets(s.scratch, s.given) } else { Ok(()) })
    .map_err(failed(&format!("opening what {} is", place.at)))?;
    let attached = match &place.from {
        From::Names(_, name) => {
            let names = [name.as_bytes(), b"\0"].concat();
            directory::attach_names(&SYS, s.view, at, s.scratch, &names, true)
        }
        _ if place.under => directory::attach_under(&SYS, s.view, at, s.scratch, true),
        _ => directory::attach(&SYS, s.view, at, s.scratch, true),
    };
    let _ = capability::delete(&SYS, s.scratch);
    attached.map_err(failed(&format!("attaching {}", place.at)))
}

/// Opens `path` in `s.scratch`, a step at a time and through no link: a
/// box that runs already could put one in a folder on the way after the
/// path was looked at.
fn open(path: &str, rights: Rights, s: &Slots) -> Result<(), Status> {
    let folder = std::fs::symlink_metadata(path).is_ok_and(|found| found.is_dir());
    let mut steps = path.split('/').filter(|step| !step.is_empty()).peekable();
    let mut within = s.base;
    let (mut next, mut spare) = (s.given, s.space);
    loop {
        let Some(step) = steps.next() else { return Ok(()) };
        let last = steps.peek().is_none();
        let kind = if last && !folder { OpenFlags::NONE } else { OpenFlags::DIRECTORY };
        let flags = OpenFlags(kind.bits() | OpenFlags::NO_FOLLOW.bits());
        let to = if last { s.scratch } else { next };
        let allowed = if last { rights } else { GIVEN };
        let opened =
            directory::open(&SYS, within, step.as_bytes(), flags, allowed, to, 0).map(drop);
        if within != s.base {
            let _ = capability::delete(&SYS, within);
        }
        if opened.is_err() || last {
            return opened;
        }
        within = to;
        std::mem::swap(&mut next, &mut spare);
    }
}

/// Makes the box's network space in `s.space`, and in `s.network` what the
/// program gets of it: a loopback of its own, and with the `internet` what
/// is beyond the networks this computer is on.
fn make_network(internet: bool, s: &Slots) -> Result<(), String> {
    // A space may do what all of its maker's capabilities let it, so the
    // runner keeps one alone, that does not reach the local networks.
    through_slots(|slot| {
        let ports = network::ports(&SYS, slot)?;
        let rights = Rights::SEND.union(KEPT);
        network::restrict(&SYS, slot, s.network, ports.first, ports.count, rights)
    })
    .map_err(failed("its network"))?;
    for slot in startup::SLOT_NETWORK..startup::SLOT_NETWORK + startup::NETWORK_SLOTS {
        // An empty slot has nothing to let go of.
        let _ = capability::delete(&SYS, slot);
    }
    network::make_space(&SYS, s.network, s.space).map_err(failed("making its network"))?;
    if internet {
        let name = format!("box-{}", std::process::id());
        network::open_segment(&SYS, s.network, name.as_bytes(), &[], &[], s.scratch)
            .map_err(failed("its way to the internet"))?;
        let joined = network_space::join_segment(&SYS, s.space, s.scratch, &[], &[]);
        let _ = capability::delete(&SYS, s.scratch);
        joined.map_err(failed("its way to the internet"))?;
    }
    let _ = capability::delete(&SYS, s.network);
    // Without control, by which a program would join another segment.
    let rights = capability::info(&SYS, s.space).map_err(failed("its network"))?.rights;
    let narrowed = Rights(rights.bits() & !Rights::CONTROL.bits());
    capability::derive(&SYS, s.space, s.network, narrowed, 0).map_err(failed("its network"))
}

/// Starts the program on `terminal`: its process's number.
fn start_program(
    start: &Start<'_>,
    shell: &File,
    terminal: &Terminal<'_>,
    s: &Slots,
) -> Result<u64, String> {
    resource_domain::create_process(&SYS, s.domain, signin::SLOTS, s.child)
        .map_err(failed("making its process"))?;
    // The program finds the space in its network slot, with these rights.
    process::join(&SYS, startup::SLOT_PROCESS, s.child, s.network)
        .map_err(failed("joining its network"))?;
    // The kernel has it lead a session on the terminal once it runs.
    let program_side = sysapi::kernel::slot_of(terminal.program());
    process::join(&SYS, startup::SLOT_PROCESS, s.child, program_side)
        .map_err(failed("joining its terminal"))?;
    let mut shares = vec![
        (s.given, startup::SLOT_ROOT),
        (startup::SLOT_RANDOM, startup::SLOT_RANDOM),
        (startup::SLOT_LOG, startup::SLOT_LOG),
    ];
    let held = capability::info(&SYS, startup::SLOT_JIT);
    if held.is_ok_and(|info| info.kind == ObjectKind::Jit) {
        shares.push((startup::SLOT_JIT, startup::SLOT_JIT));
    }
    for fd in 0..3 {
        let to = startup::SLOT_FD_BASE + fd;
        let slot = if terminal.is_at(fd as usize) { program_side } else { to };
        if capability::info(&SYS, slot).is_ok() {
            shares.push((slot, to));
        }
    }
    for (from, to) in shares {
        process::share(&SYS, s.child, from, to, Rights::ALL, 0)
            .map_err(failed("giving it its capabilities"))?;
    }
    let arguments: Vec<&[u8]> = start.arguments.iter().map(String::as_bytes).collect();
    let block = signin::exec_block_in(
        start.folder.as_bytes(),
        SHELL.as_bytes(),
        &arguments,
        start.environment,
    );
    let number = process::info(&SYS, s.child).map_err(failed("its number"))?.number;
    process::exec(&SYS, s.child, sysapi::kernel::slot_of(shell), &block)
        .map_err(failed("starting it"))?;
    Ok(number)
}
