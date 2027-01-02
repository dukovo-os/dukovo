// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How authd(8) starts a session (ADR 0250): the first process of
//! someone who signed in, acting for them, on the terminal sign-in sent.
//!
//! authd holds the names capability (radix-names(2)), which Spark gives
//! only a service whose file asks for it. With it authd stamps a copy of
//! its root for the user, derives one without the bypass right or the
//! control right from it,
//! makes a process, names it for the user and their groups, and gives
//! it that root, the random source, the log and the terminal as its
//! descriptors 0 to 2. The process runs [`FIRST_PROGRAM`], `login
//! --session`, as the user: it makes the terminal its session's and
//! runs their shell. Nothing of authd's own passes to it: not its root,
//! not the names capability, not the bypass right.
//!
//! A person's session has a view of its own for its root (ADRs 0215 and
//! 0255): every name of the root, each at its place, but `/tmp`, which
//! is the person's own, [`TMP`]`/NUMBER`, shared by their sessions and by
//! no one else's. Root's sessions keep the whole tree, as pam_namespace
//! leaves root out.
//!
//! Each of a person's sessions runs in their resource domain,
//! `people/NAME`, which authd makes at their first session (ADR 0630),
//! and a session with a shell holds it in SLOT_DOMAIN with the rights
//! [`DIVIDE`]: `linux run` and containers make their domains below it.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, IsTerminal};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;

use radix_abi::capability::{self, ObjectKind, Rights};
use radix_abi::directory::{self, FileKind, FileStatus, OpenFlags, PathFlags};
use radix_abi::process::LoginKind;
use radix_abi::{Status, names, network, process, resource_domain, startup};

use accounts::User;
use accounts::request::{Launched, Opens, StartedFor};
use file_work::links::ACTIVATION_TOKEN;
use launchers::run::Command;
use manifest::shares::Share;
pub use sysapi::desktop::SCREENS;
use sysapi::desktop::WINDOW_SERVER_SOCKET;

use crate::bundles::run::STARTED_FOR_CLIENT;
use crate::proc;
use crate::sys::{self, SYS};

pub mod served;
mod share_view;

/// What a session runs first: login(1), which makes the terminal the
/// session's and runs the user's shell.
pub const FIRST_PROGRAM: &str = "/system/commands/login";

/// The slots a session's process has, as a POSIX program Spark starts.
pub const SLOTS: u32 = 128;

/// Where each person's own `/tmp` is (ADR 0255): a folder for each
/// account, named by its number, which only root lists.
pub const TMP: &str = "/system/live/authd/tmp";

/// The rights of what a session's view holds: to read and change, and to
/// copy and pass on, as `fork` and `exec` need; never the bypass right,
/// and never control, so nothing is attached to it or mounted in it.
const GIVEN: Rights = Rights(
    Rights::READ.bits() | Rights::WRITE.bits() | Rights::COPY.bits() | Rights::TRANSFER.bits(),
);

/// [`GIVEN`] and the right to pass every folder, whatever its mode: what
/// bundled holds of the tree for a run of an app ([`open_tree`]), and a job
/// as root of the person's it works for ([`root_for`]).
const ROOTS: Rights = Rights(GIVEN.bits() | Rights::BYPASS.bits());

/// The rights a session holds to its person's domain (ADR 0630): to read
/// it and to make domains and processes below it, and to copy and pass
/// it on, as `fork` and `exec` need; never control, which would raise its
/// limits or stop it.
pub const DIVIDE: Rights = Rights(
    Rights::READ.bits() | Rights::WRITE.bits() | Rights::COPY.bits() | Rights::TRANSFER.bits(),
);

/// `user`'s own `/tmp`: theirs, mode 1777 as `/tmp` is, made if it is not
/// there, in [`TMP`], which is root's, mode 0700.
pub fn own_tmp(user: &User) -> io::Result<String> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(TMP)?;
    fs::set_permissions(TMP, fs::Permissions::from_mode(0o700))?;
    let path = format!("{TMP}/{}", user.uid);
    match fs::DirBuilder::new().mode(0o700).create(&path) {
        Err(err) if err.kind() != io::ErrorKind::AlreadyExists => return Err(err),
        _ => {}
    }
    std::os::unix::fs::chown(&path, Some(user.uid), Some(user.gid))?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o1777))?;
    Ok(path)
}

/// Where each person's runtime folder is (ADR 1120): a folder for each
/// account, named by its number, which `XDG_RUNTIME_DIR` names in every
/// program authd starts as them. The folder is root's, mode 0755, so that
/// each person reaches their own.
pub const RUN: &str = "/system/live/authd/run";

/// `user`'s runtime folder: theirs, mode 0700, as the XDG base directory
/// specification asks, made in [`RUN`] if it is not there. authd removes
/// it once their last session has ended ([`remove_runtime_folders`]).
pub fn runtime_folder(user: &User) -> io::Result<String> {
    fs::DirBuilder::new().recursive(true).mode(0o755).create(RUN)?;
    fs::set_permissions(RUN, fs::Permissions::from_mode(0o755))?;
    let path = format!("{RUN}/{}", user.uid);
    match fs::DirBuilder::new().mode(0o700).create(&path) {
        Err(err) if err.kind() != io::ErrorKind::AlreadyExists => return Err(err),
        _ => {}
    }
    std::os::unix::fs::chown(&path, Some(user.uid), Some(user.gid))?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
    Ok(path)
}

/// The folder of the sockets of the people's SSH agents (ADR 0987), one for
/// each account, named by its number. It is root's, so that no program of a
/// person's takes their agent's place.
pub const SSH_AGENTS: &str = "/system/live/authd/ssh-agents";

/// The socket of the SSH agent of the account `uid`.
pub fn ssh_agent_socket(uid: u32) -> String {
    format!("{SSH_AGENTS}/{uid}")
}

/// The `SSH_AUTH_SOCK` that sshd asks for in the session of `user`, whose
/// client forwards its agent: the socket its forwarder listens on, which
/// lies in their runtime folder. Anything else is passed over.
pub fn forwarded_agent<'a>(user: &User, settings: &'a [String]) -> Option<&'a String> {
    let folder = format!("SSH_AUTH_SOCK={RUN}/{}/", user.uid);
    let named = |s: &&String| {
        s.strip_prefix(&folder).is_some_and(|name| !name.is_empty() && !name.contains('/'))
    };
    settings.iter().find(named)
}

/// Removes the runtime folders of the accounts for which `keep` says no
/// and no process runs, with what is in them, as their people have no
/// session left. Says why one could not be removed in authd's log.
pub fn remove_runtime_folders(keep: impl Fn(u32) -> bool) {
    let Ok(entries) = fs::read_dir(RUN) else { return };
    // Whose processes run, read once a folder may go: a session authd does
    // not count, as a help session's or one from before it started again,
    // still has its programs that use the folder.
    let mut running: Option<HashSet<u32>> = None;
    for entry in entries.flatten() {
        let Some(number) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        if keep(number) {
            continue;
        }
        if running.is_none() {
            let Ok(processes) = proc::processes() else { return };
            running = Some(processes.iter().filter(|p| !p.zombie()).map(|p| p.user).collect());
        }
        if running.as_ref().is_some_and(|running| running.contains(&number)) {
            continue;
        }
        if let Err(err) = fs::remove_dir_all(entry.path()) {
            eprintln!("authd: cannot remove {}: {err}", entry.path().display());
        }
    }
}

/// Builds a session's view in `view`, acting for `root`'s name without
/// the bypass right: each name of the root at its place, but `tmp`, which
/// is `tmp` of the root, the person's own, and each of `places`, a folder
/// of the root, by its name. Each place is opened through `stamped`, with the bypass right, into `scratch`, and given without
/// it, so the owners and modes of its files decide, as without the view:
/// but for a `root` that has the right itself, whose view keeps it.
fn build_view(
    root: u32,
    stamped: u32,
    view: u32,
    scratch: u32,
    tmp: &str,
    places: &[(String, &str)],
) -> Result<(), String> {
    let failed =
        |what: String| move |status: Status| format!("{what}: {}", sys::status_name(status.0));
    directory::make_view(&SYS, root, view).map_err(failed("making its view".into()))?;
    // Opens `path` of the root and attaches it at `at` in the view.
    let attach = |path: &str, at: &str, flags: OpenFlags| -> Result<(), String> {
        directory::open(&SYS, stamped, path.as_bytes(), flags, GIVEN, scratch, 0)
            .map_err(failed(format!("opening /{path}")))?;
        let attached = directory::attach(&SYS, view, at.as_bytes(), scratch, false);
        let _ = capability::delete(&SYS, scratch);
        attached.map_err(failed(format!("attaching /{at}")))
    };
    let entries = fs::read_dir("/").map_err(|err| format!("listing /: {err}"))?;
    for entry in entries.flatten() {
        // A name is no path: one that is not UTF-8 is passed over.
        let Ok(name) = entry.file_name().into_string() else { continue };
        if name == "tmp" {
            continue;
        }
        let path = Path::new("/").join(&name);
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        if meta.file_type().is_symlink() {
            let target = fs::read_link(&path).map_err(|err| format!("reading /{name}: {err}"))?;
            directory::attach_link(&SYS, view, name.as_bytes(), target.as_os_str().as_bytes())
                .map_err(failed(format!("attaching /{name}")))?;
        } else if meta.is_dir() {
            attach(&name, &name, OpenFlags::DIRECTORY)?;
        } else if meta.is_file() {
            attach(&name, &name, OpenFlags::NONE)?;
        }
    }
    for (path, name) in places {
        attach(path.trim_start_matches('/'), name, OpenFlags::DIRECTORY)?;
    }
    attach(tmp.trim_start_matches('/'), "tmp", OpenFlags::DIRECTORY)
}

/// The folder at `path`, open for `user`, acting for them and the groups
/// `groups` as each place of a view does ([`build_view`]): it is found with
/// authd's right to pass every folder, and given without it, so that what
/// is made and opened through it is the person's, and no more than theirs.
///
/// # Errors
///
/// Why it cannot be opened, in words.
pub fn open_folder(names: u32, user: &User, groups: &[u32], path: &str) -> Result<OwnedFd, String> {
    let failed = |status: Status| format!("{path}: {}", sys::status_name(status.0));
    let spares = Spares::new(2).map_err(|err| format!("no slots: {err}"))?;
    let (stamped, opened) = (spares.slot(0), spares.slot(1));
    let others: Vec<u8> = groups.iter().flat_map(|g| g.to_le_bytes()).collect();
    names::stamp(&SYS, names, startup::SLOT_ROOT, stamped, user.uid, user.gid, &others)
        .map_err(failed)?;
    let flags = OpenFlags(OpenFlags::DIRECTORY.bits() | OpenFlags::NO_FOLLOW.bits());
    let path = path.trim_start_matches('/').as_bytes();
    // What is opened with that right has it too.
    directory::open(&SYS, stamped, path, flags, GIVEN, opened, 0).map_err(failed)?;
    sysapi::kernel::new_descriptor(|to| capability::derive(&SYS, opened, to, GIVEN, 0))
        .map_err(failed)
}

/// The whole tree, open for `user`, acting for them and the groups `groups`
/// as [`open_folder`]'s folder does, but with authd's right to pass every
/// folder: for bundled, which finds through it the folder of an app's data,
/// that is theirs in folders that are root's alone, and hands on that one
/// without the right (ADR 1099). It is for no program of theirs.
///
/// # Errors
///
/// Why it cannot be opened, in words.
pub fn open_tree(names: u32, user: &User, groups: &[u32]) -> Result<OwnedFd, String> {
    let failed = |status: Status| format!("the tree: {}", sys::status_name(status.0));
    let spares = Spares::new(1).map_err(|err| format!("no slots: {err}"))?;
    let stamped = spares.slot(0);
    let others: Vec<u8> = groups.iter().flat_map(|g| g.to_le_bytes()).collect();
    names::stamp(&SYS, names, startup::SLOT_ROOT, stamped, user.uid, user.gid, &others)
        .map_err(failed)?;
    sysapi::kernel::new_descriptor(|to| capability::derive(&SYS, stamped, to, ROOTS, 0))
        .map_err(failed)
}

/// Builds in `given` the tree for a program that works as root on `user`'s
/// files: each name of the root at its place, held with the bypass right,
/// but `tmp`, which is the person's own, and their served folders. So a path
/// means to root what it means to them, and what root does in `/tmp` stays
/// theirs (ADR 1222).
/// `given`, `view` and `scratch` are empty slots.
///
/// # Errors
///
/// Why it cannot be built, in words.
pub fn root_for(user: &User, given: u32, view: u32, scratch: u32) -> Result<(), String> {
    let tmp = own_tmp(user).map_err(|err| format!("{}'s /tmp: {err}", user.name))?;
    build_view(startup::SLOT_ROOT, startup::SLOT_ROOT, view, scratch, &tmp, &[])?;
    served::attach(user, view, served::Acts::AsRoot, [scratch, given]);
    capability::derive(&SYS, view, given, ROOTS, 0)
        .map_err(|status| format!("the tree: {}", sys::status_name(status.0)))
}

/// The environment variable that says which descriptor holds the names
/// capability Spark gave authd (service.toml(5), `names`).
pub const NAMES_DESCRIPTOR: &str = "NAMES_DESCRIPTOR";

/// The slot of the names capability Spark gave authd, if it did.
pub fn names_slot() -> Option<u32> {
    let fd: i32 = std::env::var(NAMES_DESCRIPTOR).ok()?.parse().ok()?;
    let slot = sys::slot_of(fd);
    let info = capability::info(&SYS, slot).ok()?;
    (info.kind == ObjectKind::Names).then_some(slot)
}

/// The most descriptors a request comes with: an `elevate` request's
/// three for the command and its pipe, and a `run-app` or `run-data`
/// request's three for the program and its link.
pub const DESCRIPTORS_MAX: usize = 4;

/// Reads from `stream` into `buffer`, as read(2) does, and keeps the
/// descriptors sent with the bytes (SCM_RIGHTS) in `fds`, up to
/// [`DESCRIPTORS_MAX`] in all; any more are closed.
pub fn receive(
    stream: &UnixStream,
    buffer: &mut [u8],
    fds: &mut Vec<OwnedFd>,
) -> io::Result<usize> {
    sysapi::net::receive_with_fds(stream, buffer, fds, DESCRIPTORS_MAX)
}

/// The name of the terminal in `fd`, as `pts/3`.
pub fn terminal_name(fd: impl AsFd) -> String {
    match sysapi::terminal::path(fd) {
        Ok(path) => crate::util::terminal_name(&path.to_string_lossy()).to_string(),
        Err(_) => "a terminal".into(),
    }
}

/// Makes `terminal` `user`'s, whose session starts on it, so that they
/// alone open it by its name. Only a terminal of root's, as those that
/// consoled(8), serial-console(8), sshd(8) and admind(8) made for whoever
/// signs in there are: a person's own, on which they started a session of
/// another's, stays theirs. Nothing if `terminal` is none.
///
/// The change is made through authd's own open of it: a descriptor acts
/// for who opened it, and a service that made the terminal may not give
/// what is its away.
fn give_terminal(terminal: BorrowedFd<'_>, user: &User) -> io::Result<()> {
    if user.uid == 0 || !terminal.is_terminal() {
        return Ok(());
    }
    let sent = File::from(terminal.try_clone_to_owned()?).metadata()?;
    if sent.uid() != 0 {
        return Ok(());
    }
    let own = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY | libc::O_CLOEXEC)
        .open(sysapi::terminal::path(terminal)?)?;
    if own.metadata()?.ino() != sent.ino() {
        return Err(io::Error::other("its name is another terminal's"));
    }
    std::os::unix::fs::fchown(&own, Some(user.uid), Some(user.gid))?;
    own.set_permissions(fs::Permissions::from_mode(0o600))
}

/// `term` if it is a terminal type a session may be given, `dumb` if not:
/// letters, digits, `-`, `_`, `.` and `+`, at most 64.
pub fn terminal_type(term: &str) -> &str {
    let fine = |c: char| c.is_ascii_alphanumeric() || "-_.+".contains(c);
    if !term.is_empty() && term.len() <= 64 && term.chars().all(fine) { term } else { "dumb" }
}

/// The environment a session starts with: what login(1) sets on Linux,
/// over what Spark gives every POSIX program. `PATH` names the system's
/// commands, then the folders where bundled(8) links the commands of the
/// bundles for everyone and of the person's own (ADR 0225), so that
/// installing never edits it. OpenSSH's askpass is the keyring's, and a
/// person's agent theirs.
pub fn environment(user: &User, term: &str) -> Vec<String> {
    let home = user.home.trim_end_matches('/');
    let mut env = vec![
        format!("HOME={}", user.home),
        format!("SHELL={}", user.shell),
        format!("USER={}", user.name),
        format!("LOGNAME={}", user.name),
        format!("PATH=/system/commands:/applications/commands:{home}/applications/commands"),
        format!("TERM={}", terminal_type(term)),
        "LANG=C.UTF-8".into(),
        "EDITOR=nano".into(),
        // OpenSSH asks each question through ssh-askpass-keyring, which
        // gives key passphrases from the keyring (ADR 0395); `force`, as
        // OpenSSH otherwise uses an askpass only on a graphical display.
        "SSH_ASKPASS=/system/commands/ssh-askpass-keyring".into(),
        "SSH_ASKPASS_REQUIRE=force".into(),
    ];
    if user.is_person() {
        env.push(format!("SSH_AUTH_SOCK={}", ssh_agent_socket(user.uid)));
    }
    env
}

/// The block `exec` takes (radix-process(2)): `args` with `env`, in `/`.
pub fn exec_block(path: &[u8], args: &[&[u8]], env: &[String]) -> Vec<u8> {
    exec_block_in(b"/", path, args, env)
}

/// The block `exec` takes: `args` with `env`, in the folder `cwd`.
pub fn exec_block_in(cwd: &[u8], path: &[u8], args: &[&[u8]], env: &[String]) -> Vec<u8> {
    let mut block = Vec::new();
    let header = [process::EXEC_VERSION, args.len() as u32, env.len() as u32, 2];
    for word in header {
        block.extend_from_slice(&word.to_le_bytes());
    }
    let strings = args.iter().copied().chain(env.iter().map(String::as_bytes)).chain([cwd, path]);
    for string in strings {
        block.extend_from_slice(string);
        block.push(0);
    }
    block
}

/// Slots of our own to put capabilities in, for as long as they live:
/// those of descriptors of /devices/null, emptied once all are open. An
/// empty slot is a free descriptor to the C library, which the next open
/// would take, so emptying each as it opened would give the same slot
/// every time. Closing the descriptors deletes what is in them.
pub struct Spares(Vec<File>);

impl Spares {
    pub fn new(count: usize) -> io::Result<Spares> {
        let files =
            (0..count).map(|_| File::open("/devices/null")).collect::<io::Result<Vec<_>>>()?;
        for file in &files {
            let _ = capability::delete(&SYS, sysapi::kernel::slot_of(file));
        }
        Ok(Spares(files))
    }

    pub fn slot(&self, index: usize) -> u32 {
        sysapi::kernel::slot_of(&self.0[index])
    }

    /// Those at `kept` alone, in this order, each as the file that a call put
    /// in its slot; the others go.
    #[cfg_attr(not(target_os = "radix"), allow(dead_code))]
    pub fn into_these<const N: usize>(self, kept: [usize; N]) -> [Option<File>; N] {
        let mut files: Vec<Option<File>> = self.0.into_iter().map(Some).collect();
        kept.map(|index| files.get_mut(index).and_then(Option::take))
    }
}

/// The environment variable that names the console a session is at, by
/// its number, as on Linux: consoled sets it for what it starts on a
/// console, and a sign-in there has authd set it for the session.
pub const CONSOLE: &str = "XDG_VTNR";

/// What a sign-in program says of the terminal a session starts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct At<'a> {
    /// The terminal's type, for `TERM`.
    pub term: &'a str,
    /// The console's number, if the terminal is a console of consoled's.
    pub console: Option<u32>,
}

impl At<'_> {
    /// The environment `user`'s session starts with on such a terminal:
    /// [`environment`], and the console's number where there is one.
    pub fn environment(&self, user: &User) -> Vec<String> {
        let mut env = environment(user, self.term);
        env.extend(self.console.map(|number| format!("{CONSOLE}={number}")));
        env
    }
}

/// What a session's first program, `login --session`, does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct First<'a> {
    /// The command it runs with the shell's `-c`, if there is one; a
    /// login shell otherwise.
    pub command: Option<&'a [u8]>,
    /// Whether it asks for a new password first, as the account's is to
    /// be changed at its next sign-in (ADR 1115).
    pub change_password: bool,
}

impl<'a> First<'a> {
    /// login's arguments.
    fn args(&self) -> Vec<&'a [u8]> {
        let mut args: Vec<&[u8]> = vec![b"login", b"--session"];
        if self.change_password {
            args.push(b"--change-password");
        }
        if let Some(command) = self.command {
            args.extend([b"--command".as_slice(), command]);
        }
        args
    }
}

/// Starts `user`'s session on `terminal`, which is as `at` says, acting
/// for them and the groups `groups`, with the names capability in
/// `names`, in the domain in slot `domain` if there is one: `login
/// --session`, which does what `first` says. Returns the number of its
/// first process, a child of authd's.
pub fn start(
    names: u32,
    user: &User,
    groups: &[u32],
    terminal: &OwnedFd,
    at: At<'_>,
    first: First<'_>,
    domain: Option<u32>,
) -> Result<u64, String> {
    let tty = terminal.as_fd();
    let args = first.args();
    let program = Program {
        what: "the session",
        path: FIRST_PROGRAM,
        args: &args,
        folder: b"/",
        env: at.environment(user),
        descriptors: &[(tty, 0), (tty, 1), (tty, 2)],
        network: true,
        jit: true,
        shares: None,
        domain,
        divides: true,
        login: Login::New(LoginKind::Console),
    };
    launch(names, user, groups, &program)
}

/// The environment variable that names the help session a help screen's
/// shell runs in (ADR 0540).
pub const HELP_SESSION: &str = "HELP_SESSION";

/// Starts `user`'s shell in the help screen of the help session `id`, on
/// `terminal`, in the resource domain in slot `domain`, acting for them
/// and the groups `groups`, as [`start`] starts a session. Returns the
/// number of its first process, a child of authd's.
pub fn start_help(
    names: u32,
    user: &User,
    groups: &[u32],
    terminal: &OwnedFd,
    term: &str,
    domain: u32,
    id: &str,
) -> Result<u64, String> {
    let tty = terminal.as_fd();
    let mut env = environment(user, term);
    env.push(format!("{HELP_SESSION}={id}"));
    let program = Program {
        what: "the help screen",
        path: FIRST_PROGRAM,
        args: &[b"login", b"--session"],
        folder: b"/",
        env,
        descriptors: &[(tty, 0), (tty, 1), (tty, 2)],
        network: true,
        jit: true,
        shares: None,
        domain: Some(domain),
        divides: true,
        login: Login::New(LoginKind::Help),
    };
    launch(names, user, groups, &program)
}

/// What an SSH session runs on: the terminal sshd made for it, or three
/// pipes for its standard input, output and error.
pub enum SshIo<'a> {
    /// A terminal, as the session's 0, 1 and 2.
    Terminal(&'a OwnedFd),
    /// The session's 0, 1 and 2.
    Pipes([&'a OwnedFd; 3]),
}

/// The environment an SSH session starts with (ADR 0347): a console
/// session's, but with `TERM` only on a terminal, the client's
/// `language` settings over `LANG`, and what Linux's sshd adds:
/// `SSH_CLIENT`, `SSH_CONNECTION`, and `SSH_TTY` on a terminal.
/// `connection` is the client's address and port, then this machine's.
pub fn ssh_environment(
    user: &User,
    term: Option<&str>,
    tty: Option<&str>,
    connection: &str,
    language: &[String],
) -> Vec<String> {
    let mut env: Vec<String> = environment(user, term.unwrap_or(""))
        .into_iter()
        .filter(|v| term.is_some() || !v.starts_with("TERM="))
        .filter(|v| !(v.starts_with("LANG=") && language.iter().any(|l| l.starts_with("LANG="))))
        .collect();
    env.extend(language.iter().cloned());
    let words: Vec<&str> = connection.split(' ').collect();
    if let [address, port, _, local_port] = words[..] {
        env.push(format!("SSH_CLIENT={address} {port} {local_port}"));
    }
    env.push(format!("SSH_CONNECTION={connection}"));
    if let Some(tty) = tty {
        env.push(format!("SSH_TTY={tty}"));
    }
    env
}

/// What a shell on a terminal of the web console has set besides a
/// console session's environment (ADR 0517): the console's terminal draws
/// any colour, and a program may tell it is in the console.
pub const WEB_TERMINAL_SETTINGS: [&str; 2] = ["COLORTERM=truecolor", "DUKOVO_CONSOLE=1"];

/// The environment a program of the web console starts with as `user`: a
/// console session's on terminal type `term`, with the browser's
/// `language` settings over `LANG`.
pub fn web_environment(user: &User, term: &str, language: &[String]) -> Vec<String> {
    let mut env: Vec<String> = environment(user, term)
        .into_iter()
        .filter(|v| !(v.starts_with("LANG=") && language.iter().any(|l| l.starts_with("LANG="))))
        .collect();
    env.extend(language.iter().cloned());
    env
}

/// The environment a shell of the web console's terminal starts with
/// (ADR 0517): [`web_environment`]'s and [`WEB_TERMINAL_SETTINGS`].
pub fn web_terminal_environment(user: &User, term: &str, language: &[String]) -> Vec<String> {
    let mut env = web_environment(user, term, language);
    env.extend(WEB_TERMINAL_SETTINGS.map(String::from));
    env
}

/// Starts a pane of the web console's terminal as `user` (ADR 0517), as
/// an SSH session on a terminal starts: `login --session` on `tty`, which
/// becomes its controlling terminal, acting for them and the groups
/// `groups`, with the names capability in `names`, in the environment
/// `env`, in the domain in slot `domain` if there is one, doing what
/// `first` says: their login shell, or a container's (ADR 1151). Returns
/// the number of its first process, a child of authd's.
pub fn start_web_terminal(
    names: u32,
    user: &User,
    groups: &[u32],
    tty: &OwnedFd,
    env: Vec<String>,
    domain: Option<u32>,
    first: First<'_>,
) -> Result<u64, String> {
    let tty = tty.as_fd();
    let args = first.args();
    let program = Program {
        what: "the console terminal's shell",
        path: FIRST_PROGRAM,
        args: &args,
        folder: b"/",
        env,
        descriptors: &[(tty, 0), (tty, 1), (tty, 2)],
        network: true,
        jit: true,
        shares: None,
        domain,
        divides: true,
        login: Login::New(LoginKind::Web),
    };
    launch(names, user, groups, &program)
}

/// Starts a session as [`start`] does, for nobody and in the domain in slot
/// `domain`, or in authd's, to see whether one can be (ADR 1363): on the null device, its
/// shell runs `true` and ends. Returns the number of its first process, a
/// child of authd's.
///
/// # Errors
///
/// The step that failed, and why.
pub fn start_check(names: u32, domain: Option<u32>) -> Result<u64, String> {
    let null = File::options()
        .read(true)
        .write(true)
        .open("/devices/null")
        .map_err(|err| format!("/devices/null: {err}"))?;
    let null = null.as_fd();
    let user = User { shell: accounts::SHELL.into(), ..nobody() };
    let args = First { command: Some(b"true"), change_password: false }.args();
    let program = Program {
        what: "a session",
        path: FIRST_PROGRAM,
        args: &args,
        folder: b"/",
        env: environment(&user, ""),
        descriptors: &[(null, 0), (null, 1), (null, 2)],
        network: true,
        jit: true,
        shares: None,
        domain,
        divides: true,
        login: Login::New(LoginKind::Job),
    };
    launch(names, &user, &[], &program)
}

/// Removes the folder for temporary files that [`start_check`]'s session
/// got, which is empty; its runtime folder goes as every other does.
pub fn forget_check() {
    let _ = fs::remove_dir(format!("{TMP}/{NOBODY}"));
}

/// Starts `user`'s session over SSH (ADR 0347), acting for them and the
/// groups `groups`, with the names capability in `names`: `login
/// --session`, which does what `first` says, on `io`, in the environment
/// `env`, in the domain in slot `domain` if there is one. Returns the
/// number of its first process, a child of authd's.
pub fn start_ssh(
    names: u32,
    user: &User,
    groups: &[u32],
    io: &SshIo,
    env: Vec<String>,
    first: First<'_>,
    domain: Option<u32>,
) -> Result<u64, String> {
    let descriptors = match io {
        SshIo::Terminal(tty) => {
            let tty = tty.as_fd();
            [(tty, 0), (tty, 1), (tty, 2)]
        }
        SshIo::Pipes([input, output, error]) => {
            [(input.as_fd(), 0), (output.as_fd(), 1), (error.as_fd(), 2)]
        }
    };
    let args = first.args();
    let program = Program {
        what: "the SSH session",
        path: FIRST_PROGRAM,
        args: &args,
        folder: b"/",
        env,
        descriptors: &descriptors,
        network: true,
        jit: true,
        shares: None,
        domain,
        divides: true,
        login: Login::New(LoginKind::Ssh),
    };
    launch(names, user, groups, &program)
}

/// sshd(8), whose `--forward` makes an SSH connection's forwarded
/// connections, and listens on the ports its client forwards (ADR 0349).
pub const FORWARDER: &str = "/system/commands/sshd";

/// Starts the forwarder of `user`'s SSH connection, `sshd --forward`,
/// acting for them and the groups `groups`, with the network a session
/// gets (ADR 0257) and nothing else of a session's: no shell runs it, as
/// what a shell's startup writes would break its frames. Its 0, 1 and 2
/// are `pipes`, and its environment `env`. It runs in the domain in slot
/// `domain` if there is one. Returns the number of its process, a child
/// of authd's.
pub fn start_forwarder(
    names: u32,
    user: &User,
    groups: &[u32],
    [input, output, error]: [&OwnedFd; 3],
    env: Vec<String>,
    domain: Option<u32>,
) -> Result<u64, String> {
    let program = Program {
        what: "the SSH connection's forwarder",
        path: FORWARDER,
        args: &[b"sshd", b"--forward"],
        folder: b"/",
        env,
        descriptors: &[(input.as_fd(), 0), (output.as_fd(), 1), (error.as_fd(), 2)],
        network: true,
        jit: false,
        shares: None,
        domain,
        divides: false,
        login: Login::New(LoginKind::Ssh),
    };
    launch(names, user, groups, &program)
}

/// The shell that runs a person's job (ADR 0478).
pub const JOB_SHELL: &str = "/system/commands/sh";

/// A person's job, as authd(8) runs it for timerd(8).
pub struct Job<'a> {
    /// The folder it starts in.
    pub folder: &'a str,
    /// The command, which `sh -c` runs.
    pub command: &'a str,
    /// Where its standard output and error go.
    pub output: &'a OwnedFd,
}

/// Starts a job of `user`'s (ADR 0478), acting for them and the groups
/// `groups`: `sh -c` with its command, in its folder, with the null
/// device as its 0 and its output as its 1 and 2, the environment `env`,
/// and the network a session gets (ADR 0257), in the domain in slot
/// `domain` if there is one. Returns the number of its process, a child
/// of authd's.
pub fn start_job(
    names: u32,
    user: &User,
    groups: &[u32],
    job: &Job,
    env: Vec<String>,
    domain: Option<u32>,
) -> Result<u64, String> {
    let null = File::open("/devices/null")
        .map_err(|err| format!("cannot start the job: /devices/null: {err}"))?;
    let (null, output) = (null.as_fd(), job.output.as_fd());
    let program = Program {
        what: "the job",
        path: JOB_SHELL,
        args: &[b"sh", b"-c", job.command.as_bytes()],
        folder: job.folder.as_bytes(),
        env,
        descriptors: &[(null, 0), (output, 1), (output, 2)],
        network: true,
        jit: true,
        shares: None,
        domain,
        divides: true,
        login: Login::New(LoginKind::Job),
    };
    launch(names, user, groups, &program)
}

/// smbd(8)'s worker, which serves a Windows PC's share session as the
/// person who signed in (ADR 0228).
pub const SHARE_PROGRAM: &str = "/system/commands/smbd";

/// Starts the worker of a share session of `user`'s, acting for them and
/// the groups `groups`, with the descriptors smbd sent: `session`, the
/// pipe it reads the session from, as its 0; `connection`, the PC's, as
/// its 3; and `log`, smbd's standard error, as its 1 and 2. It gets no
/// network of its own: only the connection it serves. It runs in the
/// domain in slot `domain` if there is one. Returns the number of its
/// process, a child of authd's.
pub fn start_share(
    names: u32,
    user: &User,
    groups: &[u32],
    [session, connection, log]: [&OwnedFd; 3],
    domain: Option<u32>,
) -> Result<u64, String> {
    let home = user.home.trim_end_matches('/');
    let program = Program {
        what: "the share session",
        path: SHARE_PROGRAM,
        args: &[b"smbd", b"--worker"],
        folder: b"/",
        env: vec![
            format!("HOME={}", user.home),
            format!("USER={}", user.name),
            format!("LOGNAME={}", user.name),
            format!("PATH=/system/commands:/applications/commands:{home}/applications/commands"),
            "LANG=C.UTF-8".into(),
        ],
        descriptors: &[
            (session.as_fd(), 0),
            (log.as_fd(), 1),
            (log.as_fd(), 2),
            (connection.as_fd(), 3),
        ],
        network: false,
        jit: false,
        shares: None,
        domain,
        divides: false,
        login: Login::New(LoginKind::Share),
    };
    launch(names, user, groups, &program)
}

/// docd(8), the file service of a person (ADR 1220).
pub const FILE_SERVICE: &str = "/system/commands/docd";

/// Starts `user`'s file service, acting for them and the groups `groups`,
/// in their home, with the null device as its 0, 1 and 2, in the domain in
/// slot `domain` if there is one. It is in no login session, so that the
/// end of one leaves its work alone, and gets no network: the folders of
/// other computers are the kernel's or another program's to reach. Returns
/// the number of its process, a child of authd's.
pub fn start_file_service(
    names: u32,
    user: &User,
    groups: &[u32],
    domain: Option<u32>,
) -> Result<u64, String> {
    let null = File::open("/devices/null")
        .map_err(|err| format!("cannot start the file service: /devices/null: {err}"))?;
    let null = null.as_fd();
    let mut env = environment(user, "");
    env.retain(|setting| !setting.starts_with("TERM="));
    let program = Program {
        what: "the file service",
        path: FILE_SERVICE,
        args: &[b"docd"],
        folder: user.home.as_bytes(),
        env,
        descriptors: &[(null, 0), (null, 1), (null, 2)],
        network: false,
        jit: false,
        shares: None,
        domain,
        divides: false,
        login: Login::Join(0),
    };
    launch(names, user, groups, &program)
}

/// ssh-agent-keyring(1), the SSH agent of a person (ADR 0987).
pub const SSH_AGENT: &str = "/system/commands/ssh-agent-keyring";

/// Starts `user`'s SSH agent, acting for them and the groups `groups`, with
/// `listener`, its socket, as its 3 and the null device as its 0, 1 and 2,
/// in the domain in slot `domain` if there is one. It is in no login
/// session, as it serves all of them, and gets no network. Returns the
/// number of its process, a child of authd's.
pub fn start_ssh_agent(
    names: u32,
    user: &User,
    groups: &[u32],
    listener: &UnixListener,
    domain: Option<u32>,
) -> Result<u64, String> {
    let null = File::open("/devices/null")
        .map_err(|err| format!("cannot start the SSH agent: /devices/null: {err}"))?;
    let null = null.as_fd();
    let mut env = environment(user, "");
    env.retain(|setting| !setting.starts_with("TERM="));
    let program = Program {
        what: "the SSH agent",
        path: SSH_AGENT,
        args: &[b"ssh-agent-keyring"],
        folder: b"/",
        env,
        descriptors: &[(null, 0), (null, 1), (null, 2), (listener.as_fd(), 3)],
        network: false,
        jit: false,
        shares: None,
        domain,
        divides: false,
        login: Login::Join(0),
    };
    launch(names, user, groups, &program)
}

/// admind(8)'s worker, which serves a web console session, or an API
/// token's calls, as the person who signed in (ADR 0514).
pub const CONSOLE_WORKER: &str = "/system/commands/admind";

/// Starts the worker of a web console session of `user`'s, `admind
/// --worker`, acting for them and the groups `groups`, with the network a
/// session gets (ADR 0257), and nothing else of a session's: no shell
/// runs it, as what a shell's startup writes would break its frames. Its
/// 0 is `calls`, the pipe admind sends the session's requests on, its 3 is
/// `replies`, the pipe admind reads the answers from, and its 1 and 2 are
/// `log`. It runs in the domain in slot `domain` if there is one. Returns
/// the number of its process, a child of authd's.
pub fn start_console(
    names: u32,
    user: &User,
    groups: &[u32],
    [calls, replies, log]: [&OwnedFd; 3],
    domain: Option<u32>,
) -> Result<u64, String> {
    let program = Program {
        what: "the web console's worker",
        path: CONSOLE_WORKER,
        args: &[b"admind", b"--worker"],
        folder: b"/",
        env: environment(user, "dumb"),
        descriptors: &[
            (calls.as_fd(), 0),
            (log.as_fd(), 1),
            (log.as_fd(), 2),
            (replies.as_fd(), 3),
        ],
        network: true,
        jit: false,
        shares: None,
        domain,
        divides: false,
        login: Login::New(LoginKind::Web),
    };
    launch(names, user, groups, &program)
}

/// nfsd(8)'s worker, which serves NFS's calls as a person (ADR 0343).
pub const NFS_PROGRAM: &str = "/system/commands/nfsd";

/// The number of the user no one is, whom NFS serves root as, and a
/// number with no person's account: as Linux's `nobody`, it owns nothing
/// and no account has it.
pub const NOBODY: u32 = 65_534;

/// Who an NFS worker for root, or for a number with no person's
/// account, runs as.
pub fn nobody() -> User {
    User {
        name: "nobody".into(),
        uid: NOBODY,
        gid: NOBODY,
        full_name: String::new(),
        home: "/".into(),
        shell: String::new(),
    }
}

/// Starts an NFS worker as `user`, acting for them and the groups
/// `groups`, with the descriptors nfsd sent: the read end of nfsd's pipe
/// of requests as its 3, the write end of the pipe of its answers as its
/// 4, and nfsd's standard error as its 1 and 2; its 0 is /dev/null. Its
/// view holds the folders of `shares` alone, each at `/.nfs-` and its key
/// in hexadecimal, opened past the folders above them as Linux's server
/// does: below each, the owners and modes of the files decide. It gets no
/// network. Returns the number of its process, a child of authd's.
pub fn start_nfs(
    names: u32,
    user: &User,
    groups: &[u32],
    [requests, answers, log]: [&OwnedFd; 3],
    shares: &[Share],
) -> Result<u64, String> {
    // Rust's runtime opens /dev/null for a standard descriptor that is
    // closed, and aborts if it cannot, as it cannot in the worker's view.
    let null = File::open("/dev/null")
        .map_err(|err| format!("cannot start the NFS worker: /dev/null: {err}"))?;
    let program = Program {
        what: "the NFS worker",
        path: NFS_PROGRAM,
        args: &[b"nfsd", b"--worker"],
        folder: b"/",
        env: vec![format!("USER={}", user.name), "HOME=/".into(), "LANG=C.UTF-8".into()],
        descriptors: &[
            (null.as_fd(), 0),
            (log.as_fd(), 1),
            (log.as_fd(), 2),
            (requests.as_fd(), 3),
            (answers.as_fd(), 4),
        ],
        network: false,
        jit: false,
        shares: Some(shares),
        domain: None,
        divides: false,
        login: Login::New(LoginKind::Share),
    };
    launch(names, user, groups, &program)
}

/// Starts `command`, the program at `path` and its arguments, its name
/// first, as `user` for the web console's follow of the log (ADR 0518),
/// acting for them and the groups `groups`, with the names capability in
/// `names`: in their own view, with no network, with `null`, `output` and
/// `errors` as its 0, 1 and 2, in the domain in slot `domain` if there is
/// one. Returns the number of its process, a child of authd's.
pub fn start_console_follow(
    names: u32,
    user: &User,
    groups: &[u32],
    path: &str,
    command: &[Vec<u8>],
    [null, output, errors]: [&OwnedFd; 3],
    domain: Option<u32>,
) -> Result<u64, String> {
    let args: Vec<&[u8]> = command.iter().map(Vec::as_slice).collect();
    let program = Program {
        what: "the console's follow of the log",
        path,
        args: &args,
        folder: b"/",
        env: vec![
            format!("USER={}", user.name),
            format!("LOGNAME={}", user.name),
            format!("HOME={}", user.home),
            "LANG=C.UTF-8".into(),
        ],
        descriptors: &[(null.as_fd(), 0), (output.as_fd(), 1), (errors.as_fd(), 2)],
        network: false,
        jit: false,
        shares: None,
        domain,
        divides: false,
        login: Login::New(LoginKind::Web),
    };
    launch(names, user, groups, &program)
}

/// Starts `command`, the program at `path` and its arguments, its name
/// first, as `user` for the web console (ADR 1150), acting for them and
/// the groups `groups`, with the names capability in `names`, in the
/// environment `env`, with `fds` as its 0, 1 and 2. It has what a shell of
/// theirs on the console's terminal has: their own view, the network, the
/// jit capability, and the domain in slot `domain`, if there is one, held
/// with the rights [`DIVIDE`], which a container it starts needs. Returns
/// the number of its process, a child of authd's.
#[allow(clippy::too_many_arguments)]
pub fn start_console_run(
    names: u32,
    user: &User,
    groups: &[u32],
    path: &str,
    command: &[Vec<u8>],
    env: Vec<String>,
    [input, output, errors]: [&OwnedFd; 3],
    domain: Option<u32>,
) -> Result<u64, String> {
    let args: Vec<&[u8]> = command.iter().map(Vec::as_slice).collect();
    let program = Program {
        what: "the console's command",
        path,
        args: &args,
        folder: b"/",
        env,
        descriptors: &[(input.as_fd(), 0), (output.as_fd(), 1), (errors.as_fd(), 2)],
        network: true,
        jit: true,
        shares: None,
        domain,
        divides: true,
        login: Login::New(LoginKind::Web),
    };
    launch(names, user, groups, &program)
}

/// The window server's program, which is a screen session's keeper as
/// `windowd --keep-screen` (ADR 1120).
pub const WINDOW_SERVER: &str = "/system/commands/windowd";

/// The path of the Wayland socket of screen session `number`.
pub fn wayland_display(number: u64) -> String {
    format!("{SCREENS}/{number}/{WINDOW_SERVER_SOCKET}")
}

/// The environment of the programs of `user`'s screen session `number`:
/// [`environment`]'s without a terminal, and what a Wayland session's
/// programs read.
pub fn screen_environment(user: &User, number: u64) -> Vec<String> {
    let mut env = environment(user, "");
    env.retain(|setting| !setting.starts_with("TERM="));
    env.extend([
        format!("WAYLAND_DISPLAY={}", wayland_display(number)),
        "XDG_SESSION_TYPE=wayland".into(),
        format!("XDG_SESSION_ID={number}"),
        "XDG_CURRENT_DESKTOP=Dukovo".into(),
    ]);
    env
}

/// What the keeper of a new screen session gets, beside `/devices/null`
/// as its 0, 1 and 2 (it says what it must in the system's log): the
/// session's display holder as its 3 and sessiond's link as its 4. Its 5,
/// 6 and 7 are the listening sockets `wayland-0`, `wayland-0.apps` and
/// `actions-0`.
pub struct Keeper<'a> {
    /// `/devices/null`.
    pub null: BorrowedFd<'a>,
    /// The display holder sessiond opened for the session.
    pub holder: BorrowedFd<'a>,
    /// The window server's end of the link.
    pub link: BorrowedFd<'a>,
    /// The slot of the domain it runs in, `people/=screen-N`.
    pub domain: u32,
}

/// Starts the keeper of a new screen session of `user`'s, `windowd
/// --keep-screen` (ADR 1120), acting for them and the groups `groups`,
/// in a new login session of kind `screen`, whose number is the keeper's
/// process number: `sockets` makes the session's listening sockets for
/// that number before the keeper runs. Returns the number.
pub fn start_keeper(
    names: u32,
    user: &User,
    groups: &[u32],
    keeper: &Keeper<'_>,
    sockets: impl FnOnce(u64) -> Result<[OwnedFd; 3], String>,
) -> Result<u64, String> {
    let program = Program {
        what: "the screen session's keeper",
        path: WINDOW_SERVER,
        args: &[b"windowd", b"--keep-screen"],
        folder: b"/",
        env: Vec::new(),
        descriptors: &[
            (keeper.null, 0),
            (keeper.null, 1),
            (keeper.null, 2),
            (keeper.holder, 3),
            (keeper.link, 4),
        ],
        network: false,
        jit: false,
        shares: None,
        domain: Some(keeper.domain),
        divides: false,
        login: Login::New(LoginKind::Screen),
    };
    launch_then(names, user, groups, &program, |number| {
        let [wayland, apps, actions] = sockets(number)?;
        Ok(Late {
            descriptors: vec![(wayland, 5), (apps, 6), (actions, 7)],
            env: screen_environment(user, number),
            ..Late::default()
        })
    })
}

/// What the first program of a screen session starts.
#[derive(Clone, Copy, Debug)]
pub enum Starts<'a> {
    /// What the person's settings name.
    Theirs,
    /// This command, in place of the person's own.
    Command(&'a [String]),
    /// Nothing: authd starts the system's terminal itself
    /// ([`start_in_screen`]).
    Nothing,
}

/// Starts the first program of `user`'s screen session `number`, `login
/// --screen`, acting for them and the groups `groups`, joined to that
/// login session, in the domain in slot `domain` if there is one, with
/// `null` as its 0, 1 and 2; it starts what `starts` says. Returns the
/// number of its process, a child of authd's.
pub fn start_screen(
    names: u32,
    user: &User,
    groups: &[u32],
    number: u64,
    null: BorrowedFd<'_>,
    domain: Option<u32>,
    starts: Starts<'_>,
) -> Result<u64, String> {
    let mut args: Vec<&[u8]> = vec![b"login", b"--screen"];
    match starts {
        Starts::Theirs => {}
        Starts::Command(command) => {
            args.push(b"--");
            args.extend(command.iter().map(String::as_bytes));
        }
        Starts::Nothing => args.push(b"--no-command"),
    }
    let program = Program {
        what: "the screen session",
        path: FIRST_PROGRAM,
        args: &args,
        folder: b"/",
        env: screen_environment(user, number),
        descriptors: &[(null, 0), (null, 1), (null, 2)],
        network: true,
        jit: true,
        shares: None,
        domain,
        divides: true,
        login: Login::Join(number),
    };
    launch(names, user, groups, &program)
}

/// The terminal of the system (ADR 1063), which a screen session starts
/// with unless its person set another command, and Ctrl+Alt+T starts.
pub const TERMINAL: &str = "/system/commands/terminal";

/// What the terminal runs in the shell's place to show the actions log:
/// actions(1), which waits for a key so that the window stays. actionsd
/// takes what a system terminal runs itself for the person's own.
pub const ACTIONS_LOG: &[&str] = &["/system/commands/actions", "log", "--wait"];

/// A program of the system's to start in a screen session.
#[derive(Clone, Copy, Debug)]
pub struct InScreen<'a> {
    /// The login session's number.
    pub number: u64,
    /// The null device, its 0, 1 and 2.
    pub null: BorrowedFd<'a>,
    /// The slot of the domain it runs in, if there is one.
    pub domain: Option<u32>,
    /// Whether it may make domains below that one.
    pub divides: bool,
    /// Its path and its arguments.
    pub command: &'a [&'a str],
    /// Whom it is started for: it is told of a client, and of nobody else.
    pub whom: StartedFor,
    /// The token by which its window comes in front, for one the person
    /// started.
    pub activation: Option<&'a str>,
    /// The folder it starts in, an absolute path: the person's home folder
    /// where they may not enter it.
    pub folder: &'a str,
}

/// Starts the program `runs` in `user`'s screen session. It starts as
/// [`start_screen`] starts the session's first program: acting for them and
/// the groups `groups`, joined to that login session. It is started itself,
/// with no `login` waiting for it: a first program's end signs the session
/// out, and one that waits for each terminal would stay until then. Returns
/// the number of its process, a child of authd's, which the session's end
/// hangs up with the rest.
pub fn start_in_screen(
    names: u32,
    user: &User,
    groups: &[u32],
    runs: &InScreen<'_>,
) -> Result<u64, String> {
    let InScreen { number, null, domain, divides, command, whom, activation, folder } = *runs;
    let (path, arguments) = command.split_first().ok_or("there is no command to start")?;
    // It is run by its file name, as a shell runs a command.
    let name = path.rsplit('/').next().unwrap_or(path);
    let args = [&[name], arguments].concat();
    let args: Vec<&[u8]> = args.iter().map(|argument| argument.as_bytes()).collect();
    let mut env = screen_environment(user, number);
    env.extend(of_start(path, whom, activation));
    let command = (*path, &*args, Some(folder));
    in_screen(names, user, groups, (number, env), (domain, divides), command, &standard(null))
}

/// What the program at `path` finds in its environment of being started for
/// `whom`: that a client did, or `activation`, the token of the person's
/// start. A terminal gets none, and so nothing that runs as the
/// administrator in one: its window is always one of its own process, which
/// comes in front by that, and every command typed in it would find the
/// token.
fn of_start(path: &str, whom: StartedFor, activation: Option<&str>) -> Option<String> {
    match whom {
        StartedFor::Client => Some(STARTED_FOR_CLIENT.to_owned()),
        StartedFor::Person if path != TERMINAL => activation.map(in_front),
        StartedFor::Person | StartedFor::Administrator => None,
    }
}

/// The setting that hands a program the activation token `token`.
fn in_front(token: &str) -> String {
    format!("{ACTIVATION_TOKEN}={token}")
}

/// `null` as a program's 0, 1 and 2.
fn standard(null: BorrowedFd<'_>) -> [(BorrowedFd<'_>, u32); 3] {
    [(null, 0), (null, 1), (null, 2)]
}

/// The descriptor on which `login --run` says why its command does not
/// start. It closes as the command starts, with nothing said.
pub const RUN_SAYS: u32 = 3;

/// How a command of the person's own runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ran<'a> {
    /// In the system's terminal.
    pub terminal: bool,
    /// As the administrator, which is always in the terminal: elevate says
    /// its answer where it was typed.
    pub administrator: bool,
    /// The token by which its window comes in front. A command in the
    /// terminal is given none, as [`of_start`] gives none to a terminal.
    pub activation: Option<&'a str>,
}

/// The arguments of the `login --run` that starts `command` (launchers(5)):
/// in the system's terminal, or as the administrator in it, where asked.
fn run_arguments<'a>(command: &'a Command, how: Ran<'_>) -> Vec<&'a [u8]> {
    let mut args: Vec<&[u8]> = vec![b"login", b"--run", command.folder.as_bytes()];
    args.extend(how.terminal.then_some(&b"--terminal"[..]));
    args.extend(how.administrator.then_some(&b"--administrator"[..]));
    args.push(b"--");
    args.extend(command.words.iter().map(String::as_bytes));
    args
}

/// Starts `command`, one of `user`'s own (launchers(5)), in their screen
/// session `number`, as [`start_in_screen`] starts a program of the
/// system's. Which file its name means and whether its folder can be
/// entered are the person's to find out, and not root's, so `login --run`
/// does both as them and becomes the program: the number returned is the
/// program's process. It says on `says` why it cannot.
#[expect(clippy::too_many_arguments, reason = "what start_in_screen takes, and the command")]
pub fn run_in_screen(
    names: u32,
    user: &User,
    groups: &[u32],
    number: u64,
    null: BorrowedFd<'_>,
    domain: Option<u32>,
    (command, how): (&Command, Ran<'_>),
    says: BorrowedFd<'_>,
) -> Result<u64, String> {
    let args = run_arguments(command, how);
    let [input, output, error] = standard(null);
    let descriptors = [input, output, error, (says, RUN_SAYS)];
    // `login --run` enters the command's folder itself.
    let mut env = screen_environment(user, number);
    env.extend(how.activation.filter(|_| !how.terminal).map(in_front));
    let place = (number, env);
    let command = (FIRST_PROGRAM, &*args, None);
    in_screen(names, user, groups, place, (domain, true), command, &descriptors)
}

/// Starts `command`, a path of the system's, the program's arguments, its
/// name first, and the folder that it enters as the person if one is named,
/// with `descriptors` and the environment `env`, in `user`'s screen session
/// `number`.
fn in_screen(
    names: u32,
    user: &User,
    groups: &[u32],
    (number, env): (u64, Vec<String>),
    (domain, divides): (Option<u32>, bool),
    (path, args, folder): (&str, &[&[u8]], Option<&str>),
    descriptors: &[(BorrowedFd<'_>, u32)],
) -> Result<u64, String> {
    let program = Program {
        what: "the program",
        path,
        args,
        folder: b"/",
        env,
        descriptors,
        network: true,
        jit: true,
        shares: None,
        domain,
        divides,
        login: Login::Join(number),
    };
    let folder = folder.map(str::to_owned);
    launch_then(names, user, groups, &program, |_| Ok(Late { folder, ..Late::default() }))
}

/// The runner of apps, bundle(1), which authd starts as the person for
/// each run of an app in its sandbox (ADR 1098).
pub const RUNNER: &str = "/system/commands/bundle";

/// The word after `bundle` that has it run an app authd started it for.
pub const RUNNER_WORD: &str = "run-started";

/// The runner's descriptor of its link to the program that asked for the
/// app; closed when none did, as when a desktop starts one.
pub const RUNNER_LINK: u32 = 3;

/// The runner's descriptor of the connection to bundled that authd opened
/// for this run, which is how bundled knows the run for one of the
/// system's.
pub const RUNNER_PROOF: u32 = 4;

/// Where the runner's view holds the folder of its person's apps' own
/// `/tmp`s, which no other program of theirs reaches ([`apps_tmp`]).
pub const APPS_TMP_AT: &str = "app-tmp";

/// Where people's apps' own `/tmp`s are: a folder of root's, mode 0700,
/// with one for each person, named by their number.
pub const APPS_TMP: &str = "/system/live/bundled/tmp";

/// The folder of the apps' own `/tmp`s of the account `uid`, whose group
/// is `gid`: theirs, mode 0700, made if it is not there, in [`APPS_TMP`],
/// which only root enters.
pub fn apps_tmp(uid: u32, gid: u32) -> io::Result<String> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(APPS_TMP)?;
    fs::set_permissions(APPS_TMP, fs::Permissions::from_mode(0o700))?;
    let path = format!("{APPS_TMP}/{uid}");
    match fs::DirBuilder::new().mode(0o700).create(&path) {
        Err(err) if err.kind() != io::ErrorKind::AlreadyExists => return Err(err),
        _ => {}
    }
    std::os::unix::fs::chown(&path, Some(uid), Some(gid))?;
    Ok(path)
}

/// The word that tells a runner it runs a command that finds the app's
/// data, and not the app.
pub const RUNNER_LENDS: &str = "lend-data";

/// The word that tells a runner its connection to the window server is
/// authd's to make.
pub const RUNNER_ASKS: &str = "desktop-from-authd";

/// Where an app shows its windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shows {
    /// On the desktop of this screen session, whose window server the
    /// runner reaches through authd alone.
    Screen(u64),
    /// On the desktop that listens at this path, which its person started
    /// at a console.
    At(String),
    /// Nowhere, as it was asked for with no desktop.
    Nowhere,
    /// Nowhere, though a desktop was named: why, for the person.
    Refused(String),
}

/// What authd starts an app's runner with.
pub struct Runner<'a> {
    /// The app's full ID.
    pub id: &'a str,
    /// Whether it runs a command that finds the app's data, and not the
    /// app.
    pub lends: bool,
    /// The app's 0, 1 and 2.
    pub descriptors: [BorrowedFd<'a>; 3],
    /// Its [`RUNNER_LINK`].
    pub link: Option<BorrowedFd<'a>>,
    /// Its [`RUNNER_PROOF`].
    pub proof: BorrowedFd<'a>,
    /// Where the app shows its windows, and how it opens.
    pub shows: Shows,
    pub opens: Opens,
    /// The token by which its window comes in front, for an app that a
    /// desktop starts.
    pub activation: Option<&'a str>,
    /// The launcher whose program runs, for an app nobody waits for.
    pub launched: Option<&'a Launched>,
    /// The program that asked, beside which the runner starts.
    pub beside: Option<u64>,
    /// The number of the login session it joins, 0 for none.
    pub login: u64,
    /// The slot of the domain it runs in.
    pub domain: Option<u32>,
}

/// Starts an app's runner as `user`, acting for them and the groups
/// `groups`, in a view authd builds, which holds the folder of their apps'
/// own `/tmp`s at [`APPS_TMP_AT`]: nothing the person's other programs do
/// changes what it runs or takes its libraries from. The runner of a command
/// has no use for that folder, and its view, which the command's is made
/// from, is without it. `note` notes the
/// number of its process before it runs. Returns that number, of a child of
/// authd's.
pub fn start_runner(
    names: u32,
    user: &User,
    groups: &[u32],
    runner: &Runner<'_>,
    note: impl FnOnce(u64) -> Result<(), String>,
) -> Result<u64, String> {
    let mut places = Vec::new();
    if !runner.lends {
        let tmp = apps_tmp(user.uid, user.gid)
            .map_err(|err| format!("cannot start the app: the folder of its /tmp: {err}"))?;
        places.push((tmp, APPS_TMP_AT));
    }
    let mut args: Vec<&[u8]> = vec![b"bundle", RUNNER_WORD.as_bytes()];
    let mut env = environment(user, "");
    env.retain(|setting| !setting.starts_with("TERM="));
    env.extend(runner.activation.map(in_front));
    let (asks, lends) = (format!("--{RUNNER_ASKS}"), format!("--{RUNNER_LENDS}"));
    if runner.lends {
        args.push(lends.as_bytes());
    }
    match &runner.shows {
        Shows::Screen(_) => args.push(asks.as_bytes()),
        Shows::At(display) => env.push(format!("WAYLAND_DISPLAY={display}")),
        Shows::Nowhere => {}
        Shows::Refused(why) => args.extend([b"--no-windows".as_slice(), why.as_bytes()]),
    }
    match runner.opens {
        Opens::InFront | Opens::InTerminal => {}
        Opens::Behind => args.push(b"--quiet"),
        Opens::Nothing => args.push(b"--windowless"),
    }
    if let Some(Launched { launcher, task }) = runner.launched {
        args.extend([b"--launcher".as_slice(), launcher.as_bytes()]);
        args.extend(task.iter().flat_map(|task| [b"--task".as_slice(), task.as_bytes()]));
    }
    args.push(runner.id.as_bytes());
    let [input, output, error] = runner.descriptors;
    let mut descriptors = vec![(input, 0), (output, 1), (error, 2), (runner.proof, RUNNER_PROOF)];
    descriptors.extend(runner.link.map(|link| (link, RUNNER_LINK)));
    let program = Program {
        what: "the app",
        path: RUNNER,
        args: &args,
        folder: b"/",
        env,
        descriptors: &descriptors,
        network: true,
        jit: true,
        shares: None,
        domain: runner.domain,
        divides: true,
        login: Login::Join(runner.login),
    };
    launch_then(names, user, groups, &program, |number| {
        note(number)?;
        Ok(Late { places, beside: runner.beside, ..Late::default() })
    })
}

/// The login session a program starts in (ADR 1121).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Login {
    /// A new one of this kind, whose first process the program is.
    New(LoginKind),
    /// The one with this number, which a process runs in now; 0 for none,
    /// as a service's program is in.
    Join(u64),
}

/// Puts `child`, which has not run, in the login session `login` asks
/// for, with the logins capability: the people domain authd holds in
/// SLOT_DOMAIN (ADR 1121), which the kernel takes as the right to set
/// login sessions. Nothing when authd holds no domain there: what it
/// starts is then in authd's own login session, none, as it runs in
/// authd's own domain, which authd's log says once. Returns the login
/// session's number, 0 for none.
pub fn give_login(child: u32, login: Login) -> Result<u64, Status> {
    let held = capability::info(&SYS, startup::SLOT_DOMAIN);
    if login == Login::Join(0) || !held.is_ok_and(|info| info.kind == ObjectKind::ResourceDomain) {
        return Ok(0);
    }
    let (own, logins) = (startup::SLOT_PROCESS, startup::SLOT_DOMAIN);
    match login {
        Login::New(kind) => process::new_login(&SYS, own, logins, child, kind).map(|r| r.number),
        Login::Join(number) => {
            process::join_login(&SYS, own, logins, child, number).map(|()| number)
        }
    }
}

/// Has `child`, which has not run, start beside process `asker`, in its
/// process group and session, at its terminal and with its limits (ADR
/// 1098), with the logins capability as [`give_login`]. Without one it
/// starts in authd's group, where a terminal's keys do not reach it.
fn start_beside(child: u32, asker: u64) -> Result<(), Status> {
    let held = capability::info(&SYS, startup::SLOT_DOMAIN);
    if !held.is_ok_and(|info| info.kind == ObjectKind::ResourceDomain) {
        return Ok(());
    }
    process::start_beside(&SYS, startup::SLOT_PROCESS, startup::SLOT_DOMAIN, child, asker)
}

/// Sends `signal` to every process of login session `number`, whoever runs
/// it, with the logins capability authd holds in SLOT_DOMAIN (ADR 1139):
/// how many it was sent to. authd ends a sign-in so whether or not its
/// processes are below it, as they are not after authd started again.
///
/// # Errors
///
/// The kernel's refusal: not_permitted when authd holds no people domain
/// there.
pub fn signal_login(number: u64, signal: u32) -> Result<u32, Status> {
    let (own, logins) = (startup::SLOT_PROCESS, startup::SLOT_DOMAIN);
    process::signal_login(&SYS, own, logins, number, signal).map(|r| r.count)
}

/// What [`launch_then`] adds to a program once its process is made: more
/// descriptors, each with the number it has in the program, more of its
/// environment, more folders of the root for its view, each with its name
/// there, the process it starts beside, and the folder it starts in rather
/// than its program's, if its person may enter that. A program with `serves`
/// has the view of that folder's server ([`served::build_view`]).
#[derive(Default)]
struct Late {
    descriptors: Vec<(OwnedFd, u32)>,
    env: Vec<String>,
    places: Vec<(String, &'static str)>,
    beside: Option<u64>,
    folder: Option<String>,
    serves: Option<served::Serves>,
}

/// A program to start as a person.
struct Program<'a> {
    /// What it is, for errors: "the session".
    what: &'static str,
    /// Its path, which is opened through the person's root.
    path: &'a str,
    /// Its arguments, its name first.
    args: &'a [&'a [u8]],
    /// The folder it starts in.
    folder: &'a [u8],
    /// Its environment.
    env: Vec<String>,
    /// Descriptors of authd's, each with the number it has in the
    /// program.
    descriptors: &'a [(BorrowedFd<'a>, u32)],
    /// Whether it gets the network, as a session does (ADR 0257).
    network: bool,
    /// Whether it gets the jit capability in SLOT_JIT, as a session does
    /// (ADR 0624), for `bundle run` and `linux run --allow-jit`.
    jit: bool,
    /// For an NFS worker, the shares whose folders alone its view holds.
    shares: Option<&'a [Share]>,
    /// The resource domain it runs in, a capability in this slot, rather
    /// than authd's own: the person's (ADR 0630), or a help screen's below
    /// it (ADR 0540).
    domain: Option<u32>,
    /// Whether it holds that domain in SLOT_DOMAIN with the rights
    /// [`DIVIDE`], as a session with a shell does, for `linux run` and
    /// containers; a worker that serves one thing does not.
    divides: bool,
    /// The login session it starts in (ADR 1121).
    login: Login,
}

/// Starts `program` as `user`, acting for them and the groups `groups`,
/// with the names capability in `names`, in a view of its own unless it
/// is root's. Returns the number of its process, a child of authd's.
fn launch(names: u32, user: &User, groups: &[u32], program: &Program) -> Result<u64, String> {
    launch_then(names, user, groups, program, |_| Ok(Late::default()))
}

/// Starts `program` as [`launch`] does, with what `late` adds once its
/// process is made and numbered, before its program runs: a screen
/// session's sockets are in a folder named by its keeper's number. Every
/// program but an NFS worker and a server of a folder gets its person's
/// runtime folder, and every one but these and an SMB worker their served
/// folders.
fn launch_then(
    names: u32,
    user: &User,
    groups: &[u32],
    program: &Program,
    late: impl FnOnce(u64) -> Result<Late, String>,
) -> Result<u64, String> {
    let what = program.what;
    let failed = |step: &'static str| {
        move |status: Status| format!("cannot start {what}: {step}: {}", sys::status_name(status.0))
    };
    let spares = Spares::new(9).map_err(|err| format!("cannot start {what}: no slots: {err}"))?;
    let [stamped, root, opened, child, view, given, scratch, network, second] =
        [0, 1, 2, 3, 4, 5, 6, 7, 8].map(|i| spares.slot(i));
    let others: Vec<u8> = groups.iter().flat_map(|g| g.to_le_bytes()).collect();
    names::stamp(&SYS, names, startup::SLOT_ROOT, stamped, user.uid, user.gid, &others)
        .map_err(failed("stamping its root"))?;
    let rights = capability::info(&SYS, stamped).map_err(failed("its root"))?.rights;
    // Without the bypass right, and without control, which would let
    // them mount, unmount and attach on any folder they may walk to, for
    // everyone: that is root's.
    let without = Rights(rights.bits() & !(Rights::BYPASS.bits() | Rights::CONTROL.bits()));
    capability::derive(&SYS, stamped, root, without, 0).map_err(failed("its root"))?;
    // The program is opened through the user's root, so that it is one
    // they may run.
    let path = program.path.trim_start_matches('/');
    directory::open(&SYS, root, path.as_bytes(), OpenFlags::NONE, Rights::READ, opened, 0)
        .map_err(failed("opening its program"))?;
    match program.domain {
        Some(domain) => resource_domain::create_process(&SYS, domain, SLOTS, child),
        None => process::create(&SYS, startup::SLOT_PROCESS, ObjectKind::Process, SLOTS, child),
    }
    .map_err(failed("making its process"))?;
    names::name_process(&SYS, names, child, user.uid, user.gid, &others)
        .map_err(failed("naming its process"))?;
    give_login(child, program.login).map_err(failed("giving it its login session"))?;
    // The child stays in the tree after its capability goes, for wait.
    let number = process::info(&SYS, child).map_err(failed("its number"))?.number;
    let late = late(number).map_err(|why| format!("cannot start {what}: {why}"))?;
    if let Some(asker) = late.beside {
        start_beside(child, asker).map_err(failed("putting it beside who asked"))?;
    }
    let mut env = program.env.clone();
    env.extend(late.env);
    if program.shares.is_none() && late.serves.is_none() {
        let run = runtime_folder(user)
            .map_err(|err| format!("cannot start {what}: its runtime folder: {err}"))?;
        env.push(format!("XDG_RUNTIME_DIR={run}"));
    }
    // A person's root is a view with their own /tmp; root's, the tree;
    // an NFS worker's, the shares; a server's, the few places it needs.
    let own_root = if let Some(shares) = program.shares {
        share_view::build((names, user, &others), [root, view, scratch], shares)
            .map_err(|why| format!("cannot start {what}: {why}"))?;
        capability::derive(&SYS, view, given, GIVEN, 0).map_err(failed("its view"))?;
        given
    } else if let Some(serves) = late.serves {
        served::build_view([root, stamped, view, scratch], serves, &user.home)
            .map_err(|why| format!("cannot start {what}: {why}"))?;
        capability::derive(&SYS, view, given, GIVEN, 0).map_err(failed("its view"))?;
        given
    } else if user.uid == 0 {
        root
    } else {
        let tmp = own_tmp(user).map_err(|err| format!("cannot start {what}: its /tmp: {err}"))?;
        build_view(root, stamped, view, scratch, &tmp, &late.places)
            .map_err(|why| format!("cannot start {what}: {why}"))?;
        // What other computers share is not this one's to share on.
        if program.login != Login::New(LoginKind::Share) {
            let acts = served::Acts::AsPerson { names, groups: &others };
            served::attach(user, view, acts, [scratch, second]);
        }
        capability::derive(&SYS, view, given, GIVEN, 0).map_err(failed("its view"))?;
        given
    };
    let base = [
        (own_root, startup::SLOT_ROOT),
        (startup::SLOT_RANDOM, startup::SLOT_RANDOM),
        (startup::SLOT_LOG, startup::SLOT_LOG),
    ];
    let descriptors = program
        .descriptors
        .iter()
        .map(|&(fd, number)| (fd, number))
        .chain(late.descriptors.iter().map(|(fd, number)| (fd.as_fd(), *number)))
        .map(|(fd, number)| (sysapi::kernel::slot_of(&fd), startup::SLOT_FD_BASE + number));
    for (from, to) in base.into_iter().chain(descriptors) {
        process::share(&SYS, child, from, to, Rights::ALL, 0)
            .map_err(failed("giving it its capabilities"))?;
    }
    // A session's terminal is its person's, as after login(1) and sshd(8) on
    // Linux. Without it they still have it as /devices/tty.
    if matches!(program.login, Login::New(_))
        && let Some(&(input, 0)) = program.descriptors.first()
        && let Err(err) = give_terminal(input, user)
    {
        eprintln!("authd: cannot give {} {what}'s terminal: {err}", user.name);
    }
    if program.network {
        give_network(child, network, user.uid == 0).map_err(failed("giving it the network"))?;
    }
    if program.jit {
        give_jit(child).map_err(failed("giving it the jit capability"))?;
    }
    if let Some(domain) = program.domain.filter(|_| program.divides) {
        process::share(&SYS, child, domain, startup::SLOT_DOMAIN, DIVIDE, 0)
            .map_err(failed("giving it its domain"))?;
    }
    let folder = late.folder.map(|folder| entered(own_root, [&folder, &user.home]));
    let folder = folder.as_deref().unwrap_or(program.folder);
    let block = exec_block_in(folder, program.path.as_bytes(), program.args, &env);
    process::exec(&SYS, child, opened, &block).map_err(failed("starting its program"))?;
    Ok(number)
}

/// Where a program starts whose root is in slot `root`: the first of
/// `folders` that its person may enter, or `/`. The root acts for them and
/// has no right to pass a folder's mode, so a folder closed to them is
/// passed over like one that is not there, and nothing says which it was.
fn entered(root: u32, folders: [&str; 2]) -> Vec<u8> {
    let entered = folders.into_iter().find_map(|folder| enter(root, folder));
    entered.unwrap_or_else(|| b"/".to_vec())
}

/// The absolute path of `folder`, with links followed, if it is a folder
/// that whom the root in slot `root` acts for may search, as chdir(2) asks.
/// It is not the kernel's `enter`, which would note the folder as authd's
/// own in /processes.
fn enter(root: u32, folder: &str) -> Option<Vec<u8>> {
    let path = match folder.trim_start_matches('/') {
        "" => ".",
        path => path,
    };
    let path = path.as_bytes();
    let mut status = [0; FileStatus::SIZE];
    directory::stat(&SYS, root, path, PathFlags::NONE, &mut status).ok()?;
    if status[FileStatus::OFFSET_KIND] != FileKind::Directory as u8 {
        return None;
    }
    directory::check_access(&SYS, root, path, PathFlags::NONE, directory::EXECUTE_OK).ok()?;
    let mut real = vec![0; directory::PATH_MAX as usize];
    let length = directory::real_path(&SYS, root, path, &mut real).ok()?.len as usize;
    real.truncate(length);
    Some(if real == b"." { b"/".to_vec() } else { [b"/", &real[..]].concat() })
}

/// Gives `child` the jit capability authd holds in SLOT_JIT, into its
/// own SLOT_JIT, with the control right and the copy and transfer rights
/// so that it lasts through `fork` and `exec` (ADR 0624). Nothing when
/// authd holds none: memory.jit is then given to no program.
pub fn give_jit(child: u32) -> Result<(), Status> {
    let held = capability::info(&SYS, startup::SLOT_JIT);
    if !held.is_ok_and(|info| info.kind == ObjectKind::Jit) {
        return Ok(());
    }
    let rights = Rights::CONTROL.union(Rights::COPY).union(Rights::TRANSFER);
    process::share(&SYS, child, startup::SLOT_JIT, startup::SLOT_JIT, rights, 0)
}

/// The first port everyone may listen on, as Linux's
/// `net.ipv4.ip_unprivileged_port_start`: below it, only root's session
/// and elevated commands listen (ADR 0257).
pub const FIRST_OPEN_PORT: u32 = 1024;

/// Every right but inbound: a program a person runs, even as root,
/// listens for this machine alone until the firewall allows it from
/// others (ADR 0334).
const ALL_BUT_INBOUND: Rights =
    match Rights::from_bits(Rights::ALL.bits() & !Rights::INBOUND.bits()) {
        Some(rights) => rights,
        None => Rights::ALL,
    };

/// Gives `child` the network, from authd's network capabilities in the
/// NETWORK_SLOTS slots from SLOT_NETWORK into its own from SLOT_NETWORK
/// (ADR 0257). With `everything`, for root's session and elevated
/// commands, each goes as authd holds it, setting up the interfaces
/// included. Otherwise the child connects out, to the machines on this
/// one's networks too (the local right, ADR 0337), and listens on the
/// ports from [`FIRST_OPEN_PORT`], but sets up nothing, as anyone may on
/// Linux.
/// Neither has the inbound right, which authd's has: what the child
/// listens on, other machines reach only as the firewall's rules allow
/// (ADR 0334). `scratch` is an empty slot to restrict through.
pub fn give_network(child: u32, scratch: u32, everything: bool) -> Result<(), Status> {
    // Kept through fork and exec, as Spark gives them (ADR 0184).
    let kept = Rights::COPY.union(Rights::TRANSFER);
    let end = startup::SLOT_NETWORK + startup::NETWORK_SLOTS;
    let mut to = startup::SLOT_NETWORK;
    for from in startup::SLOT_NETWORK..end {
        let Ok(info) = capability::info(&SYS, from) else { continue };
        if info.kind != ObjectKind::Network {
            continue;
        }
        if everything {
            process::share(&SYS, child, from, to, ALL_BUT_INBOUND, 0)?;
            to += 1;
            continue;
        }
        let ports = network::ports(&SYS, from)?;
        let past = ports.first.saturating_add(ports.count);
        for (right, lowest) in [(Rights::SEND, 0), (Rights::RECEIVE, FIRST_OPEN_PORT)] {
            let first = ports.first.max(lowest);
            if info.rights.bits() & right.bits() == 0 || first >= past || to >= end {
                continue;
            }
            // With the local right, if it is held, beside the send right.
            let local = Rights::LOCAL.bits() & info.rights.bits();
            let right = if right == Rights::SEND {
                Rights::from_bits(right.bits() | local).unwrap_or(right)
            } else {
                right
            };
            network::restrict(&SYS, from, scratch, first, past - first, right.union(kept))?;
            let shared = process::share(&SYS, child, scratch, to, Rights::ALL, 0);
            let _ = capability::delete(&SYS, scratch);
            shared?;
            to += 1;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alice() -> User {
        accounts::users("alice:x:1000:1000::/users/alice:/system/commands/nukesh\n")
            .entries()
            .next()
            .cloned()
            .unwrap()
    }

    #[test]
    fn what_a_person_is_given_of_the_tree_has_none_of_roots_rights() {
        assert!(!GIVEN.contains(Rights::BYPASS) && !GIVEN.contains(Rights::CONTROL));
        // Passed over a socket, and kept through fork and exec.
        assert!(GIVEN.contains(Rights::COPY) && GIVEN.contains(Rights::TRANSFER));
    }

    #[test]
    fn a_session_divides_its_persons_domain_but_cannot_change_it() {
        // The kernel lets the write right make domains and processes
        // below a domain, and keeps its limits and its stop for control.
        assert!(DIVIDE.contains(Rights::READ) && DIVIDE.contains(Rights::WRITE));
        assert!(!DIVIDE.contains(Rights::CONTROL));
        // Kept through fork and exec, as every capability of a session is.
        assert!(DIVIDE.contains(Rights::COPY) && DIVIDE.contains(Rights::TRANSFER));
    }

    #[test]
    fn a_program_the_person_starts_is_handed_the_token_of_that_and_a_terminal_none() {
        let token = "aB3".repeat(10) + "xy";
        let given = |path, whom| of_start(path, whom, Some(&token));
        let settings = "/system/commands/settings";
        assert_eq!(
            given(settings, StartedFor::Person),
            Some(format!("XDG_ACTIVATION_TOKEN={token}"))
        );
        assert_eq!(of_start(settings, StartedFor::Person, None), None);
        assert_eq!(given(TERMINAL, StartedFor::Person), None);
        assert_eq!(given(TERMINAL, StartedFor::Administrator), None);
        let of_a_client = Some("DUKUI_STARTED_FOR=client".to_owned());
        assert_eq!(given(settings, StartedFor::Client), of_a_client);
    }

    #[test]
    fn a_session_starts_with_a_login_environment() {
        let env = environment(&alice(), "linux");
        let path =
            "PATH=/system/commands:/applications/commands:/users/alice/applications/commands";
        let askpass = "SSH_ASKPASS=/system/commands/ssh-askpass-keyring";
        for set in [
            "HOME=/users/alice",
            "USER=alice",
            "LOGNAME=alice",
            "TERM=linux",
            path,
            askpass,
            "SSH_ASKPASS_REQUIRE=force",
            "SSH_AUTH_SOCK=/system/live/authd/ssh-agents/1000",
        ] {
            assert!(env.iter().any(|e| e == set), "{set}");
        }
        assert!(environment(&alice(), "x\ny").iter().any(|e| e == "TERM=dumb"));
        assert!(environment(&alice(), "").iter().any(|e| e == "TERM=dumb"));
    }

    #[test]
    fn a_session_at_a_console_is_told_the_console_s_number() {
        let at_console = At { term: "linux", console: Some(2) }.environment(&alice());
        assert!(at_console.iter().any(|e| e == "XDG_VTNR=2"), "{at_console:?}");
        assert!(at_console.iter().any(|e| e == "TERM=linux"));
        // A serial port's sign-in names no console, and its session is
        // told of none.
        let elsewhere = At { term: "vt100", console: None }.environment(&alice());
        assert_eq!(elsewhere, environment(&alice(), "vt100"));
        assert!(!elsewhere.iter().any(|e| e.starts_with("XDG_VTNR=")));
    }

    #[test]
    fn a_forwarded_agent_is_a_socket_in_the_persons_own_runtime_folder() {
        let taken = |setting: &str| forwarded_agent(&alice(), &[setting.to_owned()]).is_some();
        let folder = format!("SSH_AUTH_SOCK={RUN}/{}", alice().uid);
        assert!(taken(&format!("{folder}/ssh-agent.7")));
        for wrong in [
            format!("{folder}/"),
            format!("{folder}/../1001/ssh-agent.7"),
            format!("SSH_AUTH_SOCK={RUN}/{}/ssh-agent.7", alice().uid + 1),
            "SSH_AUTH_SOCK=/tmp/agent".to_owned(),
            "LANG=C.UTF-8".to_owned(),
        ] {
            assert!(!taken(&wrong), "{wrong}");
        }
    }

    #[test]
    fn a_web_terminal_takes_the_browsers_language_and_says_it_is_the_consoles() {
        let language = ["LANG=de_DE.UTF-8".to_string()];
        let env = web_terminal_environment(&alice(), "xterm-256color", &language);
        for set in [
            "TERM=xterm-256color",
            "LANG=de_DE.UTF-8",
            "COLORTERM=truecolor",
            "DUKOVO_CONSOLE=1",
            "HOME=/users/alice",
        ] {
            assert!(env.iter().any(|e| e == set), "{set}");
        }
        assert_eq!(env.iter().filter(|e| e.starts_with("LANG=")).count(), 1);
        // With no language of the browser's, the machine's.
        let plain = web_terminal_environment(&alice(), "xterm-256color", &[]);
        assert!(plain.iter().any(|e| e == "LANG=C.UTF-8"));
        // It is no SSH session: no client, connection or terminal of one.
        for ssh in ["SSH_CLIENT=", "SSH_CONNECTION=", "SSH_TTY="] {
            assert!(!plain.iter().any(|e| e.starts_with(ssh)), "{ssh}");
        }
    }

    #[test]
    fn an_ssh_session_says_where_it_came_from() {
        let connection = "192.0.2.7 51234 192.0.2.1 22";
        let language = ["LANG=de_DE.UTF-8".to_string(), "LC_TIME=en_GB.UTF-8".to_string()];
        let env =
            ssh_environment(&alice(), Some("xterm"), Some("/devices/pts/3"), connection, &language);
        for set in [
            "TERM=xterm",
            "LANG=de_DE.UTF-8",
            "LC_TIME=en_GB.UTF-8",
            "SSH_CLIENT=192.0.2.7 51234 22",
            "SSH_CONNECTION=192.0.2.7 51234 192.0.2.1 22",
            "SSH_TTY=/devices/pts/3",
            "HOME=/users/alice",
        ] {
            assert!(env.iter().any(|e| e == set), "{set}: {env:?}");
        }
        assert_eq!(env.iter().filter(|e| e.starts_with("LANG=")).count(), 1);
        // Without a terminal: no TERM or SSH_TTY, and the system's LANG.
        let env = ssh_environment(&alice(), None, None, connection, &[]);
        assert!(!env.iter().any(|e| e.starts_with("TERM=") || e.starts_with("SSH_TTY=")));
        assert!(env.iter().any(|e| e == "LANG=C.UTF-8"));
    }

    #[test]
    fn the_block_holds_the_arguments_then_the_environment() {
        let block = exec_block(b"/p", &[b"p", b"-s"], &["A=1".into()]);
        let words: Vec<u32> =
            block[..16].chunks(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();
        assert_eq!(words, [process::EXEC_VERSION, 2, 1, 2]);
        assert_eq!(&block[16..], b"p\0-s\0A=1\0/\0/p\0");
    }

    #[test]
    fn login_asks_for_a_new_password_before_the_shell_or_the_command() {
        let args = |first: First<'_>| first.args().concat();
        assert_eq!(args(First::default()), b"login--session");
        let changes = First { command: None, change_password: true };
        assert_eq!(changes.args(), [b"login".as_slice(), b"--session", b"--change-password"]);
        let both = First { command: Some(b"ls -l"), change_password: true };
        assert_eq!(
            both.args(),
            [b"login".as_slice(), b"--session", b"--change-password", b"--command", b"ls -l"]
        );
        assert_eq!(
            args(First { command: Some(b"ls"), change_password: false }),
            b"login--session--commandls"
        );
    }
}
