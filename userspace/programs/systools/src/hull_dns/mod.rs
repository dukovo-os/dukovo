// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hull-dns`: the name server of Podman's networks, in aardvark-dns's
//! place (hull-dns(8)).
//!
//! It reads the folder of files that `hull-network` writes
//! ([`files`], aardvark-dns's format), and for each network that has
//! containers it serves the containers' names on port 53 of the network's
//! gateway, over UDP and TCP, from a network space of its own that holds
//! the name server's place on the network's segment ([`kernel`]). What
//! the network does not hold goes to the servers the network or the
//! container names, and without any to the machine's resolver, through
//! the program's own network ([`server`]).
//!
//! It goes to the background once it is serving, as aardvark-dns does,
//! and says on its standard error, to whoever started it, why it could
//! not. SIGHUP reads the files again; SIGTERM ends it. The process number
//! is in `aardvark.pid` in the folder.

pub mod answer;
pub mod control;
pub mod files;
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
mod kernel;
pub mod server;

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::time::Duration;

use sysapi::fd::{self, Standard};
use sysapi::process::{self, Fork};
use sysapi::signal::{self, Caught};

use crate::args::{Arg, Args};
use crate::util::{self, Fail, fail, usage};
use files::{Directory, PID_FILE};
use server::{Binder, Relay, Servers};

/// The machine's resolver, which questions that no server is named for go
/// to.
const RESOLVER: SocketAddr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::new(127, 0, 0, 53), 53));
/// How long the loop waits for a signal before it looks again.
const WAIT: Duration = Duration::from_secs(1);

static RELOAD: Caught = Caught::new();
static TERMINATE: Caught = Caught::new();

const USAGE: &str = "usage: hull-dns --config DIR [--foreground] [--resolver ADDRESS:PORT]";

/// What the command line asked for.
#[derive(Debug, PartialEq, Eq)]
enum Request {
    Version,
    Run { config: PathBuf, foreground: bool, resolver: SocketAddr },
}

/// The `hull-dns` program: `main` of the tool table.
///
/// # Errors
///
/// Why it could not be started, or a mistake in the command line.
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    match request(args)? {
        Request::Version => {
            println!("hull-dns {}", env!("CARGO_PKG_VERSION"));
            Ok(0)
        }
        Request::Run { config, foreground, resolver } => {
            run(&Directory::new(config), foreground, resolver, &mut kernel::KernelBinder)
        }
    }
}

fn request(args: &mut Args) -> Result<Request, Fail> {
    let mut config = None;
    let mut foreground = false;
    let mut resolver = RESOLVER;
    while let Some(arg) = args.next()? {
        match arg {
            Arg::Long(ref name) if name == "version" => return Ok(Request::Version),
            Arg::Long(ref name) if name == "config" => config = Some(PathBuf::from(args.value()?)),
            Arg::Short('c') => config = Some(PathBuf::from(args.value()?)),
            Arg::Long(ref name) if name == "foreground" => foreground = true,
            Arg::Short('f') => foreground = true,
            Arg::Long(ref name) if name == "resolver" => {
                let text = args.text()?;
                resolver = text
                    .parse()
                    .map_err(|_| usage(format!("'{text}' is not an address and a port")))?;
            }
            other => return Err(args.unknown(&other)),
        }
    }
    let config = config.ok_or_else(|| usage(format!("--config is needed\n{USAGE}")))?;
    Ok(Request::Run { config, foreground, resolver })
}

/// Serves the files of `directory` until SIGTERM.
fn run(
    directory: &Directory,
    foreground: bool,
    resolver: SocketAddr,
    binder: &mut dyn Binder,
) -> Result<i32, Fail> {
    for (number, caught) in
        [(libc::SIGHUP, &RELOAD), (libc::SIGTERM, &TERMINATE), (libc::SIGINT, &TERMINATE)]
    {
        signal::catch(number, caught, 0)
            .map_err(|error| util::failed(&"hull-dns: signals", error))?;
    }
    let _ = signal::ignore(libc::SIGPIPE);
    if foreground {
        return serve(directory, resolver, binder, None).map(|()| 0);
    }
    // The fork is made before any thread: the parent waits for the child
    // to say it serves, and gives its failure to whoever started it.
    let (read, write) = fd::pipe().map_err(|error| util::failed(&"hull-dns: a pipe", error))?;
    match process::fork().map_err(|error| util::failed(&"hull-dns: the fork", error))? {
        Fork::Parent(_) => {
            drop(write);
            wait_for_child(read)
        }
        Fork::Child => {
            drop(read);
            let _ = process::new_session();
            let status = match serve(directory, resolver, binder, Some(write)) {
                Ok(()) => 0,
                Err(failure) => {
                    // A failure before the server is in the background was
                    // told down the pipe; this one came after.
                    eprintln!("hull-dns: {}", failure.message);
                    1
                }
            };
            let _ = io::stderr().flush();
            process::exit_now(status)
        }
    }
}

/// What the child says: `+` once it serves, or `-` and why it cannot.
fn wait_for_child(read: OwnedFd) -> Result<i32, Fail> {
    let mut said = Vec::new();
    // A child that ended without a word closes the pipe, and says nothing.
    let _ = File::from(read).read_to_end(&mut said);
    match said.split_first() {
        Some((b'+', _)) => Ok(0),
        Some((b'-', why)) => Err(fail(String::from_utf8_lossy(why).trim().to_owned())),
        _ => Err(fail("the name server ended before it served".into())),
    }
}

/// The child's life: serve each network, say so, and keep up until told to
/// end. `ready` is the pipe the parent waits on.
fn serve(
    directory: &Directory,
    resolver: SocketAddr,
    binder: &mut dyn Binder,
    ready: Option<OwnedFd>,
) -> Result<(), Fail> {
    let (networks, problems) = directory.read().map_err(|error| {
        util::failed(&format!("{} cannot be read", directory.path().display()), error)
    })?;
    for problem in &problems {
        eprintln!("hull-dns: {problem}");
    }
    let mut servers = Servers::new(binder, Relay { resolver, port: server::PORT });
    let failed = servers.serve(&networks);
    if !failed.is_empty() {
        let why = failed.join("\n");
        if let Some(ready) = ready {
            let _ = File::from(ready).write_all(format!("-{why}").as_bytes());
        }
        return Err(fail(why));
    }
    let pid = directory.path().join(PID_FILE);
    util::replace_whole(&pid, &format!("{}\n", std::process::id()), 0o644)
        .map_err(|error| util::failed(&pid.display(), error))?;
    if let Some(ready) = ready {
        let _ = File::from(ready).write_all(b"+");
        // The standard descriptors are the starter's: let go of them, so
        // that what waits for them to end can go on.
        if let Ok(null) = File::options().read(true).write(true).open("/dev/null") {
            for which in [Standard::Input, Standard::Output, Standard::Error] {
                let _ = fd::redirect(which, &null);
            }
        }
    }
    while !TERMINATE.is_set() {
        std::thread::sleep(WAIT);
        if RELOAD.take() {
            match directory.read() {
                Ok((networks, problems)) => {
                    for line in problems.into_iter().chain(servers.serve(&networks)) {
                        eprintln!("hull-dns: {line}");
                    }
                }
                Err(error) => eprintln!("hull-dns: the files cannot be read: {error}"),
            }
        }
    }
    // The pid file goes before the sockets, so that a signal is not sent to
    // a process that is ending.
    let _ = fs::remove_file(&pid);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::*;

    fn read(items: &[&str]) -> Result<Request, Fail> {
        request(&mut Args::new("hull-dns", items.iter().map(OsString::from).collect()))
    }

    #[test]
    fn the_command_line_is_the_config_folder_and_two_switches() {
        assert_eq!(
            read(&["--config", "/run/n/aardvark-dns", "-f"]).unwrap(),
            Request::Run {
                config: "/run/n/aardvark-dns".into(),
                foreground: true,
                resolver: RESOLVER
            }
        );
        assert_eq!(
            read(&["-c", "/x", "--resolver", "10.0.0.1:5353"]).unwrap(),
            Request::Run {
                config: "/x".into(),
                foreground: false,
                resolver: "10.0.0.1:5353".parse().unwrap()
            }
        );
        assert_eq!(read(&["--version"]).unwrap(), Request::Version);
    }

    #[test]
    fn a_mistake_in_the_command_line_is_told() {
        assert!(read(&[]).unwrap_err().message.contains("--config is needed"));
        assert!(read(&["--config", "/x", "--resolver", "nowhere"]).is_err());
        assert!(read(&["--config", "/x", "--port", "53"]).is_err());
    }
}
