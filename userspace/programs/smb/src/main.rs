// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! smb(1): a share of a Windows network, or of any server of SMB 2 or 3
//! (Samba, a NAS), as a folder (ADR 0227).
//!
//! - `smb mount [-f] [-o OPTIONS] //SERVER/SHARE[/FOLDER] DIR` signs in,
//!   connects to the share and mounts it at DIR through /devices/fuse
//!   (ADR 0226), then serves it, in the background unless `-f`, until it
//!   is unmounted. mount(8) runs it for `mount -t smb` and `-t cifs`.
//! - `smb shares [-o OPTIONS] //SERVER` lists the server's shares of
//!   files.
//! - `smb ls [-o OPTIONS] //SERVER/SHARE[/FOLDER]` lists a folder.
//!
//! The client is the library beside this command (lib.rs). The options
//! are mount.cifs(8)'s (options.rs). The password is the
//! option's, the credentials file's or `$PASSWD`'s, or else is asked for
//! on the terminal; the account is the option's or `$USER`.

#![forbid(unsafe_code)]

mod sys;

use std::env;
use std::fs::{File, OpenOptions};
use std::io::{self, IsTerminal, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::PathBuf;
use std::process::exit;
use std::time::Duration;

use folder_server::{ANSWER_MAX, Begins, KEEPS, Tree, serve};
use radix_abi::directory::{self, MountFlags};
use radix_abi::startup;
use sysapi::fd::{self, Standard};
use sysapi::kernel::SYS;
use sysapi::process::{self, Fork};
use sysapi::terminal::{self, When};

use smb::options::{Options, Target};
use smb::{Account, Share, Shown, SmbFs};

const USAGE: &str = "usage: smb mount [-f] [-o OPTIONS] //SERVER/SHARE[/FOLDER] DIR
       smb shares [-o OPTIONS] //SERVER
       smb ls [-o OPTIONS] //SERVER/SHARE[/FOLDER]";

const HELP: &str = "Mounts a share of a Windows network (SMB 2 and 3) as a folder, and lists
shares and folders.

  mount   signs in, mounts the share at DIR and serves it until it is
          unmounted (umount DIR); -f stays in the foreground
  shares  lists the server's shares of files
  ls      lists a folder of a share

OPTIONS, comma-separated, as mount.cifs takes them:
  user=NAME            the account (DOMAIN/NAME and NAME%PASSWORD too);
                       $USER if not given
  password=PASSWORD    else credentials=, $PASSWD, or asked for
  domain=DOMAIN        the account's domain or workgroup
  credentials=FILE     username=, password= and domain= lines
  guest                signs in as a guest, without an account
  port=PORT            the server's port (445)
  uid=UID, gid=GID     whose the files are shown as (the caller's)
  file_mode=MODE       the files' modes (0755)
  dir_mode=MODE        the folders' modes (0755)
  ro, rw               mounts to read only, or to write too (rw)

See smb(1).";

/// Why smb stopped: a mistake in how it was run (exit 2), or a failure
/// (exit 1).
enum Fail {
    Usage(String),
    Failed(String),
}

fn usage(what: impl Into<String>) -> Fail {
    Fail::Usage(what.into())
}

fn failed(what: impl Into<String>) -> Fail {
    Fail::Failed(what.into())
}

fn main() {
    let mut args = Vec::new();
    for arg in env::args_os().skip(1) {
        match arg.into_string() {
            Ok(arg) => args.push(arg),
            Err(arg) => {
                eprintln!("smb: {}: not text", arg.to_string_lossy());
                exit(2);
            }
        }
    }
    match run(&args) {
        Ok(()) => exit(0),
        Err(Fail::Usage(what)) => {
            eprintln!("smb: {what}\n{USAGE}");
            exit(2);
        }
        Err(Fail::Failed(what)) => {
            eprintln!("smb: {what}");
            exit(1);
        }
    }
}

fn run(args: &[String]) -> Result<(), Fail> {
    let Some((command, args)) = args.split_first() else { return Err(usage("no command given")) };
    match command.as_str() {
        "mount" => mount(args),
        "shares" => shares(args),
        "ls" => list(args),
        "-h" | "--help" | "help" => {
            println!("{USAGE}\n\n{HELP}");
            Ok(())
        }
        "--version" => {
            println!("smb {}", env!("CARGO_PKG_VERSION"));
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

fn parse(args: &[String], flags: &str) -> Result<Parsed, Fail> {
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

fn mount(args: &[String]) -> Result<(), Fail> {
    let Parsed { mut options, flags, operands } = parse(args, "f")?;
    let [source, dir] = operands.as_slice() else {
        return Err(usage("mount takes a share and a folder"));
    };
    let target = Target::parse(source).map_err(usage)?;
    if target.share.is_empty() {
        return Err(usage(format!("{source}: no share named")));
    }
    let dir = std::fs::canonicalize(dir).map_err(|e| failed(format!("{dir}: {e}")))?;
    if !dir.is_dir() {
        return Err(failed(format!("{}: not a folder", dir.display())));
    }
    let account = account(&target, &mut options)?;
    let (uid, gid) = (process::uid(), process::gid());
    let shown = Shown {
        uid: options.uid.unwrap_or(uid),
        gid: options.gid.unwrap_or(gid),
        file_mode: options.file_mode.unwrap_or(0o755),
        dir_mode: options.dir_mode.unwrap_or(0o755),
    };
    let how = Mount { target, account, dir, shown, read_only: options.read_only };
    if flags.contains(&'f') {
        let (tree, device) = how.mounted().map_err(failed)?;
        return served(&tree, device);
    }
    in_background(&how)
}

/// What to mount, where and how.
struct Mount {
    target: Target,
    account: Account,
    dir: PathBuf,
    shown: Shown,
    read_only: bool,
}

impl Mount {
    /// Connects to the share and mounts it: its files, and the connection
    /// of /devices/fuse to serve them on.
    fn mounted(&self) -> Result<(Tree, OwnedFd), String> {
        let mut share = Share::connect(&self.account, &self.target.share, ANSWER_MAX)
            .map_err(|e| e.to_string())?;
        let source = self.target.source();
        if !self.target.path.is_empty() {
            let info = share.stat(&self.target.path).map_err(|e| format!("{source}: {e}"))?;
            if !info.is_directory {
                return Err(format!("{source}: not a folder"));
            }
        }
        let device = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/devices/fuse")
            .map_err(|e| format!("/devices/fuse: {e}"))?;
        let slot = startup::SLOT_FD_BASE + device.as_raw_fd() as u32;
        let path = self.dir.to_str().ok_or_else(|| format!("{}: not text", self.dir.display()))?;
        let flags = if self.read_only { MountFlags::READ_ONLY } else { MountFlags::NONE };
        directory::mount_fuse(
            &SYS,
            startup::SLOT_ROOT,
            path.trim_start_matches('/').as_bytes(),
            slot,
            source.as_bytes(),
            flags,
        )
        .map_err(|status| format!("cannot mount at {path}: {}", sys::said(status)))?;
        let files = SmbFs::new(share, &self.target.path, self.shown, self.read_only, KEEPS);
        Ok((Tree::alone(Box::new(files)), OwnedFd::from(device)))
    }
}

/// Serves the share until it is unmounted, then signs out.
fn served(tree: &Tree, device: OwnedFd) -> Result<(), Fail> {
    let served = serve(tree, device, Begins::New);
    tree.end(Duration::from_secs(5));
    served.map_err(|e| failed(format!("the mount ended: {e}")))
}

/// Mounts in a process of its own, which serves the share in the
/// background, in a session of its own: this one returns once the share
/// is mounted, or says why it was not.
fn in_background(how: &Mount) -> Result<(), Fail> {
    let (from, to) = fd::pipe().map_err(|err| failed(format!("no pipe: {err}")))?;
    let (mut from, to) = (File::from(from), File::from(to));
    // smb has one thread here (its runtime is made after), which the fork
    // checks, so the child is a whole copy of it.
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
                return Err(failed("the mount's process ended before it mounted the share"));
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
            i32::from(served(&tree, device).is_err())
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

/// Who signs in, and where: the options' account, `$USER`, or a guest;
/// the password as the module says.
fn account(target: &Target, options: &mut Options) -> Result<Account, Fail> {
    if let Some(path) = options.credentials.clone() {
        let text = std::fs::read_to_string(&path).map_err(|e| failed(format!("{path}: {e}")))?;
        options.add_credentials(&text).map_err(|e| failed(format!("{path}: {e}")))?;
    }
    let addr = target.addr(options.port);
    let domain = options.domain.clone().unwrap_or_default();
    if options.guest {
        return Ok(Account { addr, user: String::new(), password: String::new(), domain });
    }
    let user = options
        .user
        .clone()
        .or_else(|| env::var("USER").ok().filter(|user| !user.is_empty()))
        .ok_or_else(|| usage("no account: give user=NAME, or guest"))?;
    let password = match options.password.clone().or_else(|| env::var("PASSWD").ok()) {
        Some(password) => password,
        None => ask(&format!("Password for {user}@{}: ", target.source()))?,
    };
    Ok(Account { addr, user, password, domain })
}

/// Asks for a password on the terminal, without showing it.
fn ask(prompt: &str) -> Result<String, Fail> {
    if !io::stdin().is_terminal() {
        return Err(failed("no password: give password=, credentials= or $PASSWD"));
    }
    eprint!("{prompt}");
    let _ = io::stderr().flush();
    let saved = terminal::attributes(io::stdin()).ok();
    if let Some(saved) = &saved {
        let mut off = *saved;
        off.c_lflag &= !libc::ECHO;
        let _ = terminal::set_attributes(io::stdin(), When::Now, &off);
    }
    let mut line = String::new();
    let read = io::stdin().read_line(&mut line);
    if let Some(saved) = &saved {
        let _ = terminal::set_attributes(io::stdin(), When::Now, saved);
        eprintln!();
    }
    match read {
        Ok(0) => Err(failed("no password given")),
        Ok(_) => Ok(line.strip_suffix('\n').unwrap_or(&line).to_string()),
        Err(e) => Err(failed(format!("cannot read the password: {e}"))),
    }
}

/// `smb shares`: the server's shares of files.
fn shares(args: &[String]) -> Result<(), Fail> {
    let Parsed { mut options, operands, .. } = parse(args, "")?;
    let [server] = operands.as_slice() else { return Err(usage("shares takes a server")) };
    let target = Target::parse(server).map_err(usage)?;
    if !target.share.is_empty() {
        return Err(usage(format!("{server}: give the server alone (//{})", target.host)));
    }
    let account = account(&target, &mut options)?;
    let shares = smb::shares(&account, ANSWER_MAX).map_err(|e| failed(e.to_string()))?;
    let width = shares.iter().map(|share| share.name.chars().count()).max().unwrap_or(0);
    let mut out = io::stdout().lock();
    for share in &shares {
        let line = format!("{:<width$}  {}", share.name, share.comment);
        let _ = writeln!(out, "{}", line.trim_end());
    }
    Ok(())
}

/// `smb ls`: a folder's names, folders with a `/` after.
fn list(args: &[String]) -> Result<(), Fail> {
    let Parsed { mut options, operands, .. } = parse(args, "")?;
    let [folder] = operands.as_slice() else { return Err(usage("ls takes a share's folder")) };
    let target = Target::parse(folder).map_err(usage)?;
    if target.share.is_empty() {
        return Err(usage(format!("{folder}: no share named")));
    }
    let account = account(&target, &mut options)?;
    let mut share =
        Share::connect(&account, &target.share, ANSWER_MAX).map_err(|e| failed(e.to_string()))?;
    let listed = share.list(&target.path);
    share.disconnect();
    let mut entries = listed.map_err(|e| failed(format!("{}: {e}", target.source())))?;
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    let mut out = io::stdout().lock();
    for entry in &entries {
        let slash = if entry.is_directory { "/" } else { "" };
        let _ = writeln!(out, "{}{slash}", entry.name);
    }
    Ok(())
}
