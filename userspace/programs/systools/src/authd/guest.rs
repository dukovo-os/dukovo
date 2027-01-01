// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The guest (ADR 1126): an account anyone signs in to at the sign-in
//! screen without a password, once root turns it on with `session guest
//! on`, and whose every trace authd erases at its sign-out.
//!
//! The account is `guest`, full name `Guest`, home `/users/guest`, marked
//! `guest yes` in the lifecycle file, and its password line is disabled,
//! so that a path that does not know of the guest refuses it as a
//! disabled account. It signs in nowhere but at the screen: [`refuses`]
//! turns away every other request that names it or comes from it, before
//! the request runs, and the web console, the shares, the managers and
//! bundled's install check ask [`Files::is_guest`] themselves.
//!
//! Each guest session has a number of its own from the guests' block
//! (`accounts::guest`): as the session ends, authd erases it as [`plan`]
//! lists. It stops the domains the session ran in, `people/guest` and
//! its screen session's, which ends every process in them and below them
//! at once, and waits until none is left; renames the home into
//! [`WIPING`], root's, on the same volume, from where a child, `authd
//! --erase`, deletes it with what the apps kept for the guest (ADR 1099),
//! which goes there the same way, and with the number's `/tmp` and runtime
//! folder, while authd goes on answering; removes the keyring, the sign-in
//! records, the notices, bundled's grants and the shared memory of the
//! number; then gives the account the next number of the block and a
//! fresh home. Until then the guest's sign-in is refused (SES-103), and
//! sessiond is told `guest-wiping`, then `guest-ready`.
//!
//! authd erases the guest each time it starts too, for what a crash
//! left: a guest session still running then is ended first, told to
//! sessiond as `ended N forced`, and never taken back.

use std::collections::VecDeque;
use std::fs;
use std::io::{self, BufReader};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use accounts::request::{self, Answer, Request};
use accounts::screens::{Ended, ScreenEvent};
use accounts::signins;
use accounts::{Group, Password, Table, User, guest};
use file_work::allow;
use radix_abi::process::LoginKind;
use radix_abi::resource_domain;

use super::{
    Authd, Files, Notices, Peer, ai_store, console, keyring, make_home, read_text, replace, screens,
};
use crate::args::{Arg, Args};
use crate::bundles::{self, grants, protocol};
use crate::signin::{self, Spares};
use crate::sys::{self, SYS};
use crate::util::Fail;
use crate::{proc, util};
use sysapi::deadline::Deadline;

/// The guest's home: `/users/guest`.
const HOME: &str = "/users/guest";

/// Where the guest's homes wait to be deleted: root's, mode 0700, in
/// `/users`, so that a rename moves a home there at once, on the same
/// volume, and no program of the guest's reaches it by its path.
const WIPING: &str = "/users/.wiping";

/// The number the last guest session had, so that turning the guest off
/// and on again goes on in turn.
const TURN: &str = "/system/state/authd/guest-number";

/// Where the POSIX shared memory objects are (ADR 0490), each a file of
/// its owner's.
const SHARED_MEMORY: &str = "/devices/shm";

/// The program that deletes what waits in [`WIPING`]: authd itself.
const ERASER: &str = "/system/commands/authd";

/// How long the erasing waits for the last session's processes to be
/// gone once its domains are stopped.
const EMPTY_WAIT: Duration = Duration::from_secs(5);

/// How often it looks meanwhile.
const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// How long bundled has to answer `forget-person`.
const BUNDLED_WAIT: Duration = Duration::from_secs(5);

/// Why the guest is refused a sign-in anywhere but the screen.
pub(super) const AT_THE_SCREEN_ALONE: &str =
    "the guest signs in at the sign-in screen alone, without a password";
/// Why no password of the guest's is checked or set.
pub(super) const NO_PASSWORD: &str = "the guest has no password, and none is set for it";
/// Why the guest elevates nothing.
pub(super) const NO_ELEVATE: &str = "the guest does nothing as an administrator";
/// Why the guest starts no help session.
pub(super) const NO_HELP: &str =
    "the guest starts no help sessions: they are for people's accounts";
/// Why the guest keeps nothing running.
pub(super) const NO_KEEP_RUNNING: &str =
    "everything of the guest's ends at its sign-out: it keeps nothing running";
/// Why the guest has no NFS worker.
pub(super) const NO_SHARES: &str = "the guest reaches no shares";
/// Why root's changes to the guest's account are refused.
pub(super) const KEPT_BY_AUTHD: &str = "the guest's account is authd's own: session guest on and \
                                        off make and remove it, and nothing else changes it";
/// Why the guest is in no group but its own.
pub(super) const NO_GROUPS: &str = "the guest is a member of no group but its own";
/// Why the guest manages no one.
pub(super) const NO_MANAGING: &str = "the guest manages no account";
/// Why the guest installs nothing for itself.
pub(super) const NO_INSTALLS: &str =
    "the guest installs no bundles of its own: they would outlast its session";

impl Files {
    /// The guest's account, when the guest is on: the account named
    /// `guest`, numbered from the guests' block, that the lifecycle file
    /// marks.
    pub(super) fn guest(&self) -> Option<&User> {
        self.user(guest::NAME).filter(|user| self.is_guest(user))
    }

    /// Whether `user` is the guest's account.
    pub(super) fn is_guest(&self, user: &User) -> bool {
        user.name == guest::NAME
            && guest::BLOCK.contains(&user.uid)
            && self.lifecycle.is_guest(user.uid)
    }
}

/// Why `request` from `peer` is refused for the guest, before it runs:
/// a request that signs the guest in anywhere but the screen, sets or
/// checks a password of its, changes its account or its groups, or that
/// the guest makes to elevate, start a help session or keep its programs
/// running. Each is refused only to a caller who may make it at all, so
/// that no one else learns which account is the guest's.
pub(super) fn refuses(request: &Request, files: &Files, peer: Peer) -> Option<&'static str> {
    let guest = files.guest()?;
    let named = |name: &str| name == guest.name;
    let own = peer.user == guest.uid;
    let root = peer.is_root();
    match request {
        Request::Session { name, .. }
        | Request::SshKey { name, .. }
        | Request::SshPassword { name, .. }
        | Request::SshSession { name, .. }
            if root && named(name) =>
        {
            Some(AT_THE_SCREEN_ALONE)
        }
        Request::Check { name, .. } | Request::KeyProof { name, .. }
            if (root || own || screens::is_sessiond(files, peer)) && named(name) =>
        {
            Some(NO_PASSWORD)
        }
        Request::Passwd { name, .. }
        | Request::SharePassword { name, .. }
        | Request::SecurityKeyAdd { name, .. }
            if (root || own) && named(name) =>
        {
            Some(NO_PASSWORD)
        }
        Request::KeyringUnlock { .. } if own => Some(NO_PASSWORD),
        Request::NfsWorker { uid } if root && *uid == guest.uid => Some(NO_SHARES),
        Request::Job { owner, .. } if root && named(owner) => Some(request::JOB_GUEST),
        Request::Elevate { .. } | Request::Unlock { .. } | Request::HelpAllowElevate { .. }
            if own =>
        {
            Some(NO_ELEVATE)
        }
        Request::HelpStart { .. } if own => Some(NO_HELP),
        Request::SetKeepRunning { .. } if own => Some(NO_KEEP_RUNNING),
        Request::Reset { name, .. }
        | Request::Disable { name }
        | Request::Enable { name }
        | Request::Remove { name }
        | Request::Rename { name, .. }
        | Request::Set { name, .. }
            if root && named(name) =>
        {
            Some(KEPT_BY_AUTHD)
        }
        Request::GroupAdd { members, .. } if root && members.iter().any(|m| named(m)) => {
            Some(NO_GROUPS)
        }
        Request::GroupMembers { change, .. } if root && puts_in(change, guest::NAME) => {
            Some(NO_GROUPS)
        }
        _ => None,
    }
}

/// [`refuses`], said in the audit log: the words of a refusal.
pub(super) fn refused(request: &Request, files: &Files, peer: Peer) -> Option<String> {
    let why = refuses(request, files, peer)?;
    audit!("refused {request:?} to process {} (user {}): {why}", peer.process, peer.user);
    Some(why.into())
}

/// Whether `change` puts `name` in a group.
fn puts_in(change: &accounts::group::Members, name: &str) -> bool {
    match change {
        accounts::group::Members::Set(members) => members.iter().any(|m| m == name),
        accounts::group::Members::Change { add, .. } => add.iter().any(|m| m == name),
    }
}

/// The groups besides its own that `user`'s sessions have: none for the
/// guest, whatever the group file says, as an edit by hand may name it.
pub(super) fn other_groups(files: &Files, user: &User) -> Vec<u32> {
    if files.is_guest(user) {
        return Vec::new();
    }
    accounts::other_groups(user, &files.groups, radix_abi::names::GROUPS_MAX as usize)
}

/// A step of erasing the guest's last session, in the order [`plan`]
/// gives them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// Tell sessiond `guest-wiping`: the guest cannot sign in until the
    /// steps are done.
    TellWiping,
    /// Stop the domains the session ran in, and kill what else of the
    /// last number authd may.
    StopDomains,
    /// Wait until no process of the last number is left, for at most
    /// [`EMPTY_WAIT`].
    WaitUntilEmpty,
    /// Tell sessiond that guest session N, which ran as authd started,
    /// ended forced.
    TellEnded(u64),
    /// Rename the home to this folder of [`WIPING`].
    MoveHome(String),
    /// Rename what the apps kept for the last number to this folder of
    /// [`WIPING`].
    MoveData(String),
    /// Start the child that deletes what waits in [`WIPING`], and the
    /// last number's `/tmp`, runtime folder, [`ai_store`] and
    /// [`allow::state`].
    Erase,
    /// Drop the keyring held in memory for the last number, and any
    /// file of it.
    ForgetKeyring,
    /// Remove this file of the last number's.
    RemoveFile(String),
    /// Have bundled forget its grants for the last number.
    ForgetGrants,
    /// Have notifyd forget the notifications of the last number.
    ForgetNotifications,
    /// Drop authd's notices for the guest.
    ForgetNotices,
    /// Remove the shared memory objects of the last number.
    RemoveSharedMemory,
    /// Give the account this number and a fresh home.
    Renumber(u32),
    /// Remove the account: the guest goes off.
    RemoveAccount,
    /// Tell sessiond `guest-ready`: the tiles are to be asked again.
    TellReady,
}

/// The steps that erase the guest's last session, numbered `old`, at
/// `time`, in seconds since 1970: nothing is removed before the domains
/// are stopped and emptied, the sessions in `leftovers`, which ran as
/// authd started, are told ended only then, the home and the apps' data
/// are moved before they are deleted, and the account takes `next` last,
/// or goes when there is none.
pub(super) fn plan(old: u32, next: Option<u32>, time: i64, leftovers: &[u64]) -> Vec<Step> {
    let mut steps = vec![Step::TellWiping, Step::StopDomains, Step::WaitUntilEmpty];
    steps.extend(leftovers.iter().map(|&number| Step::TellEnded(number)));
    steps.extend([
        Step::MoveHome(format!("{WIPING}/guest-{time}-{old}")),
        Step::MoveData(format!("{WIPING}/app-data-{time}-{old}")),
        Step::Erase,
        Step::ForgetKeyring,
        Step::RemoveFile(signins::of(old)),
        Step::RemoveFile(format!("{}/{old}", grants::FOLDER)),
        Step::RemoveFile(accounts::picture_of(old).to_string_lossy().into_owned()),
        Step::ForgetGrants,
        Step::ForgetNotifications,
        Step::ForgetNotices,
        Step::RemoveSharedMemory,
        next.map_or(Step::RemoveAccount, Step::Renumber),
        Step::TellReady,
    ]);
    steps
}

/// The erasing of the guest's last session under way.
pub(super) struct Wipe {
    /// The number the last session had.
    old: u32,
    /// The steps left.
    steps: VecDeque<Step>,
    /// The domains the session ran in, when authd holds them.
    domains: Vec<Spares>,
    /// Until when it waits for the session's processes to be gone.
    until: Option<Instant>,
    /// Why it stopped, when a step failed: the guest stays out until
    /// authd starts again, or root turns it off.
    failed: Option<String>,
}

impl Wipe {
    /// When to look again whether anything of the last session runs, or
    /// is still to be reaped by authd, which `reaped` says: `None` once
    /// nothing is, or the wait is over.
    fn wait(&mut self, reaped: bool, now: Instant) -> Option<Instant> {
        let left = left_running(self.old, &self.domains);
        if left == 0 && reaped {
            return None;
        }
        let until = *self.until.get_or_insert(now + EMPTY_WAIT);
        if now >= until {
            eprintln!(
                "authd: the last guest session, user {}, did not end in {} seconds: {left} of \
                 its processes and threads run on",
                self.old,
                EMPTY_WAIT.as_secs()
            );
            return None;
        }
        Some((now + LOOK_AGAIN).min(until))
    }
}

/// What authd keeps of the guest.
#[derive(Default)]
pub(super) struct Guest {
    /// The erasing under way, or the one that failed.
    wipe: Option<Wipe>,
    /// Whether the guest goes off once its session that runs has ended,
    /// as `session guest off --now` asked.
    off_after: bool,
    /// The eraser that runs, by its process number.
    eraser: Option<i32>,
    /// The numbers whose folders the next eraser deletes, when one is to
    /// start once the one that runs has ended.
    erase_next: Option<Vec<u32>>,
    /// The guest sessions ended as authd started, which sessiond is told
    /// of when it connects for the events.
    pub(super) ended_at_start: Vec<u64>,
}

/// How many processes of `old` run, and threads in `domains`.
fn left_running(old: u32, domains: &[Spares]) -> usize {
    let processes = proc::processes()
        .map_or(0, |all| all.iter().filter(|p| p.user == old && !p.zombie()).count());
    let threads: u32 = domains
        .iter()
        .filter_map(|domain| resource_domain::usage(&SYS, domain.slot(0)).ok())
        .map(|usage| usage.threads)
        .sum();
    processes + threads as usize
}

/// Stops `domains`, which ends every process in them and below them, and
/// kills each other process of `old` that authd may signal. After authd
/// started again it holds no domain of the guest's, and the kernel lets
/// it signal only the processes below it, which a session from before is
/// not: what runs on is said once the wait is over.
fn stop(domains: &[Spares], old: u32) {
    for domain in domains {
        if let Err(status) = resource_domain::stop(&SYS, domain.slot(0)) {
            eprintln!("authd: cannot stop a domain of the guest's: {}", sys::status_name(status.0));
        }
    }
    let Ok(processes) = proc::processes() else { return };
    for process in processes.iter().filter(|p| p.user == old && !p.zombie()) {
        if let Ok(pid) = libc::pid_t::try_from(process.number) {
            // One authd may not signal is counted as left by the wait.
            let _ = sysapi::process::kill(pid, libc::SIGKILL);
        }
    }
}

/// The guest's screen sessions in `processes` as authd starts: each
/// keeper, user `uid`'s, the first process of a screen login session of
/// its own number.
fn leftover_sessions(processes: &[proc::Process], uid: u32) -> Vec<u64> {
    processes
        .iter()
        .filter(|p| p.user == uid && !p.zombie())
        .filter(|p| p.login == p.number && p.login_kind == Some(LoginKind::Screen))
        .map(|p| p.number)
        .collect()
}

/// The numbers the lifecycle file marks the guest's that are not the
/// guest's account: left by a change that a crash cut short, or by an
/// edit by hand.
fn stale_marks(files: &Files) -> Vec<u32> {
    let guest = files.guest().map(|guest| guest.uid);
    files.lifecycle.guests().filter(|&number| Some(number) != guest).collect()
}

/// Renames `from`, the guest's home or what the apps kept for it, to `to`,
/// in [`WIPING`], which is made root's first: a folder not there is nothing
/// to move.
fn move_to_wiping(from: &str, to: &str) -> Result<(), String> {
    match fs::DirBuilder::new().mode(0o700).create(WIPING) {
        Err(err) if err.kind() != io::ErrorKind::AlreadyExists => {
            return Err(format!("cannot make {WIPING}: {}", util::strip_os_error(&err)));
        }
        _ => {}
    }
    // Made by authd, or by root by hand: anything else could hand the
    // home to someone.
    let staging = fs::symlink_metadata(WIPING).map_err(|e| format!("{WIPING}: {e}"))?;
    if !staging.is_dir() || staging.uid() != 0 || staging.mode() & 0o077 != 0 {
        return Err(format!("{WIPING} is not a folder of root's alone, mode 0700"));
    }
    match fs::rename(from, to) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other
            .map_err(|err| format!("cannot move {from} to {to}: {}", util::strip_os_error(&err))),
    }
}

/// Removes the file at `path`, if it is there.
fn remove_file(path: &str) {
    if let Err(err) = fs::remove_file(path)
        && err.kind() != io::ErrorKind::NotFound
    {
        eprintln!("authd: cannot remove {path}: {}", util::strip_os_error(&err));
    }
}

/// Removes each file of `folder` that `owner` owns: how many.
fn remove_owned(folder: &Path, owner: u32) -> usize {
    let Ok(entries) = fs::read_dir(folder) else { return 0 };
    let owned = entries.flatten().filter(|e| e.metadata().is_ok_and(|m| m.uid() == owner));
    owned.filter(|entry| fs::remove_file(entry.path()).is_ok()).count()
}

/// Drops authd's notices for the guest; the file is written only when
/// it had one.
fn forget_notices() {
    let notices = Notices::read();
    let kept = notices.without(guest::NAME);
    if kept != notices
        && let Err(why) = kept.write()
    {
        eprintln!("authd: {why}");
    }
}

/// Has bundled forget what it keeps for the account `uid`, which goes, from
/// a thread of its own, so that authd waits for no service.
pub(super) fn forget_grants(uid: u32) {
    let sent = std::thread::Builder::new().name("forget-grants".into()).spawn(move || {
        if let Err(why) = ask_bundled_to_forget(uid) {
            eprintln!("authd: bundled did not forget the grants of user {uid}: {why}");
        }
    });
    if let Err(err) = sent {
        eprintln!("authd: bundled was not asked to forget the grants of user {uid}: {err}");
    }
}

/// Has notifyd forget the notifications of `uid`, from a thread of its own,
/// so that authd waits for no service.
pub(super) fn forget_notifications(uid: u32) {
    let sent = std::thread::Builder::new().name("forget-notes".into()).spawn(move || {
        if let Err(Fail { message, .. }) = crate::notifyd::forget(uid) {
            eprintln!("authd: notifyd did not forget the notifications of user {uid}: {message}");
        }
    });
    if let Err(err) = sent {
        eprintln!("authd: notifyd was not asked to forget the notifications of user {uid}: {err}");
    }
}

/// Asks bundled `forget-person UID`, and reads its answer.
fn ask_bundled_to_forget(uid: u32) -> Result<(), String> {
    let (stream, _) = bundles::ask(&protocol::Request::ForgetPerson { uid }, None)?;
    let timed = Deadline::new(&stream, BUNDLED_WAIT).map_err(|e| e.to_string())?;
    match protocol::Answer::read(&mut BufReader::new(timed)) {
        Ok(Some(protocol::Answer::Ok(_))) => Ok(()),
        Ok(Some(protocol::Answer::Error(why))) => Err(why),
        Ok(_) => Err("bundled gave no answer".into()),
        Err(err) => Err(err.to_string()),
    }
}

/// The last number given to a guest session, if one was.
fn last_number() -> Option<u32> {
    read_text(TURN).ok()?.trim().parse().ok()
}

/// The guest's account with `number`.
fn account(number: u32) -> User {
    User {
        name: guest::NAME.into(),
        uid: number,
        gid: number,
        full_name: guest::FULL_NAME.into(),
        home: HOME.into(),
        shell: accounts::SHELL.into(),
    }
}

/// The number after `last` that no user or group of `users` and `groups`
/// holds and no removed account had.
fn next_number(
    users: &Table<User>,
    groups: &Table<Group>,
    last: Option<u32>,
) -> Result<u32, String> {
    let retired = read_text(accounts::RETIRED)
        .map_err(|err| format!("cannot read {}: {err}", accounts::RETIRED))?;
    let retired = accounts::retired(&retired);
    let taken = |number: u32| {
        users.entries().any(|u| u.uid == number)
            || groups.entries().any(|g| g.gid == number)
            || retired.contains(&number)
    };
    guest::next_number(last, taken).ok_or_else(|| {
        format!(
            "every number of the guests' block, {} to {}, is held by an account or a group",
            guest::FIRST,
            guest::LAST
        )
    })
}

/// Why the guest cannot be made: an account or a group has its name.
fn not_the_guest_words() -> String {
    format!(
        "there is an account or a group named {0} that is not the guest's: an administrator \
         renames or removes it first (SES-105)",
        guest::NAME
    )
}

/// Makes the guest's account with the next number in turn, and its home:
/// `files` as they are, with no account or group named `guest` (SES-105)
/// and no folder `/users/guest`.
fn turn_on(files: Files) -> Result<User, String> {
    let Files { mut users, mut groups, mut passwords, mut lifecycle, .. } = files;
    if users.entries().any(|u| u.name == guest::NAME)
        || groups.entries().any(|g| g.name == guest::NAME)
    {
        return Err(not_the_guest_words());
    }
    if fs::symlink_metadata(HOME).is_ok() {
        return Err(format!(
            "{HOME} is there already, a home kept from an account that was removed: an \
             administrator moves it away first"
        ));
    }
    let user = account(next_number(&users, &groups, last_number())?);
    replace(TURN, &format!("{}\n", user.uid), 0o600)?;
    // Marked first: a mark left on a number with no account is taken
    // away as authd starts, and an account never stands unmarked.
    lifecycle.set_guest(user.uid, true);
    lifecycle.write()?;
    passwords.retain_entries(|p| p.name != guest::NAME);
    let mut password = Password { name: guest::NAME.into(), hash: String::new() };
    password.set_disabled(true);
    passwords.push(password);
    for group in groups.entries_mut() {
        group.members.retain(|member| member != guest::NAME);
    }
    groups.push(Group { name: guest::NAME.into(), gid: user.gid, members: Vec::new() });
    users.push(user.clone());
    replace(accounts::PASSWORDS, &passwords.text(), 0o600)
        .and_then(|()| replace(accounts::GROUP, &groups.text(), 0o644))
        .and_then(|()| replace(accounts::PASSWD, &users.text(), 0o644))?;
    make_home(&user)?;
    Ok(user)
}

/// Gives the guest's account, `old`, the number `next`, and a fresh home
/// of it, its last home moved away already.
fn renumber(old: u32, next: u32) -> Result<(), String> {
    let mut files = Files::read()?;
    if files.guest().is_none_or(|guest| guest.uid != old) {
        return Err(format!("the guest's account is not user {old} any more"));
    }
    if fs::symlink_metadata(HOME).is_ok() {
        return Err(format!("{HOME} is there again before its fresh home is made"));
    }
    replace(TURN, &format!("{next}\n"), 0o600)?;
    // Both numbers marked while the files change, so that the account is
    // marked whatever happens between the writes.
    files.lifecycle.set_guest(next, true);
    files.lifecycle.write()?;
    for group in files.groups.entries_mut().filter(|g| g.name == guest::NAME) {
        group.gid = next;
    }
    let user = account(next);
    for entry in files.users.entries_mut().filter(|u| u.name == guest::NAME) {
        *entry = user.clone();
    }
    replace(accounts::GROUP, &files.groups.text(), 0o644)
        .and_then(|()| replace(accounts::PASSWD, &files.users.text(), 0o644))?;
    make_home(&user)?;
    files.lifecycle.set_guest(old, false);
    files.lifecycle.write()
}

/// Removes the guest's account, `old`: the guest goes off.
fn remove_account(old: u32) -> Result<(), String> {
    let Files { mut users, mut groups, mut passwords, mut lifecycle, .. } = Files::read()?;
    accounts::remove(&mut users, &mut groups, guest::NAME)?;
    passwords.retain_entries(|p| p.name != guest::NAME);
    replace(accounts::PASSWD, &users.text(), 0o644)
        .and_then(|()| replace(accounts::GROUP, &groups.text(), 0o644))
        .and_then(|()| replace(accounts::PASSWORDS, &passwords.text(), 0o600))?;
    if lifecycle.set_guest(old, false) {
        lifecycle.write()?;
    }
    Ok(())
}

/// Starts `authd --erase` with `numbers`: its process number.
fn start_eraser(numbers: &[u32]) -> io::Result<i32> {
    let child = Command::new(ERASER)
        .arg("--erase")
        .args(numbers.iter().map(u32::to_string))
        .stdin(Stdio::null())
        .spawn()?;
    i32::try_from(child.id()).map_err(io::Error::other)
}

/// What `authd --erase` deletes for `numbers`, with `waiting`, the
/// folders in [`WIPING`]: those, and each number's `/tmp` and runtime
/// folder, what it allowed AI clients, what the services of its files kept,
/// and what an app that started as the session ended may have been given a
/// folder for since. Only a number of the guests' block is taken, and
/// nothing of a number in `running`, whose processes run on (a session from
/// before authd started again is taken back, not ended): what they still
/// hold open they could change under the deleting, so it waits, in
/// [`WIPING`], for an authd start when none runs.
fn erased(numbers: &[u32], waiting: impl Iterator<Item = String>, running: &[u32]) -> Vec<String> {
    let runs = |path: &String| {
        let number = path.rsplit_once('-').and_then(|(_, number)| number.parse::<u32>().ok());
        number.is_some_and(|number| running.contains(&number))
    };
    let mut paths: Vec<String> = waiting.filter(|path| !runs(path)).collect();
    for number in numbers.iter().filter(|n| guest::BLOCK.contains(n) && !running.contains(n)) {
        paths.push(format!("{}/{number}", signin::TMP));
        paths.push(format!("{}/{number}", signin::APPS_TMP));
        paths.push(format!("{}/{number}", signin::RUN));
        paths.push(format!("{}/{number}", ai_store::FOLDER));
        paths.push(allow::state(*number));
        paths.push(format!("{}/{number}", accounts::APP_DATA));
    }
    paths
}

/// `authd --erase [NUMBER...]`: deletes what waits in [`WIPING`], and
/// the `/tmp`, runtime folder, [`ai_store`] and [`allow::state`] of each
/// guest's NUMBER, as authd's child, so that authd itself never waits for it.
pub(super) fn erase(args: &mut Args) -> Result<i32, Fail> {
    let mut numbers = Vec::new();
    while let Some(arg) = args.next()? {
        let number = match &arg {
            Arg::Operand(word) => word.to_str().and_then(|word| word.parse::<u32>().ok()),
            _ => None,
        };
        numbers.push(number.ok_or_else(|| args.unknown(&arg))?);
    }
    let waiting = fs::read_dir(WIPING).into_iter().flatten().flatten();
    let waiting = waiting.map(|entry| entry.path().to_string_lossy().into_owned());
    let running: Vec<u32> = proc::processes()
        .unwrap_or_default()
        .iter()
        .filter(|process| !process.zombie() && guest::BLOCK.contains(&process.user))
        .map(|process| process.user)
        .collect();
    let mut failed = false;
    for path in erased(&numbers, waiting, &running) {
        if let Err(err) = fs::remove_dir_all(&path)
            && err.kind() != io::ErrorKind::NotFound
        {
            eprintln!("authd: cannot delete {path}: {}", util::strip_os_error(&err));
            failed = true;
        }
    }
    Ok(i32::from(failed))
}

impl Authd {
    /// `guest on` or `guest off`: root's. Off with `now` ends the guest
    /// session that runs first.
    pub(super) fn guest_request(
        &mut self,
        files: Files,
        on: bool,
        now: bool,
        peer: Peer,
    ) -> Answer {
        if !peer.is_root() {
            let why = "only an administrator, inside elevate, turns the guest on or off";
            return Answer::Refused(why.into());
        }
        if on {
            return self.guest_on(files, peer);
        }
        self.guest_off(&files, now, peer)
    }

    /// Turns the guest on.
    fn guest_on(&mut self, files: Files, peer: Peer) -> Answer {
        if files.guest().is_some() {
            return Answer::Done("the guest is on already".into());
        }
        match turn_on(files) {
            Ok(user) => {
                audit!(
                    "turned the guest on, as user {}, for process {} (user {})",
                    user.uid,
                    peer.process,
                    peer.user
                );
                self.tell_screen_events(&ScreenEvent::GuestReady);
                Answer::Done(format!(
                    "the guest is on: anyone signs in as Guest at the sign-in screen, as user {}",
                    user.uid
                ))
            }
            Err(why) => Answer::Refused(why),
        }
    }

    /// Turns the guest off, once its last session is erased.
    fn guest_off(&mut self, files: &Files, now: bool, peer: Peer) -> Answer {
        let Some(guest) = files.guest().cloned() else {
            return Answer::Done("the guest is off already".into());
        };
        if self.guest.wipe.as_ref().is_some_and(|wipe| wipe.failed.is_none()) {
            let why = "the guest's last session is being erased: turn it off once that is done, \
                       in a few seconds (SES-103)";
            return Answer::Refused(why.into());
        }
        audit!("turning the guest off, for process {} (user {})", peer.process, peer.user);
        let Some(number) = self.screens.of(guest.uid).map(|screen| screen.number) else {
            self.guest.off_after = true;
            self.start_wipe(guest.uid, Vec::new(), &[]);
            return Answer::Done("the guest goes off once its last session is erased".into());
        };
        if !now {
            return Answer::Refused(format!(
                "guest session {number} runs: it ends first, or session guest off --now ends it"
            ));
        }
        self.guest.off_after = true;
        self.end_screen_session(files, number, true, peer);
        Answer::Done(format!(
            "ended guest session {number}; the guest goes off once the session is erased"
        ))
    }

    /// Why the guest may not sign in at the screen now: its last session
    /// is being erased (SES-103), or erasing it failed.
    pub(super) fn guest_held_back(&self) -> Option<String> {
        let wipe = self.guest.wipe.as_ref()?;
        Some(match &wipe.failed {
            Some(why) => format!("the guest's last session could not be erased: {why}"),
            None => "Guest: getting ready: the last guest session is being erased, which takes \
                     a few seconds (SES-103)"
                .into(),
        })
    }

    /// Starts erasing the guest's last session, numbered `old`, which ran
    /// in `domains`; `leftovers` are its sessions that ran as authd
    /// started.
    pub(super) fn start_wipe(&mut self, old: u32, domains: Vec<Spares>, leftovers: &[u64]) {
        let off = std::mem::take(&mut self.guest.off_after);
        let next = match Files::read() {
            Ok(_) if off => Ok(None),
            Ok(files) => next_number(&files.users, &files.groups, Some(old)).map(Some),
            Err(why) => Err(why),
        };
        let (steps, failed) = match next {
            Ok(next) => (plan(old, next, console::unix_now(), leftovers), None),
            Err(why) => {
                eprintln!("authd: the guest's last session, user {old}, is not erased: {why}");
                (Vec::new(), Some(why))
            }
        };
        audit!(
            "erasing the guest's last session, user {old}{}",
            if off { "; then off" } else { "" }
        );
        self.guest.wipe = Some(Wipe { old, steps: steps.into(), domains, until: None, failed });
    }

    /// Takes the erasing's steps that are due: when to come back to it,
    /// if it waits.
    pub(super) fn keep_guest(&mut self, now: Instant) -> Option<Instant> {
        loop {
            let wipe = self.guest.wipe.as_mut()?;
            if wipe.failed.is_some() {
                return None;
            }
            let Some(step) = wipe.steps.pop_front() else {
                audit!("erased the guest's last session, user {}", wipe.old);
                self.guest.wipe = None;
                return None;
            };
            match self.guest_step(&step, now) {
                Ok(None) => {}
                Ok(Some(at)) => {
                    self.guest.wipe.as_mut()?.steps.push_front(step);
                    return Some(at);
                }
                Err(why) => {
                    eprintln!("authd: the guest's last session is not erased: {why}");
                    self.guest.wipe.as_mut()?.failed = Some(why);
                    return None;
                }
            }
        }
    }

    /// Takes `step`: when to take it again, if it waits.
    fn guest_step(&mut self, step: &Step, now: Instant) -> Result<Option<Instant>, String> {
        let Some(old) = self.guest.wipe.as_ref().map(|wipe| wipe.old) else { return Ok(None) };
        // A session's end records `out` in its person's sign-in records as
        // authd reaps it, which is to come before they are removed.
        let reaped = !self.sessions.values().any(|session| session.number == old);
        let Some(wipe) = self.guest.wipe.as_mut() else { return Ok(None) };
        match step {
            Step::StopDomains => stop(&wipe.domains, old),
            Step::WaitUntilEmpty => return Ok(wipe.wait(reaped, now)),
            // Unheard while sessiond is away, which asks for the tiles as it
            // comes back.
            Step::TellWiping => {
                self.tell_screen_events(&ScreenEvent::GuestWiping);
            }
            Step::TellReady => {
                self.tell_screen_events(&ScreenEvent::GuestReady);
            }
            Step::TellEnded(number) => {
                let ended = ScreenEvent::Ended { number: *number, how: Ended::Forced };
                if !self.tell_screen_events(&ended) {
                    self.guest.ended_at_start.push(*number);
                }
            }
            Step::MoveHome(to) => move_to_wiping(HOME, to)?,
            Step::MoveData(to) => move_to_wiping(&format!("{}/{old}", accounts::APP_DATA), to)?,
            Step::Erase => self.erase_in_background(Some(old)),
            Step::ForgetKeyring => {
                self.keyrings.remove(&old);
                remove_file(&keyring::path(old));
            }
            Step::RemoveFile(path) => remove_file(path),
            Step::ForgetGrants => forget_grants(old),
            Step::ForgetNotifications => forget_notifications(old),
            Step::ForgetNotices => forget_notices(),
            Step::RemoveSharedMemory => {
                let removed = remove_owned(Path::new(SHARED_MEMORY), old);
                eprintln!("authd: removed {removed} shared memory objects of user {old}");
            }
            Step::Renumber(next) => renumber(old, *next)?,
            Step::RemoveAccount => remove_account(old)?,
        }
        Ok(None)
    }

    /// Has the eraser delete what waits in [`WIPING`], and `number`'s
    /// `/tmp` and runtime folder: now, or once the one that runs has
    /// ended, as two would delete the same.
    fn erase_in_background(&mut self, number: Option<u32>) {
        if self.guest.eraser.is_some() {
            self.guest.erase_next.get_or_insert_with(Vec::new).extend(number);
            return;
        }
        let numbers: Vec<u32> = number.into_iter().collect();
        match start_eraser(&numbers) {
            Ok(process) => self.guest.eraser = Some(process),
            Err(err) => eprintln!("authd: cannot start {ERASER} --erase: {err}"),
        }
    }

    /// Takes in the end of `process`, which ended `ended`: the eraser,
    /// after which the next starts, if one is to. Whether it was it.
    pub(super) fn eraser_ended(&mut self, process: i32, ended: std::process::ExitStatus) -> bool {
        if self.guest.eraser != Some(process) {
            return false;
        }
        self.guest.eraser = None;
        if !ended.success() {
            eprintln!("authd: the eraser, process {process}, left something: {WIPING} keeps it");
        }
        if let Some(numbers) = self.guest.erase_next.take() {
            match start_eraser(&numbers) {
                Ok(process) => self.guest.eraser = Some(process),
                Err(err) => eprintln!("authd: cannot start {ERASER} --erase: {err}"),
            }
        }
        true
    }

    /// As authd starts: deletes what a crash left waiting in [`WIPING`],
    /// takes away a guest mark left on a number that is not the guest's,
    /// and, when the guest is on, ends a guest session that runs and
    /// erases the guest.
    pub(super) fn guest_at_start(&mut self) {
        if fs::read_dir(WIPING).is_ok_and(|mut entries| entries.next().is_some()) {
            self.erase_in_background(None);
        }
        let Ok(mut files) = Files::read() else { return };
        let guest = files.guest().map(|guest| guest.uid);
        let stale = stale_marks(&files);
        for &number in &stale {
            files.lifecycle.set_guest(number, false);
        }
        if !stale.is_empty()
            && let Err(why) = files.lifecycle.write()
        {
            eprintln!("authd: {why}");
        }
        let Some(uid) = guest else { return };
        let leftovers = leftover_sessions(&proc::processes().unwrap_or_default(), uid);
        for number in &leftovers {
            audit!("guest session {number} ran as authd started: it is ended and erased");
        }
        self.start_wipe(uid, Vec::new(), &leftovers);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use accounts::group::Members;
    use accounts::lifecycle::LifecycleChange;
    use accounts::request::{InstallCheck, Kind as AccountKind, Mode};

    use super::super::managed::Managed;
    use super::super::{managing, needs_owner};

    const GUEST: u32 = 59_001;

    /// alice, an administrator, bob, sessiond's account, and the guest,
    /// user 59001.
    pub(in crate::authd) fn with_guest() -> Files {
        Files {
            users: accounts::users(
                "root:x:0:0::/:/bin/sh\nalice:x:1000:1000::/users/alice:/bin/sh\n\
                 bob:x:1001:1001::/users/bob:/bin/sh\n\
                 guest:x:59001:59001:Guest:/users/guest:/system/commands/nukesh\n\
                 session:x:120:120::/system/state/sessiond:/system/commands/false\n",
            ),
            groups: accounts::groups(
                "admins:x:10:alice\nalice:x:1000:\nbob:x:1001:\nguest:x:59001:\n",
            ),
            passwords: accounts::passwords("alice:$argon2id$v=19$x\nbob:\nguest:!:\n"),
            sharing: accounts::passwords(""),
            lifecycle: super::super::Lifecycle::parse("59001 guest yes\n"),
        }
    }

    fn peer(user: u32) -> Peer {
        Peer { process: 9, user, login: 0 }
    }

    const ROOT: u32 = 0;
    const BOB: u32 = 1001;
    const SESSIOND: u32 = 120;

    #[test]
    fn the_guest_is_the_marked_account_named_guest_from_its_block() {
        let files = with_guest();
        assert_eq!(files.guest().map(|g| g.uid), Some(GUEST));
        let bob = files.user("bob").unwrap();
        assert!(!files.is_guest(bob));
        // Unmarked, or marked on another number: an account as any other.
        let mut unmarked = with_guest();
        unmarked.lifecycle = super::super::Lifecycle::parse("59002 guest yes\n");
        assert!(unmarked.guest().is_none());
        // A mark on a number outside the block makes no guest.
        let mut outside = with_guest();
        outside.users = accounts::users("guest:x:1002:1002::/users/guest:/bin/sh\n");
        outside.lifecycle = super::super::Lifecycle::parse("1002 guest yes\n");
        assert!(outside.guest().is_none());
        assert_eq!(HOME, format!("{}/{}", accounts::USERS, guest::NAME));
    }

    #[test]
    fn the_guest_signs_in_nowhere_but_the_screen() {
        let files = with_guest();
        let requests = [
            Request::Session {
                name: "guest".into(),
                password: Vec::new(),
                term: "linux".into(),
                command: None,
                console: None,
            },
            Request::SshKey { name: "guest".into(), key: vec![1] },
            Request::SshPassword {
                connection: "192.0.2.7 51234 192.0.2.1 22".into(),
                name: "guest".into(),
                password: b"x".to_vec(),
            },
        ];
        for request in &requests {
            assert_eq!(refuses(request, &files, peer(ROOT)), Some(AT_THE_SCREEN_ALONE));
            // Anyone else is refused as before, by the request itself.
            assert_eq!(refuses(request, &files, peer(BOB)), None);
        }
        let bob = Request::SshKey { name: "bob".into(), key: vec![1] };
        assert_eq!(refuses(&bob, &files, peer(ROOT)), None);
    }

    #[test]
    fn no_password_of_the_guests_is_checked_or_set() {
        let files = with_guest();
        let check = Request::Check { name: "guest".into(), password: Vec::new() };
        for asker in [ROOT, GUEST, SESSIOND] {
            assert_eq!(refuses(&check, &files, peer(asker)), Some(NO_PASSWORD), "{asker}");
        }
        assert_eq!(refuses(&check, &files, peer(BOB)), None);
        let passwd =
            Request::Passwd { name: "guest".into(), current: Vec::new(), new: b"n".to_vec() };
        let share = Request::SharePassword {
            name: "guest".into(),
            current: Vec::new(),
            new: Some(b"n".to_vec()),
        };
        for request in [&passwd, &share] {
            assert_eq!(refuses(request, &files, peer(GUEST)), Some(NO_PASSWORD));
            assert_eq!(refuses(request, &files, peer(ROOT)), Some(NO_PASSWORD));
            assert_eq!(refuses(request, &files, peer(BOB)), None);
        }
        let unlock = Request::KeyringUnlock { password: Vec::new() };
        assert_eq!(refuses(&unlock, &files, peer(GUEST)), Some(NO_PASSWORD));
        assert_eq!(refuses(&unlock, &files, peer(BOB)), None);
    }

    #[test]
    fn the_guest_reaches_no_shares_and_runs_no_jobs() {
        let files = with_guest();
        let worker = Request::NfsWorker { uid: GUEST };
        assert_eq!(refuses(&worker, &files, peer(ROOT)), Some(NO_SHARES));
        assert_eq!(refuses(&Request::NfsWorker { uid: BOB }, &files, peer(ROOT)), None);
        let job = Request::Job {
            owner: "guest".into(),
            label: "crontab guest".into(),
            folder: HOME.into(),
            command: "true".into(),
            environment: Vec::new(),
        };
        assert_eq!(refuses(&job, &files, peer(ROOT)), Some(request::JOB_GUEST));
        assert_eq!(refuses(&job, &files, peer(BOB)), None);
    }

    #[test]
    fn the_guest_elevates_nothing_and_keeps_nothing_running() {
        let files = with_guest();
        let elevate = Request::Elevate {
            mode: Mode::Command,
            password: None,
            ask: false,
            term: "linux".into(),
            directory: HOME.into(),
            display: Vec::new(),
            language: Vec::new(),
            command: vec![b"true".to_vec()],
        };
        let unlock = Request::Unlock { password: None, ask: false };
        let allow = Request::HelpAllowElevate { password: Vec::new() };
        for request in [&elevate, &unlock, &allow] {
            assert_eq!(refuses(request, &files, peer(GUEST)), Some(NO_ELEVATE));
            assert_eq!(refuses(request, &files, peer(BOB)), None);
        }
        let help = Request::HelpStart {
            minutes: 30,
            key: None,
            open_ssh: false,
            term: "linux".into(),
            password: Vec::new(),
        };
        assert_eq!(refuses(&help, &files, peer(GUEST)), Some(NO_HELP));
        assert_eq!(refuses(&help, &files, peer(BOB)), None);
        let keep = Request::SetKeepRunning { chosen: Some(true) };
        assert_eq!(refuses(&keep, &files, peer(GUEST)), Some(NO_KEEP_RUNNING));
        assert_eq!(refuses(&keep, &files, peer(BOB)), None);
    }

    #[test]
    fn root_changes_nothing_of_the_guests_account() {
        let files = with_guest();
        let requests = [
            Request::Reset { name: "guest".into(), password: b"x".to_vec() },
            Request::Disable { name: "guest".into() },
            Request::Enable { name: "guest".into() },
            Request::Remove { name: "guest".into() },
            Request::Rename { name: "guest".into(), new: "visitor".into() },
            Request::Set {
                name: "guest".into(),
                full_name: None,
                admin: Some(true),
                without_password: None,
                console: None,
                jobs_signed_out: None,
                managers: None,
                lifecycle: LifecycleChange::default(),
            },
        ];
        for request in &requests {
            assert_eq!(refuses(request, &files, peer(ROOT)), Some(KEPT_BY_AUTHD), "{request:?}");
            assert_eq!(refuses(request, &files, peer(BOB)), None);
        }
        let bob = Request::Disable { name: "bob".into() };
        assert_eq!(refuses(&bob, &files, peer(ROOT)), None);
    }

    #[test]
    fn the_guest_is_in_no_group_but_its_own() {
        let files = with_guest();
        let add = Request::GroupAdd {
            name: "family".into(),
            members: vec!["bob".into(), "guest".into()],
        };
        assert_eq!(refuses(&add, &files, peer(ROOT)), Some(NO_GROUPS));
        let change = |add: &[&str]| Request::GroupMembers {
            name: "family".into(),
            change: Members::Change {
                add: add.iter().map(ToString::to_string).collect(),
                remove: vec!["guest".into()],
            },
        };
        assert_eq!(refuses(&change(&["guest"]), &files, peer(ROOT)), Some(NO_GROUPS));
        // Taking it out is no harm.
        assert_eq!(refuses(&change(&["bob"]), &files, peer(ROOT)), None);
        let set = Request::GroupMembers {
            name: "family".into(),
            change: Members::Set(vec!["guest".into()]),
        };
        assert_eq!(refuses(&set, &files, peer(ROOT)), Some(NO_GROUPS));
        // Its sessions have no other group, whatever the file says.
        let mut listed = with_guest();
        listed.groups = accounts::groups("admins:x:10:alice,guest\nguest:x:59001:\n");
        let guest = listed.guest().unwrap().clone();
        assert!(other_groups(&listed, &guest).is_empty());
        let alice = listed.user("alice").unwrap().clone();
        assert_eq!(other_groups(&listed, &alice), [10]);
    }

    #[test]
    fn with_the_guest_off_nothing_is_refused_for_it() {
        let mut files = with_guest();
        files.lifecycle = super::super::Lifecycle::default();
        let session = Request::Disable { name: "guest".into() };
        assert_eq!(refuses(&session, &files, peer(ROOT)), None);
        let add = Request::Add {
            name: "dana".into(),
            full_name: String::new(),
            kind: AccountKind::Standard,
            password: Vec::new(),
            lifecycle: LifecycleChange::default(),
        };
        assert_eq!(refuses(&add, &files, peer(ROOT)), None);
    }

    #[test]
    fn nothing_is_removed_before_the_session_is_stopped_and_gone() {
        let steps = plan(GUEST, Some(GUEST + 1), 1_765_000_000, &[]);
        assert_eq!(
            steps,
            [
                Step::TellWiping,
                Step::StopDomains,
                Step::WaitUntilEmpty,
                Step::MoveHome(format!("{WIPING}/guest-1765000000-59001")),
                Step::MoveData(format!("{WIPING}/app-data-1765000000-59001")),
                Step::Erase,
                Step::ForgetKeyring,
                Step::RemoveFile("/system/state/sign-ins/59001".into()),
                Step::RemoveFile("/system/state/grants/59001".into()),
                Step::RemoveFile("/system/state/pictures/59001".into()),
                Step::ForgetGrants,
                Step::ForgetNotifications,
                Step::ForgetNotices,
                Step::RemoveSharedMemory,
                Step::Renumber(GUEST + 1),
                Step::TellReady,
            ]
        );
        // Off: the account goes in place of its next number.
        let off = plan(GUEST, None, 1_765_000_000, &[]);
        assert_eq!(off[off.len() - 2], Step::RemoveAccount);
        assert!(!off.iter().any(|step| matches!(step, Step::Renumber(_))));
    }

    #[test]
    fn a_session_left_from_before_a_crash_is_stopped_then_told_ended_then_erased() {
        let steps = plan(GUEST, Some(GUEST + 1), 7, &[412, 530]);
        let at = |wanted: &Step| steps.iter().position(|step| step == wanted).unwrap();
        assert!(at(&Step::StopDomains) < at(&Step::WaitUntilEmpty));
        assert!(at(&Step::WaitUntilEmpty) < at(&Step::TellEnded(412)));
        assert!(at(&Step::TellEnded(530)) < at(&Step::MoveHome(format!("{WIPING}/guest-7-59001"))));
        // Which sessions those are: a keeper of the guest's, first in a
        // screen login session of its own number.
        let process = |number, user, login, kind| proc::Process {
            number,
            user,
            login,
            login_kind: kind,
            ..proc::Process::default()
        };
        let screen = Some(LoginKind::Screen);
        let processes = [
            process(412, GUEST, 412, screen),
            process(413, GUEST, 412, screen),
            process(530, BOB, 530, screen),
            process(600, GUEST, 600, None),
            proc::Process { run: "zombie".into(), ..process(700, GUEST, 700, screen) },
        ];
        assert_eq!(leftover_sessions(&processes, GUEST), [412]);
    }

    #[test]
    fn a_mark_left_on_another_number_is_found() {
        let mut files = with_guest();
        // A renumbering cut short: the next number marked, the account
        // still the last's.
        files.lifecycle = super::super::Lifecycle::parse("59001 guest yes\n59002 guest yes\n");
        assert_eq!(files.guest().map(|g| g.uid), Some(GUEST));
        assert_eq!(stale_marks(&files), [59_002]);
        // The account removed by hand: its mark is stale too.
        files.users = accounts::users("root:x:0:0::/:/bin/sh\n");
        assert_eq!(stale_marks(&files), [GUEST, 59_002]);
        assert!(stale_marks(&with_guest()).is_empty());
    }

    #[test]
    fn the_eraser_takes_only_guests_numbers_whose_processes_ended() {
        let waiting = ["/users/.wiping/guest-7-59000".to_string()];
        assert_eq!(
            erased(&[59_001, 1000], waiting.clone().into_iter(), &[]),
            [
                "/users/.wiping/guest-7-59000",
                "/system/live/authd/tmp/59001",
                "/system/live/bundled/tmp/59001",
                "/system/live/authd/run/59001",
                "/system/state/actionsd/59001",
                "/system/state/files/59001",
                "/users/.app-data/59001",
            ]
        );
        assert!(erased(&[], std::iter::empty(), &[]).is_empty());
        // What a session from before authd's start still runs as waits.
        assert!(erased(&[59_000], waiting.into_iter(), &[59_000]).is_empty());
        let data = "/users/.wiping/app-data-7-59000".to_string();
        assert!(erased(&[], std::iter::once(data), &[59_000]).is_empty());
        let other = ["/users/.wiping/guest-7-59000".to_string()];
        assert_eq!(erased(&[], other.into_iter(), &[59_003]), ["/users/.wiping/guest-7-59000"]);
    }

    #[test]
    fn only_the_shared_memory_of_the_last_number_goes() {
        let folder = std::env::temp_dir().join(format!("authd-shm-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        for name in ["a", "b"] {
            fs::write(folder.join(name), b"x").unwrap();
        }
        let own = fs::metadata(&folder).unwrap().uid();
        assert_eq!(remove_owned(&folder, own.wrapping_add(1)), 0);
        assert_eq!(remove_owned(&folder, own), 2);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn the_guest_manages_no_one_and_installs_nothing() {
        let files = with_guest();
        let named = ["guest".to_string()];
        assert_eq!(
            managing::check_managers(&files, &Managed::default(), "bob", &named),
            Err(NO_MANAGING.into())
        );
        assert!(
            managing::check_managers(&files, &Managed::default(), "bob", &["alice".into()]).is_ok()
        );
        let check = InstallCheck {
            number: GUEST,
            update: false,
            id: "org.example.notes".into(),
            key: "K".into(),
            name: "Notes".into(),
            version: "1.0".into(),
            publisher: "Example".into(),
            asks_for: Vec::new(),
        };
        assert_eq!(
            managing::install_check(&files, &check, peer(ROOT)),
            Answer::Refused(NO_INSTALLS.into())
        );
        // bundled asks as root: anyone else is refused first, as before.
        let refused = managing::install_check(&files, &check, peer(GUEST));
        assert_eq!(refused, Answer::Refused("only bundled, which runs as root, asks this".into()));
    }

    #[test]
    fn a_pcs_sign_in_to_the_guest_is_one_to_no_account() {
        let files = with_guest();
        assert!(files.share_account("guest").is_none());
        assert!(files.share_account("GUEST").is_none());
        assert_eq!(files.share_account("BOB").map(|u| u.uid), Some(BOB));
    }

    #[test]
    fn the_guest_owns_no_machine() {
        // root locked, and no person but the guest: sign-in makes the
        // owner's account first.
        let mut files = with_guest();
        files.users = accounts::users(
            "root:x:0:0::/:/bin/sh
guest:x:59001:59001:Guest:/users/guest:/bin/sh
",
        );
        files.passwords = accounts::passwords(
            "root:!:
guest:!:
",
        );
        assert!(needs_owner(&files));
    }

    #[test]
    fn a_guest_cannot_be_made_over_an_account_or_group_of_its_name() {
        let words = not_the_guest_words();
        assert!(words.ends_with("(SES-105)"), "{words}");
        assert!(words.contains("named guest"), "{words}");
    }
}
