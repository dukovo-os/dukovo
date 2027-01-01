// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! serial-console(8): consoles on serial ports, for a computer with no
//! screen or one managed from afar (Phase 14, ADRs 0318, 0480 and 0481), as
//! agetty(8) and systemd's serial-getty keep them on Linux.
//!
//! Spark starts it at every boot. It chooses the ports to keep a console
//! on (`choose`), in this order:
//!
//! - under the kernel flag `serial-console=any`, as the install stick's
//!   "Install Dukovo (serial console)" entry starts the live system, every
//!   serial port;
//! - each port a `console=ttyS<n>` flag names, as Linux keeps one on each
//!   of its consoles: COM2 for a BMC's Serial-over-LAN is `ttyS1`, Intel
//!   AMT's `ttyS4`. The last `console=` is the primary console, as on
//!   Linux;
//! - with no `console=` flag and no `spcr=off`, the port the firmware sends
//!   its own console to (ACPI's SPCR), at the firmware's speed, as Linux
//!   takes it on Arm servers; it is never the primary console, so it
//!   never runs the installer or Rescue, which stay on tty1.
//!
//! With none of these it ends at once and stays stopped. A console runs in
//! a process of its own, which serial-console starts again should it end.
//! On each port it runs, and again each time it ends:
//!
//! - under the kernel flag `install`, on the primary console, the
//!   installer's screens, once, as consoled(8) runs them on tty1, which
//!   then leaves them to the line;
//! - under `install` and `serial-console=any`, on every port, `Press Enter
//!   to install Dukovo on this port (ttyS1).`: the first port Enter is
//!   pressed on runs the installer's screens, once, and the others say
//!   where it runs and go on as below. The port's claim is the file
//!   /system/live/serial-install, which is in memory, so that a restart
//!   frees it;
//! - under `rescue=`, on the primary console, Rescue's screens, and
//!   nothing on the others (`serial-console=any` is passed over);
//! - under `console-sign-in=off`, root's shell, with no sign-in;
//! - otherwise the issue text, /system/settings/issue, and the sign-in,
//!   login(1).
//!
//! Each session finds the line as a new terminal is, at the speed and
//! character format its `console=ttyS1,57600n8` gives (115200n8 when it
//! gives none, the line GRUB and the kernel log run), whatever the last
//! session left; with TERM=vt220, as Linux's serial consoles have; and
//! with the size of the terminal at the other end, which is asked for as
//! xterm's resize(1) asks, or 80 by 24 when nothing answers.
//!
//! serial-console holds no descriptor of a line while a session runs, so
//! that once the session's programs are done with it, the kernel's log
//! goes out on it again, if `serial-log=` gives it the log, until the next
//! session starts.
//!
//! Where to look when a port has no console: the log lines it writes
//! (`log serial-console`) say which ports it chose and why, and `serial`
//! shows each port with what it does at this start. The boot tests
//! serial-firmware and install-serial cover it.

use std::fs::OpenOptions;
use std::io::{self, Read as _, Write as _};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use sysapi::fd::{self, Standard};
use sysapi::poll::{self, PollFd};
use sysapi::process::{self, Fork};
use sysapi::serial_console::{Asked, Choice, FLAG, Format, choose, is_primary, open_line};
use sysapi::system;
use sysapi::terminal::{self, When, WindowSize};

use crate::args::Args;
use crate::util::{self, Fail};
use crate::{elevate, serial};

/// What runs once under the kernel flag `install`.
const INSTALLER: &str = "/system/commands/dukovo-install";

/// What the port the installer runs on is claimed with: a file holding
/// that port's name, made by the first port to claim it, in memory so that
/// a restart frees it.
const CLAIM: &str = "/system/live/serial-install";

/// Rescue's screens (dukovo-rescue(8)), under the kernel flag `rescue=`
/// (ADR 0460).
const RESCUE: &str = "/system/commands/dukovo-rescue";

/// What signs people in.
const LOGIN: &str = "/system/commands/login";

/// The text shown before the sign-in and root's shell, as on the screen's
/// consoles.
const ISSUE: &str = "/system/settings/issue";

/// What is shown when /system/settings/issue is missing, as consoled(8)
/// shows.
const DEFAULT_ISSUE: &str = "\\s \\r (\\l)\n\n";

/// The terminal type a serial console's programs are told, as systemd's
/// serial consoles tell theirs: what nearly every terminal and terminal
/// program at the other end of a line understands.
const TERM: &str = "vt220";

/// Rows and columns when the terminal at the other end does not say.
const FALLBACK_SIZE: (u16, u16) = (24, 80);

/// The question xterm's resize(1) asks a terminal: keep the cursor, send
/// it as far down and right as it goes, report where it is, and put it
/// back. The report is `ESC [ rows ; columns R`.
const ASK_SIZE: &[u8] = b"\x1b7\x1b[999;999H\x1b[6n\x1b8";

/// How long the answer may take once the question has gone out: a line at
/// 115200 baud carries it in a millisecond, and a terminal program answers
/// at once.
const ANSWER_WAIT: Duration = Duration::from_millis(500);

/// A size smaller than this is no answer: a terminal that did not move
/// the cursor reports 1;1.
const SMALLEST: (u16, u16) = (5, 20);

/// A session that ends sooner than this after it started ended at once.
const QUICK: Duration = Duration::from_secs(2);

/// After this many sessions in a row ended at once, serial-console waits
/// before it starts another, as consoled(8) does.
const QUICK_MAX: u32 = 5;

/// How long it waits then.
const PAUSE: Duration = Duration::from_secs(10);

/// What a session runs.
struct Session {
    /// The program's path.
    path: String,
    /// Its name, as its argv[0]: a login shell's starts with a dash.
    name: String,
    /// Whether it is login(1), which signs people in: it gets the line
    /// but not as its controlling terminal, which the session it starts
    /// takes (ADR 0250), as consoled(8) runs it. Anything else is root's
    /// and has the line as its own.
    sign_in: bool,
    /// Whether the issue text shows first: not before the installer,
    /// which draws the whole screen.
    issue: bool,
}

impl Session {
    /// A program run once, as the installer: by its own name.
    fn once(path: &str) -> Session {
        let name = path.rsplit('/').next().unwrap_or(path).to_string();
        Session { path: path.to_string(), name, sign_in: false, issue: false }
    }

    /// Root's shell, `shell`, as a login shell.
    fn shell(shell: &str) -> Session {
        let name = format!("-{}", shell.rsplit('/').next().unwrap_or("sh"));
        Session { path: shell.to_string(), name, sign_in: false, issue: true }
    }

    /// The sign-in.
    fn sign_in() -> Session {
        Session { path: LOGIN.to_string(), name: "login".to_string(), sign_in: true, issue: true }
    }
}

/// A serial port serial-console keeps a console on.
#[derive(Debug)]
struct Port {
    /// Its name, `ttyS1`, as the issue text's `\l` and the sign-in
    /// records give it.
    name: String,
    /// Its terminal: `/devices/ttyS1`.
    line: String,
    format: Format,
    /// What its console runs before its ordinary sessions.
    first: First,
}

/// What a console runs first, once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum First {
    /// Nothing: the ordinary sessions at once.
    Nothing,
    /// The installer's screens: the primary console under `install`.
    Installer,
    /// The offer of the installer, which runs here if this port claims it
    /// first (ADR 0481): every port under `install` and
    /// `serial-console=any`.
    Offer,
}

/// What the sessions on every port share.
struct Shared {
    /// Root's shell, which runs under `console-sign-in=off`.
    shell: String,
    /// Whether people sign in, rather than get root's shell.
    sign_in: bool,
    /// Whether Rescue's screens run, under `rescue=`.
    rescue: bool,
    /// /system/settings/issue's text.
    issue: String,
    env: Vec<(String, String)>,
}

/// serial-console(8).
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    if let Some(arg) = args.next()? {
        return Err(args.unknown(&arg));
    }
    let command_line = std::fs::read_to_string("/kernel/cmdline").unwrap_or_default();
    let listed: Vec<(String, Option<String>)> = serial::ports(Path::new(serial::TTY_CLASS))
        .into_iter()
        .map(|port| (port.name, port.firmware))
        .collect();
    let (asked, any) = match choose(&command_line, &listed) {
        Choice::Any(asked) => (asked, true),
        Choice::Flags(asked) => (asked, false),
        Choice::Firmware(port) => {
            eprintln!(
                "serial-console: the firmware's console (ACPI SPCR) is {}, at {}",
                port.name,
                port.options()
            );
            (vec![port], false)
        }
        Choice::Nothing => {
            // Spark starts it at every boot; with no serial console asked
            // for, it has nothing to do, and stays stopped (restart =
            // on-failure).
            eprintln!(
                "serial-console: no {FLAG} flag and no firmware console port: no serial console"
            );
            return Ok(0);
        }
    };
    let rescue = util::kernel_word("rescue=").is_some();
    let install = util::kernel_flag("install");
    let mut ports = Vec::new();
    for Asked { name, format } in asked {
        let format = format.unwrap_or_else(|why| {
            eprintln!("serial-console: {why}; {name} runs at 115200n8");
            Format::DEFAULT
        });
        let line = format!("/devices/{name}");
        if !Path::new(&line).exists() {
            eprintln!("serial-console: no {line}: this computer has no serial port {name}");
            continue;
        }
        let primary = !any && is_primary(&command_line, &name);
        let first = match (install, any, primary) {
            (true, true, _) => First::Offer,
            (true, false, true) => First::Installer,
            _ => First::Nothing,
        };
        // Rescue runs on the primary console alone.
        if primary || !rescue {
            ports.push(Port { name, line, format, first });
        }
    }
    if ports.is_empty() {
        return Ok(0);
    }
    let passwd = std::fs::read_to_string(accounts::PASSWD).unwrap_or_default();
    let root = elevate::root_account(accounts::users(&passwd).entries().cloned());
    let shared = Shared {
        env: environment(&root.shell, &root.home),
        shell: root.shell,
        sign_in: !util::kernel_flag("console-sign-in=off"),
        rescue,
        issue: std::fs::read_to_string(ISSUE).unwrap_or_else(|_| DEFAULT_ISSUE.into()),
    };
    keep(&ports, &shared)
}

/// Keeps a console on each of `ports`, each in a process of its own, and
/// starts one again should it end, with its ordinary sessions: what a
/// port runs first it runs once.
fn keep(ports: &[Port], shared: &Shared) -> ! {
    let mut consoles: Vec<(libc::pid_t, Instant)> =
        ports.iter().map(|port| start_console(port, shared, port.first)).collect();
    loop {
        let Ok((pid, status)) = process::wait_any() else {
            // There is always a console to wait for.
            continue;
        };
        let status = status.into_raw();
        let Some(index) = consoles.iter().position(|&(console, _)| console == pid) else {
            continue;
        };
        let port = &ports[index];
        eprintln!(
            "serial-console: the console on {} ended (status {status:#x}); starting it again",
            port.line
        );
        if consoles[index].1.elapsed() < QUICK {
            std::thread::sleep(PAUSE);
        }
        consoles[index] = start_console(port, shared, First::Nothing);
    }
}

/// Starts the console on `port` in a process of its own, trying again
/// every 10 seconds while the system has no room for one.
fn start_console(port: &Port, shared: &Shared, first: First) -> (libc::pid_t, Instant) {
    loop {
        let err = match process::fork() {
            Ok(Fork::Child) => serve(port, shared, first),
            Ok(Fork::Parent(pid)) => return (pid, Instant::now()),
            Err(err) => err,
        };
        eprintln!(
            "serial-console: cannot start the console on {}: {err}; trying again in {} seconds",
            port.line,
            PAUSE.as_secs()
        );
        std::thread::sleep(PAUSE);
    }
}

/// The console on `port`: runs its sessions, one after another, for good,
/// after what `first` says.
fn serve(port: &Port, shared: &Shared, first: First) -> ! {
    let line = &port.line;
    let mut once = match first {
        First::Nothing => None,
        First::Installer => Some(Session::once(INSTALLER)),
        First::Offer => offer_installer(port).then(|| Session::once(INSTALLER)),
    };
    match (&once, shared.sign_in) {
        _ if shared.rescue => eprintln!("serial-console: rescue: Rescue's screens on {line}"),
        (Some(_), _) if first == First::Offer => {
            eprintln!("serial-console: install: the installer runs on {}", port.name);
        }
        (Some(_), _) => eprintln!("serial-console: install: the installer's screens on {line}"),
        (None, false) => eprintln!("serial-console: console-sign-in=off: root's shell on {line}"),
        (None, true) => eprintln!("serial-console: the sign-in on {line}"),
    }
    let mut quick_exits = 0;
    loop {
        let session = match once.take() {
            Some(installer) => installer,
            None if shared.rescue => Session::once(RESCUE),
            None if shared.sign_in => Session::sign_in(),
            None => Session::shell(&shared.shell),
        };
        let started = Instant::now();
        match run(port, &session, shared) {
            Ok(status) if started.elapsed() < QUICK => {
                eprintln!("serial-console: {} ended at once (status {status:#x})", session.path);
            }
            Ok(_) => {}
            Err(err) => eprintln!("serial-console: cannot start {} on {line}: {err}", session.path),
        }
        quick_exits = if started.elapsed() < QUICK { quick_exits + 1 } else { 0 };
        if quick_exits >= QUICK_MAX {
            eprintln!(
                "serial-console: {QUICK_MAX} sessions in a row ended at once on {line}; starting \
                 the next in {} seconds",
                PAUSE.as_secs()
            );
            std::thread::sleep(PAUSE);
            quick_exits = 0;
        }
    }
}

/// Offers the installer on `port`, and whether `port` has it: asks for
/// Enter, then claims the installer, which only the first port to do so
/// gets. A port that did not get it says where the installer runs.
fn offer_installer(port: &Port) -> bool {
    eprintln!("serial-console: install: Enter on {} starts the installer there", port.name);
    while let Err(err) = wait_for_enter(port) {
        eprintln!(
            "serial-console: install: cannot read {}: {err}; trying again in {} seconds",
            port.line,
            PAUSE.as_secs()
        );
        std::thread::sleep(PAUSE);
    }
    let claimed = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(CLAIM)
        .and_then(|mut file| file.write_all(port.name.as_bytes()));
    match claimed {
        Ok(()) => true,
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            // The claim is made before the name is written, so the name
            // may not be there yet.
            let holder = std::fs::read_to_string(CLAIM).unwrap_or_default();
            let holder = if holder.is_empty() { "another port" } else { holder.trim() };
            tell(port, &format!("The installer is running on {holder}.\n"));
            false
        }
        Err(err) => {
            eprintln!(
                "serial-console: install: cannot claim the installer for {}: {err}",
                port.name
            );
            false
        }
    }
}

/// Writes the offer on `port`'s line and returns once a line has been
/// typed there, letting the line go again.
fn wait_for_enter(port: &Port) -> io::Result<()> {
    let mut line = open_line(&port.line, port.format)?;
    // What the line took before the offer, such as the line feed after the
    // carriage return that chose the menu's entry, is no one pressing Enter
    // here.
    let _ = terminal::drop_input(&line);
    let offer = format!("\nPress Enter to install Dukovo on this port ({}).\n", port.name);
    write_all(&line, offer.as_bytes());
    let mut typed = [0u8; 64];
    loop {
        match line.read(&mut typed) {
            Ok(n) if typed[..n].contains(&b'\n') || typed[..n].contains(&b'\r') => return Ok(()),
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
}

/// Writes `text` on `port`'s line, if it can be opened, and lets it go.
fn tell(port: &Port, text: &str) {
    match open_line(&port.line, port.format) {
        Ok(line) => write_all(&line, text.as_bytes()),
        Err(err) => eprintln!("serial-console: cannot tell {}: {err}", port.line),
    }
}

/// The sessions' environment: serial-console's own, from Spark, with what
/// a login sets, for root, whose sessions they are until someone signs in.
fn environment(shell: &str, home: &str) -> Vec<(String, String)> {
    let set =
        [("TERM", TERM), ("HOME", home), ("SHELL", shell), ("USER", "root"), ("LOGNAME", "root")];
    std::env::vars()
        .filter(|(name, _)| !set.iter().any(|(n, _)| n == name))
        .chain(set.iter().map(|(name, value)| (name.to_string(), value.to_string())))
        .collect()
}

/// Runs one session on `port`'s line and waits for it to end. Its wait
/// status.
fn run(port: &Port, session: &Session, shared: &Shared) -> io::Result<i32> {
    let line: OwnedFd = open_line(&port.line, port.format)?.into();
    let (rows, cols) = ask_size(&line).unwrap_or(FALLBACK_SIZE);
    let size = WindowSize { rows, cols, ..WindowSize::default() };
    let _ = terminal::set_window_size(&line, size);
    if session.issue {
        // The terminal turns each newline into a return and a newline.
        write_all(&line, expand_issue(&shared.issue, &port.name).as_bytes());
        // A failed start's notice, until the next start (ADR 0501).
        if let Ok(notice) = std::fs::read_to_string(crate::sysupdate::health::NOTICE) {
            write_all(&line, format!("{}\n", notice.trim_end()).as_bytes());
        }
        // What its writers kept for the next sign-in (ADR 0504).
        for notice in crate::sign_in_notices::all() {
            write_all(&line, format!("{}\n", notice.trim_end()).as_bytes());
        }
    }
    // The session's programs hold the line now; serial-console keeps none
    // of it, so that the line closes when they are done.
    let pid = start(line, session, &shared.env)?;
    process::wait(pid).map(ExitStatusExt::into_raw)
}

/// Asks the terminal at the other end of the line its size, as xterm's
/// resize(1) does. None if nothing answers in time, as nothing does on a
/// line only a log reader is on.
fn ask_size(line: impl AsFd) -> Option<(u16, u16)> {
    let saved = terminal::attributes(&line).ok()?;
    // The answer is read as it comes, not echoed and not a line.
    let mut quiet = saved;
    quiet.c_lflag &= !(libc::ICANON | libc::ECHO | libc::ISIG);
    quiet.c_iflag &= !(libc::ICRNL | libc::IXON);
    let _ = terminal::set_attributes(&line, When::Now, &quiet);
    let _ = terminal::drop_input(&line);
    write_all(&line, ASK_SIZE);
    // The wait starts once the question is on the line: the boot log the
    // kernel still owed the port goes out before it (ADR 0909), which on
    // a server's Serial-over-LAN can take longer than the wait.
    let _ = terminal::drain(&line);
    let answer = read_answer(&line, Instant::now() + ANSWER_WAIT);
    // What else came, or an answer that came late, is not typing.
    let _ = terminal::set_attributes(&line, When::Now, &saved);
    let _ = terminal::drop_input(&line);
    size_in(&answer)
}

/// What the line received until a report's `R`, or until `deadline`.
fn read_answer(line: impl AsFd, deadline: Instant) -> Vec<u8> {
    let mut answer = Vec::new();
    while !answer.contains(&b'R') && answer.len() < 64 {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let mut wanted = [PollFd::new(line.as_fd(), libc::POLLIN)];
        match poll::poll(&mut wanted, Some(left)) {
            Ok(0) => break,
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
        let mut buffer = [0u8; 64];
        match fd::read(&line, &mut buffer) {
            Ok(n) if n > 0 => answer.extend_from_slice(&buffer[..n]),
            _ => break,
        }
    }
    answer
}

/// The rows and columns in cursor report `answer`, `ESC [ rows ; cols R`,
/// if it holds one of a plausible size.
fn size_in(answer: &[u8]) -> Option<(u16, u16)> {
    let at = answer.windows(2).rposition(|pair| pair == b"\x1b[")?;
    let report = &answer[at + 2..];
    let end = report.iter().position(|&b| b == b'R')?;
    let (rows, cols) = std::str::from_utf8(&report[..end]).ok()?.split_once(';')?;
    let (rows, cols): (u16, u16) = (rows.parse().ok()?, cols.parse().ok()?);
    (rows >= SMALLEST.0 && cols >= SMALLEST.1).then_some((rows, cols))
}

/// Writes all of `bytes` to the line; what cannot be written is dropped,
/// as nothing more can be done with it.
fn write_all(line: impl AsFd, bytes: &[u8]) {
    let mut at = 0;
    while at < bytes.len() {
        match fd::write(&line, &bytes[at..]) {
            Ok(n) if n > 0 => at += n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            _ => break,
        }
    }
}

/// Starts `session` on the line, not waiting for it, and lets go of the
/// line. Its process.
fn start(line: OwnedFd, session: &Session, env: &[(String, String)]) -> io::Result<libc::pid_t> {
    let mut program = Command::new(&session.path);
    program.arg0(&session.name).env_clear().envs(env.iter().map(|(name, value)| (name, value)));
    match process::fork()? {
        Fork::Parent(pid) => Ok(pid),
        Fork::Child => {
            if session.sign_in {
                // A session of its own, with the line as 0 to 2 but not
                // controlling it: the person's session takes it.
                let _ = process::new_session();
                for standard in [Standard::Input, Standard::Output, Standard::Error] {
                    let _ = fd::redirect(standard, &line);
                }
            } else {
                // A session of its own that the line controls, on 0 to 2.
                let _ = process::login_terminal(line);
            }
            // The line's own descriptor closes on exec.
            let _ = program.exec();
            process::exit_now(127);
        }
    }
}

/// /system/settings/issue's text, with agetty(8)'s escapes: `\l` the
/// line's name, `line`, `\n` the computer's name, `\s` the system's, `\r` its
/// release, `\v` its version, `\m` the machine, `\\` a backslash, as
/// consoled(8) shows it on the screen's consoles.
fn expand_issue(issue: &str, line: &str) -> String {
    let names = system::uname().unwrap_or_default();
    let mut out = String::new();
    let mut chars = issue.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('l') => out.push_str(line),
            Some('n') => out.push_str(&names.node),
            Some('s') => out.push_str(&names.system),
            Some('r') => out.push_str(&names.release),
            Some('v') => out.push_str(&names.version),
            Some('m') => out.push_str(&names.machine),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_is_read_from_the_cursor_report() {
        assert_eq!(size_in(b"\x1b[50;132R"), Some((50, 132)));
        // Typing before it is passed over.
        assert_eq!(size_in(b"ab\x1b[24;80R"), Some((24, 80)));
        assert_eq!(size_in(b"\x1b[1;1R"), None);
        assert_eq!(size_in(b"\x1b[24;80"), None);
        assert_eq!(size_in(b"\x1b[24R"), None);
        assert_eq!(size_in(b""), None);
    }

    #[test]
    fn the_issue_names_the_line() {
        assert_eq!(expand_issue("on \\l, \\\\ \\q", "ttyS4"), "on ttyS4, \\ q");
        assert!(!expand_issue("\\s \\r", "ttyS0").contains('\\'));
    }
}
