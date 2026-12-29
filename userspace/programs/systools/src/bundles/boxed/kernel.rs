// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Makes a box of what [`super::layout`] planned, with the kernel's own
//! calls, and runs its program.
//!
//! The view is a new one (radix-directory(2)), with every place locked. The
//! program is in a resource domain of the run's, so that `/processes` has
//! the box's processes alone, a signal from one reaches no program of
//! another domain (ADR 0526), and all of them end with the program. It is
//! in a network space with a loopback of its own (ADR 0638), and on a
//! segment that leads to the internet only if the box has it. It is given
//! no capability of the runner's but the view, the standard streams, the
//! network space and the one that lets a program ask for executable memory.
//!
//! If one of these cannot be made the box does not start: none is left out.
//! The sentence names the step, and the kernel's word for why.

use std::fs::File;

use radix_abi::capability::{self, ObjectKind, Rights};
use radix_abi::directory::{self, OpenFlags};
use radix_abi::resource_domain::{self, NO_LIMIT, OomClass, WEIGHT_DEFAULT};
use radix_abi::{Status, network, network_space, process, startup};
use sysapi::signal::{self, Caught};

use super::relay::Served;
use super::{From, Laid};
use crate::ip::through_slots;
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

/// SIGTERM or SIGHUP came, which ends the box.
static ENDS: Caught = Caught::new();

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

/// Runs the box, and serves its relay with `served` meanwhile: the exit
/// status of its program, as a shell gives it.
///
/// # Errors
///
/// Which step of making it failed, and why.
pub(super) fn run(start: &Start<'_>, served: &Served) -> Result<i32, String> {
    // Opened before the slots are taken: an empty one is a free descriptor
    // to the C library.
    let shell = File::open(SHELL).map_err(|err| format!("{SHELL}: {err}"))?;
    let links = root_links();
    let spares = Spares::new(8).map_err(|err| format!("no slots: {err}"))?;
    let [base, view, given, scratch, domain, child, network, space] =
        [0, 1, 2, 3, 4, 5, 6, 7].map(|index| spares.slot(index));
    let s = Slots { base, view, given, scratch, domain, child, network, space };
    make_domain(&s)?;
    let made = lay_out(start, &links, &s)
        .and_then(|()| make_network(start.internet, &s))
        .and_then(|()| start_program(start, &shell, &s));
    let code = made.map(|number| {
        // From here on no slot of these is made or let go of until the
        // runner ends, so a connection that lands in an empty one stays.
        served.open();
        wait(number)
    });
    // Whatever is left in the box ends with its program. None is left in one
    // whose program never started.
    let _ = resource_domain::stop(&SYS, s.domain);
    code
}

/// The run's domain, below the session's.
fn make_domain(s: &Slots) -> Result<(), String> {
    let name = format!("box-{}", std::process::id());
    resource_domain::create(
        &SYS,
        startup::SLOT_DOMAIN,
        name.as_bytes(),
        WEIGHT_DEFAULT,
        NO_LIMIT,
        OomClass::App,
        s.domain,
    )
    .map_err(failed("a box starts only in a session: making its domain"))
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

/// Starts the program: its process's number.
fn start_program(start: &Start<'_>, shell: &File, s: &Slots) -> Result<u64, String> {
    resource_domain::create_process(&SYS, s.domain, signin::SLOTS, s.child)
        .map_err(failed("making its process"))?;
    // The program finds the space in its network slot, with these rights.
    process::join(&SYS, startup::SLOT_PROCESS, s.child, s.network)
        .map_err(failed("joining its network"))?;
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
        let slot = sys::slot_of(fd);
        if capability::info(&SYS, slot).is_ok() {
            shares.push((slot, startup::SLOT_FD_BASE + fd as u32));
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

/// Waits for the program `number`: its exit status as a shell gives it, or
/// that of a signal which came for the runner. The terminal's Ctrl+C is the
/// program's, and a stop of the program stops the runner too, so that the
/// shell that ran it has its terminal back.
fn wait(number: u64) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    let Ok(program) = libc::pid_t::try_from(number) else { return 1 };
    for number in [libc::SIGINT, libc::SIGQUIT] {
        // It fails only for a number that is no signal.
        let _ = signal::ignore(number);
    }
    for number in [libc::SIGTERM, libc::SIGHUP] {
        // As above. No restart, so that the wait below ends.
        let _ = signal::catch(number, &ENDS, 0);
    }
    loop {
        if ENDS.is_set() {
            return 128 + libc::SIGTERM;
        }
        match sysapi::process::wait_with(program, libc::WUNTRACED) {
            Ok(Some((_, status))) if status.stopped_signal().is_some() => {
                // The terminal's Ctrl+Z stops the two at once, and is told
                // here after both have gone on: no stop to pass on.
                if crate::proc::process(number).is_ok_and(|one| one.run != "stopped") {
                    continue;
                }
                // A stop of this process cannot fail, and the program may
                // have ended meanwhile, which the next wait sees.
                let _ = signal::raise(libc::SIGSTOP);
                let _ = sysapi::process::kill(program, libc::SIGCONT);
            }
            Ok(Some((_, status))) => {
                let by_signal = || status.signal().map(|signal| 128 + signal);
                return status.code().or_else(by_signal).unwrap_or(1);
            }
            Err(err) if err.kind() != std::io::ErrorKind::Interrupted => return 1,
            _ => {}
        }
    }
}
