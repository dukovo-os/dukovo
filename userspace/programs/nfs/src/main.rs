// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! nfs(1): a folder a Linux or other Unix machine shares over NFS 4.1 or
//! 4.2, as a folder here (ADR 0344).
//!
//! - `nfs mount [-f] [-o OPTIONS] SERVER:/PATH DIR` mounts the server's
//!   folder at DIR through /devices/fuse (ADR 0226), then serves it, in
//!   the background unless `-f`, until it is unmounted. mount(8) runs it
//!   for `mount -t nfs` and `-t nfs4`, and for a source `SERVER:/PATH`.
//! - `nfs ls [-o OPTIONS] SERVER:/PATH` lists a folder.
//!
//! Calls carry AUTH_SYS's credential: the caller's user and groups, by
//! number, as Linux's client sends them (ADR 0344); or, with `sec=krb5`,
//! `krb5i` or `krb5p`, RPCSEC_GSS's, under a Kerberos context of each
//! caller's own (ADR 0399). The options are mount.nfs(8)'s. The client is
//! the crate's library; this is the command.

#![forbid(unsafe_code)]

mod sys;

use std::env;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::exit;
use std::time::Duration;

use folder_server::{Begins, FileType, Files, Tree, Who};
use nfs::{NfsFs, Options, Target, caller, connect};
use radix_abi::directory::{self, MountFlags};
use radix_abi::startup;
use sysapi::fd::{self, Standard};
use sysapi::kernel::SYS;
use sysapi::process::{self, Fork};

/// How long the end of a mount waits for what is still to be told the
/// server: a hard mount waits for a server that is away, however long.
const LEAVING: Duration = Duration::from_secs(u32::MAX as u64);

const USAGE: &str = "usage: nfs mount [-f] [-o OPTIONS] SERVER:/PATH DIR
       nfs ls [-o OPTIONS] SERVER:/PATH";

const HELP: &str = "Mounts a folder a Linux or other Unix machine shares over NFS 4.1 or 4.2,
and lists folders.

  mount   mounts the server's folder at DIR and serves it until it is
          unmounted (umount DIR); -f stays in the foreground
  ls      lists a server's folder

OPTIONS, comma-separated, as mount.nfs takes them:
  vers=4.2, vers=4.1   the version spoken (4.2, else 4.1)
  port=PORT            the server's port (2049)
  addr=ADDRESS         the server's address, not looked up by its name
  hard, soft           calls wait for a server that is away (hard), or
                       fail after retrans tries (soft)
  timeo=N, retrans=N   tenths of a second a reply is waited for (600),
                       and tries before a soft mount fails (2)
  rsize=N, wsize=N     the most bytes each read and write carries
  ro, rw               mounts to read only, or to write too (rw)
  sec=sys              the caller's numbers (AUTH_SYS)
  sec=krb5, krb5i, krb5p
                       each caller's Kerberos ticket, from their keyring
                       after kinit; krb5i signs each call and reply,
                       krb5p seals them too
Other options of mount.nfs are taken and change nothing.

See nfs(1).";

/// Why nfs stopped: a mistake in how it was run (exit 2), or a failure
/// (exit 1).
enum Stop {
    Usage(String),
    Failed(String),
}

fn usage(what: impl Into<String>) -> Stop {
    Stop::Usage(what.into())
}

fn failed(what: impl Into<String>) -> Stop {
    Stop::Failed(what.into())
}

fn main() {
    let mut args = Vec::new();
    for arg in env::args_os().skip(1) {
        match arg.into_string() {
            Ok(arg) => args.push(arg),
            Err(arg) => {
                eprintln!("nfs: {}: not text", arg.to_string_lossy());
                exit(2);
            }
        }
    }
    match run(&args) {
        Ok(()) => exit(0),
        Err(Stop::Usage(what)) => {
            eprintln!("nfs: {what}\n{USAGE}");
            exit(2);
        }
        Err(Stop::Failed(what)) => {
            eprintln!("nfs: {what}");
            exit(1);
        }
    }
}

fn run(args: &[String]) -> Result<(), Stop> {
    let Some((command, args)) = args.split_first() else { return Err(usage("no command given")) };
    match command.as_str() {
        "mount" => mount(args),
        "ls" => list(args),
        "-h" | "--help" | "help" => {
            println!("{USAGE}\n\n{HELP}");
            Ok(())
        }
        "--version" => {
            println!("nfs {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        other => Err(usage(format!("{other}: not a command"))),
    }
}

/// A command's arguments: its options, its flags of `flags`, and its
/// operands.
struct Parsed {
    options: Options,
    flags: Vec<char>,
    operands: Vec<String>,
}

fn parse(args: &[String], flags: &str) -> Result<Parsed, Stop> {
    let mut parsed =
        Parsed { options: Options::default(), flags: Vec::new(), operands: Vec::new() };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--" {
            parsed.operands.extend(args.by_ref().cloned());
            break;
        }
        let Some(letters) = arg.strip_prefix('-').filter(|l| !l.is_empty()) else {
            parsed.operands.push(arg.clone());
            continue;
        };
        for (i, letter) in letters.char_indices() {
            if letter == 'o' {
                let rest = &letters[i + 1..];
                let text = if rest.is_empty() {
                    args.next().ok_or_else(|| usage("-o needs options"))?
                } else {
                    rest
                };
                parsed.options.add(text).map_err(usage)?;
                break;
            }
            if !flags.contains(letter) {
                return Err(usage(format!("-{letter}: not an option of this command")));
            }
            parsed.flags.push(letter);
        }
    }
    Ok(parsed)
}

fn mount(args: &[String]) -> Result<(), Stop> {
    let Parsed { options, flags, operands } = parse(args, "f")?;
    let [source, dir] = operands.as_slice() else {
        return Err(usage("mount takes a server's folder and a folder"));
    };
    let target = Target::parse(source).map_err(usage)?;
    let dir = std::fs::canonicalize(dir).map_err(|e| failed(format!("{dir}: {e}")))?;
    if !dir.is_dir() {
        return Err(failed(format!("{}: not a folder", dir.display())));
    }
    let how = Mount { target, options, dir };
    if flags.contains(&'f') {
        let (tree, device) = how.mounted().map_err(failed)?;
        return serve(&tree, device);
    }
    in_background(&how)
}

/// What to mount, where and how.
struct Mount {
    target: Target,
    options: Options,
    dir: PathBuf,
}

impl Mount {
    /// Connects to the server and mounts its folder: its files, and the
    /// connection of /devices/fuse they are to be served on.
    fn mounted(&self) -> Result<(Tree, OwnedFd), String> {
        let (client, root) =
            connect(&self.target, &self.options, &caller()).map_err(|why| why.to_string())?;
        let device = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/devices/fuse")
            .map_err(|e| format!("/devices/fuse: {e}"))?;
        let slot = startup::SLOT_FD_BASE + device.as_raw_fd() as u32;
        let path = self.dir.to_str().ok_or_else(|| format!("{}: not text", self.dir.display()))?;
        let flags = if self.options.read_only { MountFlags::READ_ONLY } else { MountFlags::NONE };
        directory::mount_fuse(
            &SYS,
            startup::SLOT_ROOT,
            path.trim_start_matches('/').as_bytes(),
            slot,
            self.target.source().as_bytes(),
            flags,
        )
        .map_err(|status| format!("cannot mount at {path}: {}", sys::said(status)))?;
        let files = NfsFs::new(client, &root, self.options.read_only, folder_server::KEEPS);
        Ok((Tree::alone(Box::new(files)), OwnedFd::from(device)))
    }
}

/// Serves the folder until it is unmounted.
fn serve(tree: &Tree, device: OwnedFd) -> Result<(), Stop> {
    let served = folder_server::serve(tree, device, Begins::New);
    tree.end(LEAVING);
    served.map_err(|e| failed(format!("the mount ended: {e}")))
}

/// Mounts in a process of its own, which serves the folder in the
/// background, in a session of its own: this one returns once the folder
/// is mounted, or says why it was not.
fn in_background(how: &Mount) -> Result<(), Stop> {
    let (from, to) = fd::pipe().map_err(|err| failed(format!("no pipe: {err}")))?;
    let (mut from, to) = (File::from(from), File::from(to));
    // nfs has one thread here (the others are started after), which the
    // fork checks, so the child is a whole copy of it.
    match process::fork() {
        Err(err) => Err(failed(format!("cannot start: {err}"))),
        Ok(Fork::Child) => {
            drop(from);
            exit(background(how, to))
        }
        Ok(Fork::Parent(child)) => {
            drop(to);
            let mut said = Vec::new();
            let _ = from.read_to_end(&mut said);
            if said == [0] {
                return Ok(());
            }
            // The child has ended or is ending.
            let _ = process::wait(child);
            if said.is_empty() {
                return Err(failed("the mount's process ended before it mounted the folder"));
            }
            Err(failed(String::from_utf8_lossy(&said).into_owned()))
        }
    }
}

/// The background process: mounts, says so through `report` (a 0, or
/// why not), and serves. Returns its exit status.
fn background(how: &Mount, mut report: File) -> i32 {
    // The child leads no group, so it makes a session of its own, away
    // from the terminal.
    let _ = process::new_session();
    match how.mounted() {
        Ok((tree, device)) => {
            quiet();
            let _ = report.write_all(&[0]);
            drop(report);
            i32::from(serve(&tree, device).is_err())
        }
        Err(why) => {
            let _ = report.write_all(why.as_bytes());
            1
        }
    }
}

/// Points the standard input, output and error at /devices/null.
fn quiet() {
    let Ok(null) = OpenOptions::new().read(true).write(true).open("/devices/null") else { return };
    for which in [Standard::Input, Standard::Output, Standard::Error] {
        let _ = fd::redirect(which, &null);
    }
}

/// `nfs ls`: a folder's names, folders with a `/` after.
fn list(args: &[String]) -> Result<(), Stop> {
    let Parsed { options, operands, .. } = parse(args, "")?;
    let [folder] = operands.as_slice() else { return Err(usage("ls takes a server's folder")) };
    let target = Target::parse(folder).map_err(usage)?;
    let (client, root) =
        connect(&target, &options, &caller()).map_err(|why| failed(why.to_string()))?;
    let mut fs = NfsFs::new(client, &root, true, folder_server::KEEPS);
    let who = Who { uid: process::uid(), gid: process::gid() };
    let listed = fs.list(who, folder_server::ROOT);
    fs.end();
    let mut names = listed.map_err(|errno| {
        failed(format!("{}: {}", target.source(), io::Error::from_raw_os_error(errno)))
    })?;
    names.sort_by(|a, b| a.name.cmp(&b.name));
    let mut out = io::stdout().lock();
    for listed in &names {
        let slash = if listed.kind == FileType::Directory { "/" } else { "" };
        let _ = out.write_all(listed.name.as_bytes());
        let _ = writeln!(out, "{slash}");
    }
    Ok(())
}
