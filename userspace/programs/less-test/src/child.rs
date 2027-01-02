// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the test does in the child. It says "FAILED" in a line for each check
//! that fails, which the app passes on ([`crate::told`]).

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{self, Command, Stdio};
use std::thread;
use std::time::Duration;

use sysapi::process::Who;

use crate::{FAILURES, Outcome, check};

/// What a child leaves behind sleeps for so many seconds, by which alice's
/// shell finds it.
const SLEEPS: &str = "54321";

/// The most that the checks of the limits take, well past each limit.
const PAST: usize = 512;

/// Does what `args` say, and ends with how many checks failed.
pub(crate) fn main(args: &[String]) -> ! {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["nothing"] => Ok(()),
        ["walls", folder, app] => walls(Path::new(folder), app),
        ["many"] => many(),
        ["eats"] => eats(),
        ["fills"] => fills(),
        ["leaves"] => leaves(),
        ["stays"] => leaves().map(|()| thread::sleep(Duration::from_secs(600))),
        ["behind"] => behind(),
        _ => Err(format!("a child does not know {args:?}").into()),
    };
    if let Err(error) = done {
        crate::failed(file!(), line!(), &format!("{args:?} stopped: {error}"));
    }
    process::exit(FAILURES.load(std::sync::atomic::Ordering::Relaxed).min(125) as i32)
}

/// Checks what is around the child, whose app has the number `app` and its
/// folders in `folder`, two of which the child was given.
fn walls(folder: &Path, app: &str) -> Outcome {
    // What it was given is there, so what is missing below is not missing by
    // mistake.
    check!(fs::read_to_string(folder.join("given/kept"))? == "drink me");
    fs::write(folder.join("change/made"), "made")?;
    fs::write("/tmp/mine", "mine")?;
    check!(std::env::var("HOME").as_deref() == Ok("/tmp/home"));

    sees_nothing_else(folder)?;
    holds_nothing_else()?;
    reaches_no_process(app)?;
    writes_nothing_else(folder)?;
    reaches_no_network();
    println!("the walls hold");
    Ok(())
}

/// No place of the app's, the person's or the system's that it was not given,
/// nobody who listens in a folder that it was, and nothing of the app's
/// environment.
fn sees_nothing_else(folder: &Path) -> io::Result<()> {
    check!(names(folder)? == ["change", "given"], names(folder)?);
    // The app itself does.
    let heard = UnixStream::connect(folder.join("change/listens")).map(drop);
    let heard = heard.map_err(|error| error.kind());
    check!(heard == Err(ErrorKind::PermissionDenied), heard);
    // The services that an app has for its keyring, its desktop and the rest.
    let live = names(Path::new("/system/live"))?;
    check!(live.iter().all(|name| name == "network"), live);
    for place in [
        "/users/alice/.ssh",
        "/users/alice/run.sh",
        "/users/alice/work",
        "/users/.app-data",
        "/documents",
        "/shared",
        "/volumes",
        "/system/state",
        "/system/live/less",
        "/system/live/authd",
    ] {
        check!(!Path::new(place).exists(), place);
    }
    for name in ["XDG_RUNTIME_DIR", "WAYLAND_DISPLAY", "SSH_AUTH_SOCK"] {
        check!(std::env::var_os(name).is_none(), name);
    }
    Ok(())
}

/// Of descriptors its three alone, and of all else that the kernel knows by a
/// number nothing that an app or a service has and it was not given.
fn holds_nothing_else() -> io::Result<()> {
    let held = fs::read_to_string(format!("/processes/{}/files", process::id()))?;
    let (open, other): (Vec<&str>, Vec<&str>) =
        held.lines().partition(|line| line.starts_with("fd="));
    // The list leaves out the one that reads it: it is made before that one is.
    let numbers: Vec<&str> = open.iter().filter_map(|line| line.split(' ').next()).collect();
    check!(numbers == ["fd=0", "fd=1", "fd=2"], open);
    for kind in ["domain", "jit", "kernel_log", "network"] {
        let kind = format!("kind={kind}");
        check!(!other.iter().any(|line| line.split(' ').any(|word| word == kind)), other);
    }
    let roots: Vec<&&str> = other.iter().filter(|line| line.contains(" kind=directory ")).collect();
    check!(!roots.is_empty(), other);
    for right in ["control", "bypass"] {
        let has = |line: &&&str| {
            line.split(' ')
                .filter_map(|word| word.strip_prefix("rights="))
                .any(|rights| rights.split('+').any(|has| has == right))
        };
        check!(!roots.iter().any(has), (right, &roots));
    }
    Ok(())
}

/// It finds its own process alone, and signals and slows no other.
fn reaches_no_process(app: &str) -> Outcome {
    let me = i32::try_from(process::id())?;
    let listed = names(Path::new("/processes"))?;
    let numbers: Vec<i32> = listed.iter().filter_map(|name| name.parse().ok()).collect();
    check!(numbers == [me], numbers);
    for inside in ["", "/cmdline", "/files", "/maps", "/memory"] {
        check!(!Path::new(&format!("/processes/{app}{inside}")).exists(), inside);
    }
    let app: i32 = app.parse()?;
    check!(sysapi::process::kill(app, libc::SIGKILL).is_err());
    check!(sysapi::process::set_priority(Who::Process(app.try_into()?), 19).is_err());
    // Whatever runs was started before this, or a little after it.
    let reached: BTreeSet<i32> = (1..me + 64)
        .filter(|number| *number != me)
        .filter(|number| sysapi::process::kill(*number, 0).is_ok())
        .collect();
    check!(reached.is_empty(), reached);
    Ok(())
}

/// What it reads it cannot change, by another name, by another descriptor or by
/// its path.
fn writes_nothing_else(folder: &Path) -> io::Result<()> {
    let (kept, second) = (folder.join("given/kept"), folder.join("change/second"));
    let linked = fs::hard_link(&kept, &second).map_err(|error| error.kind());
    check!(linked == Err(ErrorKind::CrossesDevices), linked);
    check!(fs::rename(&kept, &second).is_err());
    check!(fs::write(folder.join("given/more"), "more").is_err());
    check!(fs::remove_file(&kept).is_err());
    // Its input is a file that the app opened to read.
    for path in ["/devices/fd/0", "/devices/stdin"] {
        check!(File::open(path).is_ok(), path);
        let again = OpenOptions::new().write(true).open(path);
        check!(again.is_err(), path);
    }
    for place in ["/system/settings/x", "/system/commands/x", "/x"] {
        check!(fs::write(place, "x").is_err(), place);
    }
    Ok(())
}

/// It has no socket of the network's, so that even what this computer serves
/// does not refuse it, and no name leads to an address.
fn reaches_no_network() {
    let connected = TcpStream::connect(("127.0.0.1", 22)).map(drop).map_err(|e| e.kind());
    check!(connected.is_err() && connected != Err(ErrorKind::ConnectionRefused), connected);
    check!(UdpSocket::bind(("127.0.0.1", 0)).is_err());
    check!("example.org:80".to_socket_addrs().is_err());
}

/// The names in `folder`, in order.
fn names(folder: &Path) -> io::Result<Vec<String>> {
    let mut names = fs::read_dir(folder)?
        .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<Vec<_>>>()?;
    names.sort();
    Ok(names)
}

/// A program that sleeps and holds nothing of this one's.
fn sleeper() -> Command {
    let mut sleeper = Command::new("/system/commands/sleep");
    sleeper.arg(SLEEPS).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    sleeper
}

/// Starts programs until it cannot, says so, and stays. It lets go of none of
/// them.
fn many() -> Outcome {
    let started = (0..PAST).take_while(|_| sleeper().spawn().is_ok()).count();
    check!((1..PAST).contains(&started), started);
    say(&format!("full after {started}"))?;
    thread::sleep(Duration::from_secs(600));
    Ok(())
}

/// Takes memory until it is ended, or has more than it may.
fn eats() -> Outcome {
    let mut eaten: Vec<Vec<u8>> = Vec::new();
    for _ in 0..PAST {
        eaten.push(vec![1; 1 << 20]);
    }
    Err(format!("it had {} MiB", eaten.len()).into())
}

/// Writes to its `/tmp` until that is full.
fn fills() -> Outcome {
    let mut file = File::create("/tmp/fills")?;
    let part = vec![1; 1 << 20];
    let written = (0..PAST).take_while(|_| file.write_all(&part).is_ok()).count();
    check!((1..64).contains(&written), written);
    say("/tmp is full")?;
    Ok(())
}

/// Leaves a program behind, of a second one that ends, in a session of its own,
/// which takes no SIGTERM.
fn leaves() -> Outcome {
    let me = std::env::current_exe()?;
    let second = Command::new(me).args(["child", "behind"]).stdin(Stdio::null()).status()?;
    check!(second.success());
    say("it stays")?;
    Ok(())
}

/// The second program: the one that it starts has its session, and what it
/// does with SIGTERM.
fn behind() -> Outcome {
    sysapi::process::new_session()?;
    sysapi::signal::ignore(libc::SIGTERM)?;
    sleeper().spawn()?;
    Ok(())
}

/// Says `line` at once, for an app that waits for it.
fn say(line: &str) -> io::Result<()> {
    println!("{line}");
    io::stdout().flush()
}
