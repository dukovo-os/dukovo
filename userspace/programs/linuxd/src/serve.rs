// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The calls the kernel forwards (ADR 0618): workers that receive them on
//! the endpoint in SLOT_LINUX and answer each, and the thread that serves
//! the filesystem.
//!
//! Each worker receives a call, takes the call's own capability and
//! answers through it ([`Call`]), lets go of the capability, and replies with
//! Linux's result in the reply's first word, receiving the next call in
//! the same system call. A handler never waits: a call that would wait
//! answers as a non-blocking one does, so that a worker is never held by
//! one program. linuxd ends when the filesystem does: when the sandbox's
//! last program has gone and the kernel lets go of the mount.
//!
//! A container's linuxd (`--container`) is in the container's resource
//! domain and the machine's number space. Its workers' slots, 250 to 255,
//! are clear of the number space, user map and host name in slots 59 to
//! 61, and of the domain in slot 56. It also serves the control socket
//! Hull gives it on descriptor 5 ([`crate::control`]).

use std::io;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Duration;

use radix_abi::linux_call::FORWARDED;
use radix_abi::{startup, syscalls};

use crate::call::{Answer, Call, Process};
use crate::control::{self, Control};
use crate::fs;
use crate::fs::container::{Container, Inside};
use crate::netlink::{self, Netlinks};
use crate::sys::{SYS, errno_of};

/// The workers that answer calls: one program's threads seldom wait on
/// linuxd at once, and the calls it answers are short. With the threads
/// that serve the filesystem and the control socket they are the threads
/// a container's domain leaves out of the container's own
/// (`sysapi::domain::LINUXD_THREADS`).
const WORKERS: u32 = sysapi::domain::LINUXD_THREADS - 2;
/// The first of the workers' slots, two each (the call's capability, and
/// one for the call's own use), empty between calls: the last of the
/// SLOTS a program's capability space has by radix-startup(2). The slots
/// after SLOT_LINUX and below the descriptors' are those a container's
/// linuxd is given (SLOT_NUMBERS, SLOT_USERS, and slot 61, kept for the
/// host name) or stay free, so the workers' are taken from the
/// descriptors' end instead: linuxd grows its capability space to SLOTS
/// and lowers its own descriptor limit to the descriptors below them
/// ([`keep_slots`]), so that the C library never opens one there.
const SLOTS_FIRST: u32 = startup::SLOTS - 2 * WORKERS;
/// The most descriptors linuxd holds: those whose slots are below the
/// workers'.
const FILES: u32 = SLOTS_FIRST - startup::SLOT_FD_BASE;
// The workers' slots must be past every slot radix-startup(2) gives a
// meaning, and past the descriptors `linux run` hands linuxd, which
// lowering the limit does not close.
const _: () = assert!(SLOTS_FIRST > startup::SLOT_FD_BASE + ROOT.unsigned_abs());

/// The descriptor of the `/devices/fuse` connection, from `linux run`.
pub const CONNECTION: i32 = 3;
/// The descriptor of the filesystem's root, from `linux run`.
const ROOT: i32 = 4;
/// The descriptor of the control socket, from Hull, beside the two above.
const CONTROL: i32 = 5;

/// Linux's x86-64 call numbers that linuxd answers, from Linux's call
/// table (`arch/x86/entry/syscalls/syscall_64.tbl`).
pub mod nr {
    /// `ioctl`.
    pub const IOCTL: u64 = 16;
    /// `socket`.
    pub const SOCKET: u64 = 41;
    /// `connect`.
    pub const CONNECT: u64 = 42;
    /// `sendto`.
    pub const SENDTO: u64 = 44;
    /// `recvfrom`.
    pub const RECVFROM: u64 = 45;
    /// `sendmsg`.
    pub const SENDMSG: u64 = 46;
    /// `recvmsg`.
    pub const RECVMSG: u64 = 47;
    /// `shutdown`.
    pub const SHUTDOWN: u64 = 48;
    /// `bind`.
    pub const BIND: u64 = 49;
    /// `getsockname`.
    pub const GETSOCKNAME: u64 = 51;
    /// `getpeername`.
    pub const GETPEERNAME: u64 = 52;
    /// `setsockopt`.
    pub const SETSOCKOPT: u64 = 54;
    /// `getsockopt`.
    pub const GETSOCKOPT: u64 = 55;
    /// `personality`.
    pub const PERSONALITY: u64 = 135;
}

/// Linux's `AF_NETLINK`.
const AF_NETLINK: u64 = 16;
/// `personality(0xffffffff)` asks for the persona without changing it.
const PERSONALITY_QUERY: u64 = 0xffff_ffff;

/// Serves until the filesystem ends; returns the exit status. `container`
/// when linuxd serves a container (`linuxd serve --container`): its
/// number space, user map, host name and resource domain are then in the
/// startup slots radix-startup(2) names.
pub fn run(again: bool, container: bool) -> i32 {
    if let Err(error) = keep_slots() {
        eprintln!("linuxd: cannot keep the workers' slots free: {error}");
        return 1;
    }
    let handed = sysapi::fd::handed_down(CONNECTION)
        .and_then(|connection| Ok((connection, sysapi::fd::handed_down(ROOT)?)));
    let (connection, root) = match handed {
        Ok(both) => both,
        Err(error) => {
            eprintln!("linuxd: descriptors 3 and 4 are not what linux run hands linuxd: {error}");
            return 2;
        }
    };
    let inside = if container {
        match Inside::open() {
            Ok(inside) => Some(inside),
            Err(error) => {
                eprintln!(
                    "linuxd: the container's number space, user map, host name or resource \
                     domain is not in its startup slots 59, 60, 61 and 56: {error}"
                );
                return 2;
            }
        }
    } else {
        None
    };
    let netlinks = Arc::new(Netlinks::new(Box::new(netlink::RootFiles::new(root))));
    if let Err(error) = start_control(&netlinks, inside.as_ref()) {
        eprintln!("linuxd: cannot serve the control socket: {error}");
        return 2;
    }
    for index in 0..WORKERS {
        let netlinks = Arc::clone(&netlinks);
        let spawned = std::thread::Builder::new()
            .name(format!("worker {index}"))
            .spawn(move || work(SLOTS_FIRST + 2 * index, container, &netlinks));
        if let Err(error) = spawned {
            eprintln!("linuxd: cannot start a worker: {error}");
            return 1;
        }
    }
    let inside = inside.map(|inside| Box::new(inside) as Box<dyn Container>);
    match fs::serve(fs::LinuxFs::new(netlinks, inside), connection, again) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("linuxd: the filesystem stopped: {error}");
            1
        }
    }
}

/// Starts the thread that serves the control socket Hull handed down as
/// [`CONTROL`]. A linuxd that serves no container has none, and a
/// container's linuxd started with none (by a Hull that does not
/// checkpoint) serves without. Once the socket's other end has closed the
/// thread ends every other process of the container's domain, and linuxd.
fn start_control(netlinks: &Arc<Netlinks>, inside: Option<&Inside>) -> Result<(), String> {
    let Some(inside) = inside else { return Ok(()) };
    let stream = match sysapi::fd::handed_down(CONTROL) {
        Ok(fd) => UnixStream::from(fd),
        Err(error) if error.raw_os_error() == Some(libc::EBADF) => return Ok(()),
        Err(error) => {
            return Err(format!("descriptor {CONTROL} is not a handed-down one: {error}"));
        }
    };
    let control = Control::new(Arc::clone(netlinks), Box::new(inside.clone()));
    std::thread::Builder::new()
        .name("control".to_string())
        .spawn(move || {
            control.serve(&stream);
            control::wait_for_the_keepers_end(&stream);
            eprintln!("linuxd: the container's keeper has ended; ending the container");
            if let Err(why) = control::end_rest(&OwnDomain, END) {
                eprintln!("linuxd: cannot end the container's processes: {why}");
            }
            std::process::exit(1);
        })
        .map(drop)
        .map_err(|error| error.to_string())
}

/// How long the container's processes have to end once its keeper has
/// gone: shorter than `hull delete` waits for them and this linuxd.
const END: Duration = Duration::from_secs(5);

/// The resource domain this linuxd is in, whose processes its
/// `/processes` lists: Hull gives a container's linuxd that one.
struct OwnDomain;

impl control::Domain for OwnDomain {
    fn others(&self) -> io::Result<Vec<u64>> {
        let own = u64::from(std::process::id());
        let numbers = std::fs::read_dir("/processes")?
            .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
            .filter(|&number: &u64| number != own);
        // One that has gone since has no status, and a zombie only waits
        // for its parent.
        let lives = |number: &u64| {
            std::fs::read_to_string(format!("/processes/{number}/status"))
                .is_ok_and(|status| !status.lines().any(|line| line == "run: zombie"))
        };
        Ok(numbers.filter(lives).collect())
    }

    fn kill(&self, machine: u64) -> io::Result<()> {
        let pid = libc::pid_t::try_from(machine).map_err(io::Error::other)?;
        sysapi::process::kill(pid, libc::SIGKILL)
    }
}

/// Keeps the workers' slots for them: lowers linuxd's descriptor limit,
/// soft and hard, to [`FILES`], so that no descriptor it opens is in one,
/// then grows its capability space to hold them, as `linux run` makes it
/// smaller.
fn keep_slots() -> io::Result<()> {
    let (resource, most) = (libc::RLIMIT_NOFILE as libc::c_int, u64::from(FILES));
    let (soft, hard) = sysapi::process::limit(resource)?;
    sysapi::process::set_limit(resource, soft.min(most), hard.min(most))?;
    radix_abi::process::grow(&SYS, startup::SLOT_PROCESS, startup::SLOTS)
        .map_err(|status| io::Error::from_raw_os_error(errno_of(status)))?;
    Ok(())
}

/// The info word of a reply with one word and no capabilities.
const ANSWER_INFO: u64 = 1 << 32;

/// A worker, whose slots are `slots` and the one after: receives calls
/// and answers them, for as long as linuxd runs. `container` as for
/// [`Call::received`].
fn work(slots: u32, container: bool, netlinks: &Netlinks) -> ! {
    let mut answer: Option<i64> = None;
    loop {
        let received = match answer.take() {
            None => syscalls::recv(&SYS, startup::SLOT_LINUX, 0).map(|m| (m.info, m.words)),
            Some(value) => {
                let mut words = [0u64; 8];
                words[0] = value as u64;
                syscalls::reply_recv(&SYS, startup::SLOT_LINUX, ANSWER_INFO, words)
                    .map(|m| (m.info, m.words))
            }
        };
        let (info, words) = match received {
            Ok(message) => message,
            Err(status) => {
                // An interrupted wait, or a caller gone before its answer:
                // wait for the next call.
                if errno_of(status) != libc::EINTR {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                continue;
            }
        };
        if info & 0xffff_ffff != u64::from(FORWARDED) {
            // Not a call the kernel forwarded: nothing to act on.
            answer = Some(-i64::from(libc::ENOSYS));
            continue;
        }
        let args: [u64; 6] = core::array::from_fn(|i| words[1 + i]);
        answer = Some(match Call::received(slots, slots + 1, container) {
            Ok((mut call, number)) => result(handle(&mut call, number, &args, netlinks)),
            Err(errno) => -i64::from(errno),
        });
    }
}

/// rax for an answer.
fn result(answer: Answer) -> i64 {
    answer.unwrap_or_else(|errno| -i64::from(errno))
}

/// Answers call `number` with `args`, made by `process`.
pub fn handle(
    process: &mut dyn Process,
    number: u64,
    args: &[u64; 6],
    netlinks: &Netlinks,
) -> Answer {
    match number {
        nr::IOCTL => netlinks.interface_ioctl(process, args),
        nr::SOCKET if args[0] == AF_NETLINK => netlinks.socket(process, args),
        // Families the kernel does not know.
        nr::SOCKET => Err(libc::EAFNOSUPPORT),
        nr::CONNECT
        | nr::SENDTO
        | nr::RECVFROM
        | nr::SENDMSG
        | nr::RECVMSG
        | nr::SHUTDOWN
        | nr::BIND
        | nr::GETSOCKNAME
        | nr::GETPEERNAME
        | nr::SETSOCKOPT
        | nr::GETSOCKOPT => netlinks.call(process, number, args),
        nr::PERSONALITY => personality(args[0]),
        _ => Err(libc::ENOSYS),
    }
}

/// personality(2): every program is PER_LINUX, the persona Linux gives
/// unless asked for another; asking which, or for PER_LINUX, answers it.
/// Another persona, or PER_LINUX with flags such as ADDR_NO_RANDOMIZE
/// that Dukovo does not carry out, is refused with EINVAL, so that
/// setarch(8) says it could not rather than run the program as it was.
fn personality(persona: u64) -> Answer {
    match persona {
        PERSONALITY_QUERY | 0 => Ok(0),
        _ => Err(libc::EINVAL),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call::{Fake, Who};

    #[test]
    fn personality_is_linux_and_nothing_else() {
        assert_eq!(personality(PERSONALITY_QUERY), Ok(0));
        assert_eq!(personality(0), Ok(0));
        assert_eq!(personality(0x0040000), Err(libc::EINVAL));
    }

    #[test]
    fn an_unknown_call_is_enosys() {
        let netlinks = Netlinks::new(Box::new(netlink::NoFiles));
        let mut process = Fake::new(Who::default(), 0x1000, 64);
        assert_eq!(handle(&mut process, 999, &[0; 6], &netlinks), Err(libc::ENOSYS));
        assert_eq!(
            handle(&mut process, nr::SOCKET, &[2, 1, 0, 0, 0, 0], &netlinks),
            Err(libc::EAFNOSUPPORT)
        );
    }

    #[test]
    fn an_ioctl_is_answered_as_an_interface_request_or_refused_as_none() {
        let netlinks = Netlinks::new(Box::new(netlink::NoFiles));
        let mut process = Fake::new(Who::default(), 0x1000, 64);
        let socket = u64::try_from(process.open_socket().unwrap()).unwrap();
        // FIONBIO is the kernel's to answer, and no request of linuxd's.
        let others = [socket, 0x5421, 0x1000, 0, 0, 0];
        assert_eq!(handle(&mut process, nr::IOCTL, &others, &netlinks), Err(libc::ENOTTY));
        assert_eq!(
            handle(&mut process, nr::IOCTL, &[9, 0x5421, 0x1000, 0, 0, 0], &netlinks),
            Err(libc::EBADF)
        );
        // SIOCGIFFLAGS of a name no link has: the request got to its
        // handler, which looked for the interface.
        let flags = [socket, 0x8913, 0x1000, 0, 0, 0];
        assert_eq!(handle(&mut process, nr::IOCTL, &flags, &netlinks), Err(libc::ENODEV));
    }
}
