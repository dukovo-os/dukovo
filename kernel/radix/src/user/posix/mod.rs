// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! POSIX processes (Phase 8, radix-posix(7)): the process tree, signals,
//! `fork`, `exec`, `wait`, process groups and sessions, timers, clocks,
//! `poll`, scheduling and resource limits, as the methods from 11 on of
//! radix-process(2).
//!
//! The rules live in `radix-posix`, which knows nothing of the kernel and
//! is tested on the host: the tree ([`radix_posix::tree::Tree`]), signal
//! actions and pending sets ([`radix_posix::signal`]), wait statuses, and
//! the layout of a new program's stack. This module holds them for the
//! kernel's processes and carries them out:
//!
//! - [`TREE`] is the one process tree, holding each member's
//!   `ProcessRef`, so that a zombie lasts until its parent waits for it.
//!   A process joins it when it is forked, when `exec` starts a created
//!   one, or when it first calls a method that needs it, as the root of a
//!   session of its own (Spark and what it starts the Phase 6 way);
//! - each process has a [`PosixState`]: its signal actions and pending
//!   signals, its job-control stop, its timers and children's times, its
//!   controlling terminal, its resource limits and file mode mask; each
//!   thread its [`ThreadSignals`] and its [`priority::Scheduling`];
//! - `signal` sends and delivers signals, `fork` and `exec` make and
//!   replace programs, `timer` runs the timers, `poll` waits on many
//!   capabilities at once, `priority` carries POSIX's scheduling calls
//!   to the scheduler, and `limits` keeps the resource limits.
//!
//! A process is reported to its parent when it finishes
//! ([`exited`], from `ProcessObject::finish`), which may run with the
//! capability store locked; so nothing that holds [`TREE`] ever takes the
//! store, and signals are only sent with the tree's lock let go, since
//! sending one may end a process.
//!
//! Lock order: the capability store, then [`TREE`], then a process's
//! POSIX state, then its state (its thread list and its number space),
//! then a thread's signals, then a thread's scheduler state. A number
//! space's map (ADR 0631) is taken after any of those before a thread's
//! signals, and nothing is taken under it.
//!
//! In a number space, the tree gives orphans to the space's process 1
//! ([`radix_posix::tree::Tree::reaper_in`]), whose end sends SIGKILL to
//! the rest of the space once the tree is let go ([`exited`]); `kill`
//! spares process 1 SIGKILL and SIGSTOP from inside its space, and its
//! -1 reaches only the processes the sender's space has numbers for.

pub(super) mod exec;
pub(super) mod fork;
pub mod limits;
pub mod lineage;
pub mod poll;
pub mod priority;
pub mod signal;
pub mod timer;

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::Ordering;

use radix_abi::errors::Kernel;
use radix_abi::file::OwnerKind;
use radix_abi::process::{self, ChildWaitFlags, ClockKind, ConfineFlags};
use radix_abi::signal::{SIGCHLD, SIGCONT, SIGKILL, SIGNALS, SIGSTOP};
use radix_abi::startup;
use radix_cap::Rights;
use radix_checkpoint::process::{self as checkpoint, ProcessRecord};
use radix_checkpoint::{Writer, tags};
use radix_hal::UserMode;
use radix_linux::credentials::Reach;
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_posix::signal::{Action, Actions, Info, Pending};
use radix_posix::status::Ended;
use radix_posix::tree::{Exit, Found, Member, Reaps, Tree, TreeError, WaitFor, Which};
use radix_sync::Mutex;

pub use signal::ThreadSignals;

use super::methods::{Answer, answer};
use super::numbers::{self, NumbersRef};
use super::objects;
use super::process::{ProcessObject, ProcessRef};
use super::{Result, UserRef, cap_error, error, users};
use crate::fs::Owner;
use crate::sched::{self, Name, ThreadRef, wait};
use crate::{Arch, caps};

/// The process tree, made when first needed.
static TREE: Mutex<Option<Tree<ProcessRef, Kmalloc>>> = Mutex::new(None);

fn kmalloc() -> Kmalloc {
    HEAP.with(Flags::MAY_SLEEP)
}

/// Runs `f` on the tree, with its lock held.
fn with_tree<R>(f: impl FnOnce(&mut Tree<ProcessRef, Kmalloc>) -> R) -> R {
    let mut tree = TREE.lock();
    f(tree.get_or_insert_with(|| Tree::new(kmalloc())))
}

/// Keeps the numbers of a process group or session leader that has been
/// reaped while its group or session lives on, as Linux keeps a `struct
/// pid` they name, and lets go of those no group or session names now:
/// after `process` was reaped (`reaped`), or left a group or session. A
/// number space alone needs this; the machine's numbers are never given
/// again. With the tree locked, which comes before the spaces' locks.
///
/// Only `process`'s space and those above it are looked at: a space keeps
/// no list of those below it. So a leader reaped in a space below that of
/// its group's last member keeps its number held there after that member
/// goes, until a process of that space is reaped or leaves a group, or the
/// space ends with its last process. The number then names nothing anyone
/// there can reach, and is one number fewer to give.
fn keep_names(tree: &Tree<ProcessRef, Kmalloc>, process: &ProcessObject, reaped: bool) {
    let Some(space) = process.numbers() else { return };
    if reaped && tree.names_group_or_session(process.number()) {
        space.hold(process.number());
    }
    space.let_go_unnamed(&|machine| tree.names_group_or_session(machine));
}

/// Signal actions, kept on the kernel's heap: the kernel's stack frames
/// are too small for them.
pub type SignalActions = Actions<Vec<Action, Kmalloc>>;

/// Pending signals, kept on the kernel's heap like [`SignalActions`]. The
/// real-time ones are queued as they are sent, often with a lock held
/// that may not sleep: their memory is taken without sleeping.
pub type PendingSignals = Pending<Vec<Info, Kmalloc>, Kmalloc>;

/// `count` copies of `value` on the kernel's heap, written at once rather
/// than pushed one at a time: each process and thread gets a table of
/// every signal, and pushing them cost a fork some 2,000 instructions.
fn filled<T: Copy>(value: T, count: usize) -> Option<Vec<T, Kmalloc>> {
    radix_mm::bytes::filled(value, count, kmalloc()).ok()
}

/// Every signal at its default action. `None` if there is no memory.
pub fn new_actions() -> Option<SignalActions> {
    Actions::in_storage(filled(Action::default(), SIGNALS as usize)?)
}

/// Nothing pending. `None` if there is no memory.
pub fn new_pending() -> Option<PendingSignals> {
    Pending::in_storage(filled(Info::default(), SIGNALS as usize)?, HEAP.with(Flags::ATOMIC))
}

/// A process's POSIX side.
pub struct PosixState {
    /// What each signal does.
    pub actions: SignalActions,
    /// The signals sent to the process, taken by whichever of its threads
    /// does not block them first.
    pub pending: PendingSignals,
    /// The signal that stopped it (job control), until it continues.
    pub stopped: Option<u32>,
    /// The signal that ended it, if one did.
    pub ended_by: Option<u32>,
    /// Whether it is in the tree.
    pub in_tree: bool,
    /// The CPU time of the children it waited for, and theirs (user mode
    /// and in all).
    pub children_ns: (u64, u64),
    /// Its interval timers: real, user and profiling time.
    pub timers: [timer::Timer; 3],
    /// Its POSIX timers (`timer_create`), by number.
    pub posix_timers: Vec<Option<timer::PosixTimer>, Kmalloc>,
    /// Its session's controlling terminal, as it was when it last looked:
    /// the terminal says whose it is now (`crate::fs::tty`).
    pub terminal: Option<crate::fs::tty::TtyRef>,
    /// The terminal its maker joined it to (radix-process(2)'s `join`): as
    /// it first runs it leads a session of its own, whose controlling
    /// terminal this becomes. None from then on.
    pub leads: Option<crate::fs::tty::TtyRef>,
    /// Its resource limits, by LimitKind (on the heap: the kernel's stack
    /// frames are too small for them).
    pub limits: Box<limits::Limits, Kmalloc>,
    /// The process it starts beside, once `exec` starts it, in place of
    /// its maker (`start_beside`); 0 for its maker.
    pub beside: u64,
    /// The limits its maker set with `start_limit` before it started, a
    /// bit for each LimitKind: `exec` keeps them where it takes the
    /// maker's others (ADR 0476).
    pub started_limits: u32,
    /// Its file mode creation mask (`umask`).
    pub file_mask: u32,
    /// Its working directory as the C library last noted it (`exec`,
    /// `set_directory`, radix-directory(2)'s `enter`): an absolute path,
    /// for `/processes`. Shared, so that `fork` copies it under the lock
    /// without taking memory.
    pub directory: Option<Directory>,
    /// The program it last ran, as the file `exec` ran (a script, not its
    /// interpreter): what the firewall's rules for programs name (ADR
    /// 0334). A child has its parent's until it runs its own.
    pub program: crate::net::firewall::Program,
    /// The path of the file it last ran (the interpreter, for a script),
    /// as `exec` was given it: what its crash record names (ADR 0530). A
    /// child has its parent's until it runs its own.
    pub image: Option<crate::fs::MapName>,
    /// That file, and how many programs it has run: what a lineage tells
    /// of it (ADR 1097).
    pub ran: lineage::Ran,
}

/// Whether two processes act for the same user, which `kill` asks of
/// those in the sender's session (ADR 0214) or resource domain (ADR 0526).
pub(super) fn same_user(one: &ProcessRef, other: &ProcessRef) -> bool {
    one.user() == other.user()
}

/// Whether the tree, the domains and the user maps let `sender` do `reach`
/// to `target`: what `tree`'s `may_signal` says, [`enclosure_lets`] and, of
/// two processes in user maps, [`users::may_reach`].
fn may_reach(tree: &Tree<ProcessRef, Kmalloc>, sender: u64, target: u64, reach: Reach) -> bool {
    let lets = |one: &ProcessRef, other: &ProcessRef, _| {
        enclosure_lets(one, other) && users::may_reach(one, other, reach)
    };
    tree.may_signal(sender, target, same_user, in_domain, lets)
}

/// Whether `one` may reach `other` for all that encloses it: an app's
/// processes reach none outside the domain of its run (ADR 1481).
fn enclosure_lets(one: &ProcessRef, other: &ProcessRef) -> bool {
    one.account().domain().lets_reach(other.account().domain())
}

/// Whether `other` is in `one`'s resource domain for `kill`'s rule: the two
/// share it (ADR 0526), or `other` is in an enclosed domain made in it, as
/// an app that a person started is for their other programs (ADR 1481).
fn in_domain(one: &ProcessRef, other: &ProcessRef) -> bool {
    one.account().domain().has_as_own(other.account().domain())
}

/// Whether two processes charge the same resource domain: those of one
/// service, which Spark starts in a domain of its own, or of a person's
/// sign-ins, which authd starts in theirs.
pub(super) fn same_domain(one: &ProcessRef, other: &ProcessRef) -> bool {
    alloc::sync::Arc::ptr_eq(one.account().domain(), other.account().domain())
}

/// A working directory's path, as [`PosixState::directory`] keeps it.
pub type Directory = alloc::sync::Arc<Vec<u8, Kmalloc>, Kmalloc>;

/// Notes `path` as `process`'s working directory, if there is memory for
/// it (`exec`, and radix-process(2)'s `set_directory`).
pub fn set_directory(process: &ProcessObject, path: &[u8]) -> bool {
    exec::copied(path).is_ok_and(|copy| keep_directory(process, copy))
}

/// Notes `path`, from the root, as the file `process` last ran, as a
/// restore gives it back (ADR 0957): what `/proc/PID/exe` shows. False
/// with no memory for it.
pub fn set_image(process: &ProcessObject, path: &[u8]) -> bool {
    let opened = crate::fs::Opened::from_root(path);
    let Ok(image) = alloc::sync::Arc::try_new_in(opened, kmalloc()) else { return false };
    let old = process.posix.lock().image.replace(image);
    drop(old);
    true
}

/// Notes `/` and `real`, a directory's path beneath the root as
/// radix-directory(2)'s `enter` found it (`.` for the root itself), as
/// `process`'s working directory, if there is memory for it.
pub(crate) fn enter_directory(process: &ProcessObject, real: &[u8]) -> bool {
    let real = if real == b"." { &[][..] } else { real };
    let Ok(mut path) = exec::zeroed(real.len() + 1) else { return false };
    path[0] = b'/';
    path[1..].copy_from_slice(real);
    keep_directory(process, path)
}

/// [`set_directory`] with the path copied already.
fn keep_directory(process: &ProcessObject, path: Vec<u8, Kmalloc>) -> bool {
    let Ok(directory) = alloc::sync::Arc::try_new_in(path, kmalloc()) else { return false };
    let old = process.posix.lock().directory.replace(directory);
    drop(old);
    true
}

impl PosixState {
    /// A process's POSIX side before it has done anything POSIX: every
    /// signal's default action, nothing pending. `None` if there is no
    /// memory for it.
    pub fn new() -> Option<PosixState> {
        Some(PosixState {
            actions: new_actions()?,
            pending: new_pending()?,
            stopped: None,
            ended_by: None,
            in_tree: false,
            children_ns: (0, 0),
            timers: [timer::Timer::OFF; 3],
            posix_timers: Vec::new_in(kmalloc()),
            terminal: None,
            leads: None,
            limits: Box::try_new_in(limits::Limits::DEFAULT, kmalloc()).ok()?,
            beside: 0,
            started_limits: 0,
            file_mask: 0o022,
            directory: None,
            program: crate::net::firewall::Program::NONE,
            image: None,
            ran: lineage::Ran::NONE,
        })
    }

    /// Writes its part of its process's checkpoint record: signal actions
    /// and pending signals, a job-control stop, its children's CPU time,
    /// its timers by what is left of them at `clocks`, its limits, file
    /// mode mask and working folder.
    pub fn save(&self, process: &ProcessObject, clocks: &timer::Clocks, writer: &mut Writer<'_>) {
        // How it ended is written with its code, by the checkpoint; it is
        // in the tree as it is restored into one; its timers are written
        // by `timer::save`, which reads them here; its terminal and
        // program are open files, the files part's; its firewall program
        // is the keeper's to set again; and what its maker said before it
        // started, its limits and what it started beside, is done.
        let PosixState {
            actions,
            pending,
            stopped,
            ended_by: _,
            in_tree: _,
            children_ns,
            timers: _,
            posix_timers: _,
            terminal: _,
            leads: _,
            limits,
            beside: _,
            started_limits: _,
            file_mask,
            directory,
            program: _,
            image: _,
            ran: _,
        } = self;
        checkpoint::write_actions(writer, |signal| actions.get(signal));
        signal::save_pending(pending, writer, tags::process::PENDING);
        if let Some(signal) = *stopped {
            writer.u32(tags::process::STOPPED, signal);
        }
        let (user, all) = *children_ns;
        writer.words(tags::process::CHILDREN_TIMES, &[user, all]);
        timer::save(process, self, clocks, writer);
        limits.save(writer);
        writer.u32(tags::process::FILE_MASK, *file_mask);
        if let Some(directory) = directory {
            writer.bytes(tags::process::DIRECTORY, directory);
        }
    }

    /// Takes its part of a process record, which the record checked, but
    /// its timers ([`timer::load`]) and working folder, which take memory:
    /// for a process that has not started.
    ///
    /// # Errors
    ///
    /// invalid_argument for an action `sigaction` refuses or a standard
    /// signal pending twice; not_permitted for a hard limit raised;
    /// no_memory.
    pub fn load(&mut self, record: &ProcessRecord<'_>) -> Result<()> {
        if let Some(limits) = &record.limits {
            self.limits.load(limits)?;
        }
        if let Some(actions) = record.actions() {
            for (signal, action) in actions {
                self.actions.set(signal, action).map_err(|_| error(Kernel::InvalidArgument))?;
            }
        }
        signal::load_pending(&mut self.pending, record.pending())?;
        self.stopped = record.stopped;
        self.children_ns = record.children_times;
        self.file_mask = record.file_mask;
        self.ran = lineage::Ran::RESTORED;
        Ok(())
    }

    /// Takes what a child has of its parent's `parent` (`fork`, or `exec`
    /// on a created process, whose maker's it is or that of the process it
    /// starts beside): its resource limits but those its maker
    /// set before it started, file mode mask and, unless `exec` noted its
    /// own, working directory and program.
    pub fn inherit(&mut self, parent: &PosixState) {
        self.limits.inherit(&parent.limits, self.started_limits);
        self.started_limits = 0;
        self.file_mask = parent.file_mask;
        if self.directory.is_none() {
            self.directory.clone_from(&parent.directory);
        }
        if self.ran.count == 0 {
            self.program = parent.program;
            self.image.clone_from(&parent.image);
            self.ran.file = parent.ran.file;
        }
    }
}

/// What waiters for a change in `process`'s children wait on.
fn child_key(process: &ProcessObject) -> usize {
    process.key() + 1
}

/// What `process`'s stopped threads wait on, to continue.
pub(super) fn stop_key(process: &ProcessObject) -> usize {
    process.key() + 2
}

/// What `signal_wait` waits on, for a signal sent to `process` or one of
/// its threads.
pub(crate) fn signal_key(process: &ProcessObject) -> usize {
    process.key() + 3
}

/// The status an error of the tree becomes.
fn tree_error(err: TreeError) -> radix_abi::Status {
    error(match err {
        TreeError::NoSuchProcess => Kernel::NoSuchProcess,
        TreeError::NotPermitted => Kernel::NotPermitted,
        TreeError::Execed => Kernel::Execed,
        TreeError::Invalid => Kernel::InvalidArgument,
        TreeError::NoMemory => Kernel::NoMemory,
        TreeError::Exists => Kernel::Occupied,
    })
}

/// Puts `process` in the tree as the root of a session of its own, unless
/// it is in it already. With the tree locked.
fn join(tree: &mut Tree<ProcessRef, Kmalloc>, process: &ProcessRef) -> Result<()> {
    if tree.get(process.number()).is_some() {
        return Ok(());
    }
    tree.insert_root(process.number(), process.clone()).map_err(tree_error)?;
    tree.set_space(process.number(), process.space_first());
    process.posix.lock().in_tree = true;
    Ok(())
}

/// Writes `process`'s place in the process tree as its checkpoint
/// record's: its numbers in `space`, 0 for a parent, group or session
/// outside it, the rest of its member, and how it ended if it is a
/// zombie.
///
/// # Errors
///
/// invalid_argument for a process not in the tree.
pub fn save_tree(
    process: &ProcessObject,
    space: &numbers::NumberSpace,
    writer: &mut Writer<'_>,
) -> Result<()> {
    with_tree(|tree| {
        let member = tree.get(process.number()).ok_or(error(Kernel::InvalidArgument))?;
        // Its machine number and space's process 1 are the space's to
        // give again, and its handle is the process itself.
        let radix_posix::tree::Member {
            pid,
            parent,
            group,
            session,
            execed,
            life,
            report,
            subreaper,
            parent_death,
            space_first: _,
            handle: _,
        } = member;
        let local = |machine: &u64| space.local(*machine).unwrap_or(0);
        let numbers = checkpoint::Numbers {
            pid: local(pid),
            parent: local(parent),
            group: local(group),
            session: local(session),
        };
        checkpoint::write_numbers(writer, &numbers);
        let radix_posix::tree::Report { stopped, continued } = *report;
        let place = checkpoint::Tree {
            subreaper: *subreaper,
            parent_death: *parent_death,
            execed: *execed,
            stopped,
            continued,
        };
        place.write(writer);
        if let radix_posix::tree::Life::Zombie { ended, times } = *life {
            let ended = match ended {
                Ended::Exited(code) => Ended::Exited(code & 0xff),
                Ended::Killed(signal) => Ended::Killed(signal),
            };
            checkpoint::Ending { ended, times }.write(writer);
        }
        Ok(())
    })
}

/// Puts `process`, restored, in the process tree as its record says: a
/// child of `parent`, in process group `group` and session `session`
/// (machine numbers), with the rest of its member. Members whose group or
/// session was the number `held` kept for it until now take its own.
///
/// # Errors
///
/// invalid_argument, detail the record's numbers, for a group or session
/// `setpgid` and `setsid` could not have put it in, beside the members
/// restored before it ([`Tree::fits`]); as the tree refuses a child; and
/// no_memory. The members restored before it are then as they were.
pub fn restore_tree(
    process: &ProcessRef,
    parent: &ProcessRef,
    record: &ProcessRecord<'_>,
    (group, session): (u64, u64),
    held: Option<u64>,
) -> Result<()> {
    let pid = process.number();
    with_tree(|tree| -> Result<()> {
        join(tree, parent)?;
        tree.reserve().map_err(tree_error)?;
        // The members that name the held number are checked as members of
        // its group or session, which they are once it is in the tree.
        let mut named: Vec<u64, Kmalloc> = Vec::new_in(kmalloc());
        if let Some(held) = held {
            let names = |m: &&Member<ProcessRef>| m.group == held || m.session == held;
            named
                .try_reserve(tree.members().filter(names).count())
                .map_err(|_| error(Kernel::NoMemory))?;
            for member in tree.members().filter(names) {
                let _ = named.push_within_capacity(member.pid);
            }
            rename(tree, &named, held, pid);
        }
        let placed = if tree.fits(pid, group, session) {
            tree.insert_child(pid, parent.number(), process.clone()).map_err(tree_error)
        } else {
            Err(Kernel::InvalidArgument.status(tags::process::NUMBERS))
        };
        if let Err(why) = placed {
            if let Some(held) = held {
                rename(tree, &named, pid, held);
            }
            return Err(why);
        }
        tree.set_space(pid, process.space_first());
        if let Some(member) = tree.get_mut(pid) {
            let checkpoint::Tree { subreaper, parent_death, execed, stopped, continued } =
                record.tree;
            member.group = group;
            member.session = session;
            member.execed = execed;
            member.subreaper = subreaper;
            member.parent_death = parent_death;
            member.report = radix_posix::tree::Report { stopped, continued };
            if record.stopped.is_some() {
                member.life = radix_posix::tree::Life::Stopped;
            }
        }
        Ok(())
    })?;
    process.make_posix_child();
    process.posix.lock().in_tree = true;
    Ok(())
}

/// Puts each of the members numbered in `named` whose group or session is
/// `from` in `to` instead.
fn rename(tree: &mut Tree<ProcessRef, Kmalloc>, named: &[u64], from: u64, to: u64) {
    for &pid in named {
        if let Some(member) = tree.get_mut(pid) {
            if member.group == from {
                member.group = to;
            }
            if member.session == from {
                member.session = to;
            }
        }
    }
}

/// `process`'s number, process group and session, putting it in the tree
/// if it is not there.
pub fn ids_of(process: &ProcessRef) -> Result<(u64, u64, u64)> {
    with_tree(|tree| {
        join(tree, process)?;
        let member = tree.get(process.number()).ok_or(error(Kernel::NoSuchProcess))?;
        Ok((member.pid, member.group, member.session))
    })
}

/// The live processes of session `session`, which a restored terminal
/// controls again (ADR 0957).
pub fn session_members(session: u64) -> Result<Vec<ProcessRef, Kmalloc>> {
    let mut members = Vec::new_in(kmalloc());
    with_tree(|tree| -> Result<()> {
        for member in tree.members() {
            if member.session != session
                || matches!(member.life, radix_posix::tree::Life::Zombie { .. })
            {
                continue;
            }
            members.try_reserve(1).map_err(|_| error(Kernel::NoMemory))?;
            let _ = members.push_within_capacity(member.handle.clone());
        }
        Ok(())
    })?;
    Ok(members)
}

/// Whether `process` adopts its descendants' orphans and the signal it gets
/// when its parent ends, for Linux's `PR_SET_CHILD_SUBREAPER` and
/// `PR_SET_PDEATHSIG` and their getters: as they were, after `change` has
/// changed them. Puts `process` in the tree if it is not there.
pub fn orphan_settings(
    process: &ProcessRef,
    change: impl FnOnce(&mut bool, &mut u32),
) -> Result<(bool, u32)> {
    with_tree(|tree| {
        join(tree, process)?;
        let member = tree.get_mut(process.number()).ok_or(error(Kernel::NoSuchProcess))?;
        let was = (member.subreaper, member.parent_death);
        change(&mut member.subreaper, &mut member.parent_death);
        Ok(was)
    })
}

/// The process numbered `pid`, ended and unreaped included, as `kill` finds
/// its targets but without asking whether `me` may signal it: a process file
/// names a process, and `pidfd_send_signal` asks then. Puts `me` in the
/// tree if it is not there.
///
/// # Errors
///
/// no_such_process if no member of the tree is numbered `pid`, or if
/// [`finds`] keeps `me` from it.
pub(crate) fn find_process(me: &ProcessRef, pid: u64) -> Result<ProcessRef> {
    sees(me, pid)?;
    with_tree(|tree| {
        join(tree, me)?;
        let member = tree.get(pid).ok_or(error(Kernel::NoSuchProcess))?;
        finds(me, &member.handle)?;
        Ok(member.handle.clone())
    })
}

/// Fails with no_such_process if what encloses `me` keeps it from reaching
/// `process` (ADR 1481): a call that only looks at another process finds
/// none that `me` could not signal for that.
pub(super) fn finds(me: &ProcessRef, process: &ProcessRef) -> Result<()> {
    if enclosure_lets(me, process) { Ok(()) } else { Err(error(Kernel::NoSuchProcess)) }
}

/// Fails with no_such_process if `me` is confined (ADR 1400) and `pid` is
/// another process's number, or nobody's: it is not told which.
fn sees(me: &ProcessObject, pid: u64) -> Result<()> {
    if me.confinement().confined() && pid != 0 && pid != me.number() {
        return Err(error(Kernel::NoSuchProcess));
    }
    Ok(())
}

/// The process numbered `pid` (a machine number), as [`find_process`]
/// finds it, or one that has made no POSIX call yet and so is in no tree:
/// a container's process 1, which Hull makes and sets up and which does
/// not run until `start`, while a runtime's tests read its
/// `/proc/<n>/ns` links (ADR 0639).
///
/// # Errors
///
/// no_such_process if no process has the number, or if [`finds`] keeps `me`
/// from it.
pub(crate) fn find_any_process(me: &ProcessRef, pid: u64) -> Result<ProcessRef> {
    sees(me, pid)?;
    find_process(me, pid).or_else(|err| {
        let process = crate::user::objects::process_by_number(pid).ok_or(err)?;
        finds(me, &process)?;
        Ok(process)
    })
}

/// Where process `pid` is in the tree, for `/processes`: its parent, process
/// group and session, and whether it has ended unreaped (a zombie); none
/// if it is not in the tree.
pub fn tree_place(pid: u64) -> Option<(u64, u64, u64, bool)> {
    with_tree(|tree| {
        let member = tree.get(pid)?;
        let zombie = matches!(member.life, radix_posix::tree::Life::Zombie { .. });
        Some((member.parent, member.group, member.session, zombie))
    })
}

/// The process numbered `pid` if it is in the tree, alive or a zombie,
/// for `/processes` (ADR 0927). The tree holds a process from its `fork`
/// until its parent waits for it, as Linux's table of numbers holds a
/// task until `release_task`. The store holds one only while a capability
/// names it, and the one a forked process holds to itself goes as it
/// finishes, before its parent is told and it becomes a zombie.
pub fn member(pid: u64) -> Option<ProcessRef> {
    with_tree(|tree| tree.get(pid).map(|member| member.handle.clone()))
}

/// Adds the numbers of the processes in the tree to `numbers`, as many
/// as it has room for after room for those there are now was asked for.
pub fn member_numbers(numbers: &mut Vec<u64, Kmalloc>) {
    let count = with_tree(|tree| tree.members().count());
    if numbers.try_reserve(count).is_err() {
        return;
    }
    with_tree(|tree| {
        for member in tree.members() {
            if numbers.push_within_capacity(member.pid).is_err() {
                break;
            }
        }
    });
}

/// The login session numbered `number` (ADR 1121), if a live process in
/// the tree is in it; none for 0, which is no session.
pub fn live_login(number: u64) -> Option<crate::user::logins::Login> {
    if number == 0 {
        return None;
    }
    with_tree(|tree| {
        tree.members()
            .filter(|member| !matches!(member.life, radix_posix::tree::Life::Zombie { .. }))
            .map(|member| member.handle.login())
            .find(|login| login.number == number)
    })
}

/// Sends `sig` from `me` to every process in login session `number`,
/// whoever runs it: the logins capability `me` holds stands in for
/// `kill`'s check (radix-process(2)'s `signal_login`, ADR 1139). It looks
/// in the object store, not the tree, so that a native process a session's
/// process made, which never joined the tree, is reached too. Returns how
/// many it reached that were not ending and had not the signal pending.
/// SIGKILL and SIGSTOP still spare a number space's process 1 from inside
/// its space, as `kill` does.
pub fn signal_login(me: &ProcessRef, number: u64, sig: u32) -> Result<u32> {
    if sig == 0 || sig > SIGNALS {
        return Err(error(Kernel::InvalidArgument));
    }
    let processes = objects::processes().ok_or(error(Kernel::NoMemory))?;
    let info = Info { code: radix_posix::signal::SI_USER, errno: 0, pid: me.number(), status: 0 };
    let mut count = 0u32;
    for target in processes.iter().filter(|p| p.login().number == number) {
        if !shielded(me, target, sig)
            && signal::send_process(target, sig, info) != signal::Sent::Dropped
        {
            count = count.saturating_add(1);
        }
    }
    Ok(count)
}

/// Whether process group `group` has a live member in session `session`.
pub fn group_in_session(group: u64, session: u64) -> bool {
    with_tree(|tree| {
        tree.members().any(|m| {
            m.group == group
                && m.session == session
                && !matches!(m.life, radix_posix::tree::Life::Zombie { .. })
        })
    })
}

/// The process numbered `pid` in the tree, if it is alive.
fn find(tree: &Tree<ProcessRef, Kmalloc>, pid: u64) -> Option<ProcessRef> {
    let member = tree.get(pid)?;
    (!matches!(member.life, radix_posix::tree::Life::Zombie { .. })).then(|| member.handle.clone())
}

/// The thread of `process` numbered `number`, and its program side. The
/// last match: a thread that ran exec, ending, has the number of the one
/// that runs the new program.
pub(in crate::user) fn find_thread(
    process: &ProcessObject,
    number: u64,
) -> Option<(ThreadRef, UserRef)> {
    let mut found = None;
    process.for_each_thread(&mut |thread, user| {
        if thread.id() == number {
            found = Some((thread.clone(), user.clone()));
        }
    });
    found
}

/// Thread `number` of `process` (0: the calling one): ESRCH for none.
fn own_thread(process: &ProcessObject, number: u64) -> Result<ThreadRef> {
    if number == 0 {
        return sched::current().ok_or(error(Kernel::Gone));
    }
    find_thread(process, number).map(|(thread, _)| thread).ok_or(error(Kernel::NoSuchProcess))
}

/// `process`'s CPU time so far: its threads', live and exited.
pub fn cpu_ns(process: &ProcessObject) -> u64 {
    process.cpu_ns()
}

/// `process` has finished: its parent hears of it (SIGCHLD, and its
/// `wait`), its children lose it, and if it led a session with a
/// controlling terminal, the terminal's foreground process group gets
/// SIGHUP. Called from `ProcessObject::finish`, perhaps with the store
/// locked.
pub fn exited(process: &ProcessObject) {
    // A number space's process 1 closes the space as it ends, and the rest
    // of the space is killed once the tree is let go (ADR 0631).
    let closing = process.numbers().filter(|space| process.is_space_first() && space.end());
    let (in_tree, ended, terminal) = {
        let mut posix = process.posix.lock();
        posix.timers = [timer::Timer::OFF; 3];
        posix.posix_timers.clear();
        let (_, code) = process.state();
        let code = code.unwrap_or(0);
        let ended = match posix.ended_by {
            Some(signal) => Ended::Killed(signal),
            None => Ended::Exited(code),
        };
        (posix.in_tree, ended, posix.terminal.take())
    };
    crate::fs::trace::exited(process, ended.status());
    let pid = process.number();
    if let Some(terminal) = terminal {
        // A session leader's end hangs its terminal up.
        terminal.leader_exited(pid);
    }
    if !in_tree {
        if let Some(space) = closing {
            kill_space(pid, &space);
        }
        return;
    }
    let times = {
        let (own_user, own_system) = process.cpu_times();
        let (user, all) = process.posix.lock().children_ns;
        (own_user + user, own_user + own_system + all)
    };
    // The handles of members that left: dropped once the tree is let go.
    let mut gone: Vec<ProcessRef, Kmalloc> = Vec::new_in(kmalloc());
    let mut leftover = None;
    // Children that asked for a signal when their parent ends, and which.
    let mut bereaved: Vec<(ProcessRef, u32), Kmalloc> = Vec::new_in(kmalloc());
    let (parent, adopted, hangups) = with_tree(|tree| {
        let Some(me) = tree.get(pid) else { return (None, None, Vec::new_in(kmalloc())) };
        let session = me.session;
        let parent = find(tree, me.parent);
        let reaper = find(tree, tree.orphans_go_to(pid));
        let reaps = |process: &Option<ProcessRef>| {
            process.as_ref().is_some_and(|process| process.posix.lock().actions.reaps_children())
        };
        let reaps = Reaps { parent: reaps(&parent), reaper: reaps(&reaper) };
        for child in tree.members() {
            if child.parent == pid
                && child.parent_death != 0
                && !matches!(child.life, radix_posix::tree::Life::Zombie { .. })
                && bereaved.try_reserve(1).is_ok()
            {
                let _ = bereaved.push_within_capacity((child.handle.clone(), child.parent_death));
            }
        }
        // Groups this end may leave orphaned with stopped members: its
        // own, and its children's, each with whether it is orphaned now.
        // Only a group there is no memory to note is left out.
        let mut groups: Vec<(u64, bool), Kmalloc> = Vec::new_in(kmalloc());
        for member in tree.members() {
            if (member.pid == pid || member.parent == pid)
                && member.session == session
                && !groups.iter().any(|&(group, _)| group == member.group)
                && groups.try_reserve(1).is_ok()
            {
                let _ = groups.push_within_capacity((member.group, tree.orphaned(member.group)));
            }
        }
        let exit = tree.exit(pid, ended, times, reaps, &mut |handle| {
            if gone.try_reserve(1).is_ok() {
                let _ = gone.push_within_capacity(handle);
            } else {
                // No room to put it aside: it goes now, which only frees
                // memory (a zombie has let go of everything else).
                leftover = Some(handle);
            }
        });
        for reaped in gone.iter().chain(leftover.iter()) {
            keep_names(tree, reaped, true);
        }
        // POSIX: a process group newly orphaned with a stopped member gets
        // SIGHUP and SIGCONT.
        groups.retain(|&(group, was)| !was && tree.orphaned(group) && tree.has_stopped(group));
        let Exit { parent: told, adopted } = exit;
        let adopted = adopted.and_then(|(_, child, ended)| Some((reaper?, child, ended)));
        (told.and(parent), adopted, groups)
    });
    // Hung up for the process files that hold them, before they go.
    for process in leftover.iter().chain(gone.iter()) {
        process.reaped();
    }
    drop(leftover);
    drop(gone);
    if let Some(parent) = parent {
        tell_parent(&parent, pid, ended);
    }
    // Linux's PR_SET_CHILD_SUBREAPER: a subreaper hears of the ended
    // children it adopts as their parent would have.
    if let Some((reaper, child, ended)) = adopted {
        tell_parent(&reaper, child, ended);
    }
    // Linux's PR_SET_PDEATHSIG, sent as `kill` from the parent would be.
    for (child, signal) in &bereaved {
        let info = radix_posix::signal::Info {
            code: radix_posix::signal::SI_USER,
            errno: 0,
            pid,
            status: 0,
        };
        signal::send_process(child, *signal, info);
    }
    for &(group, _) in &hangups {
        let info = radix_posix::signal::Info {
            code: radix_posix::signal::SI_KERNEL,
            errno: 0,
            pid: 0,
            status: 0,
        };
        signal::send_group(group, radix_abi::signal::SIGHUP, info);
        signal::send_group(group, radix_abi::signal::SIGCONT, info);
    }
    if let Some(space) = closing {
        kill_space(pid, &space);
    }
}

/// Sends SIGKILL to every process of `space`, whose process 1, numbered
/// `first`, has ended, and of the spaces below it, as Linux kills a PID
/// namespace when its init ends. A few at a time, gathered with the tree
/// locked and sent with it let go, so that nothing is allocated: a process
/// sent SIGKILL is ending, and is not gathered again.
fn kill_space(first: u64, space: &NumbersRef) {
    const BATCH: usize = 16;
    let info = radix_posix::signal::Info {
        code: radix_posix::signal::SI_KERNEL,
        errno: 0,
        pid: 0,
        status: 0,
    };
    let below = |member: &radix_posix::tree::Member<ProcessRef>| {
        numbers::within(member.handle.numbers().as_ref(), space)
    };
    // At most one round for each member there was.
    let rounds = with_tree(|tree| tree.len());
    for _ in 0..=rounds {
        let mut batch: [Option<ProcessRef>; BATCH] = [const { None }; BATCH];
        let mut found = 0;
        with_tree(|tree| {
            tree.end_space(first, below, &mut |member| {
                if found < BATCH && !member.handle.is_ending() {
                    batch[found] = Some(member.handle.clone());
                    found += 1;
                }
            });
        });
        if found == 0 {
            break;
        }
        for member in batch.iter().flatten() {
            signal::send_process(member, SIGKILL, info);
        }
    }
}

/// Whether `sig` from `sender` is dropped before it reaches `target`: SIGKILL
/// and SIGSTOP to a number space's process 1 from inside the space, which
/// Linux spares a PID namespace's init (ADR 0631).
fn shielded(sender: &ProcessObject, target: &ProcessObject, sig: u32) -> bool {
    (sig == SIGKILL || sig == SIGSTOP)
        && target.is_space_first()
        && target.numbers().is_some_and(|space| numbers::within(sender.numbers().as_ref(), &space))
}

/// Sends `parent` SIGCHLD for its child `pid`, which ended `ended`, and
/// wakes its `wait`.
fn tell_parent(parent: &ProcessRef, pid: u64, ended: Ended) {
    let (code, status) = match ended {
        Ended::Exited(code) => (radix_posix::signal::CLD_EXITED, code & 0xff),
        Ended::Killed(signal) => (radix_posix::signal::CLD_KILLED, u64::from(signal)),
    };
    let info = radix_posix::signal::Info { code, errno: 0, pid, status };
    signal::send_process(parent, SIGCHLD, info);
    children_changed(parent);
}

/// One of `process`'s children changed: its `wait` looks again, and its
/// `notify_children` notification is signalled.
pub(super) fn children_changed(process: &ProcessObject) {
    process.child_events.fetch_add(1, Ordering::AcqRel);
    wait::wake_all(child_key(process));
    let notify = process.child_notify.lock().clone();
    if let Some((notification, badge)) = notify {
        notification.notify(badge);
    }
}

/// `poll` on `target`, which must be the caller's own process, as for
/// [`method`]'s others but `exec` and `start_limit`. The capability call
/// comes here from [`super::process::poll`], past [`method`] (ADR 0804).
#[inline(always)]
pub fn poll_method(user: &UserRef, target: &ProcessRef, args: &[u64; 8]) -> Result<Answer> {
    if !ProcessRef::ptr_eq(target, &user.process) {
        return Err(error(Kernel::InvalidArgument));
    }
    let a = process::PollArgs::decode(args)?;
    let ready = poll::poll(user, a)?;
    answer(process::POLL, process::PollResults::WORDS, process::PollResults { ready }.encode())
}

/// `slots_used` on `process`: which of the 64 slots from the one the call
/// names hold capabilities, and how many slots its capability space has.
/// [`method`] answers it on the caller's own process, and
/// [`super::checkpoint::slots_used`] on one a checkpoint reads.
pub(super) fn slots_used(process: &ProcessObject, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = process::SlotsUsedArgs::decode(args)?;
    let cspace = process.cspace();
    let (used, slots) = caps::store()
        .and_then(|store| Ok((store.used_slots(cspace, a.first)?, store.slots(cspace)?)))
        .map_err(cap_error)?;
    let results = process::SlotsUsedResults { used, slots };
    answer(label, process::SlotsUsedResults::WORDS, results.encode())
}

/// The methods of radix-process(2) from `fork` on, called by `user`'s
/// thread on `target`, whose capability is in its slot `slot`: its own
/// process, or for `exec` one `create` made.
pub fn method(
    user: &UserRef,
    slot: u32,
    target: &ProcessRef,
    label: u32,
    args: &[u64; 8],
) -> Result<Answer> {
    let me = &user.process;
    // These act on the caller's own process; `exec` may also start a
    // created one, and `start_limit` set its limits before it does.
    if !ProcessRef::ptr_eq(target, me) && label != process::EXEC && label != process::START_LIMIT {
        return Err(error(Kernel::InvalidArgument));
    }
    match label {
        process::FORK => {
            process::ForkArgs::decode(args)?;
            let child = fork::fork(user, label)?;
            answer(label, process::ForkResults::WORDS, process::ForkResults { child }.encode())
        }
        process::EXEC => {
            let a = process::ExecArgs::decode(args)?;
            exec::exec(user, target, slot, label, a.file, a.block)
        }
        process::WAIT => {
            let a = process::WaitArgs::decode(args)?;
            let found = wait_child(me, a.pid, a.flags)?;
            let (pid, status) = (found.pid, found.status);
            let (user_ns, system_ns) = (found.user_ns, found.system_ns);
            let results = process::WaitResults { pid, status, user_ns, system_ns };
            answer(label, process::WaitResults::WORDS, results.encode())
        }
        process::KILL => {
            let a = process::KillArgs::decode(args)?;
            let info =
                Info { code: radix_posix::signal::SI_USER, errno: 0, pid: me.number(), status: 0 };
            kill(me, a.pid, a.signal, info)?;
            answer(label, 0, [0; 8])
        }
        process::SIGNAL_QUEUE => {
            let a = process::SignalQueueArgs::decode(args)?;
            // One process, as `sigqueue` names it.
            let pid = i64::try_from(a.pid).ok().filter(|&pid| pid > 0);
            let pid = pid.ok_or(error(Kernel::NoSuchProcess))?;
            let info = Info {
                code: radix_posix::signal::SI_QUEUE,
                errno: 0,
                pid: me.number(),
                status: a.value,
            };
            kill(me, pid, a.signal, info)?;
            answer(label, 0, [0; 8])
        }
        process::IDS => {
            let a = process::IdsArgs::decode(args)?;
            sees(me, a.pid)?;
            let results = with_tree(|tree| -> Result<process::IdsResults> {
                join(tree, me)?;
                let pid = if a.pid == 0 { me.number() } else { a.pid };
                let member = tree.get(pid).ok_or(error(Kernel::NoSuchProcess))?;
                finds(me, &member.handle)?;
                Ok(process::IdsResults {
                    pid,
                    parent: member.parent,
                    group: member.group,
                    session: member.session,
                })
            })?;
            answer(label, process::IdsResults::WORDS, results.encode())
        }
        process::SET_GROUP => {
            let a = process::SetGroupArgs::decode(args)?;
            with_tree(|tree| -> Result<()> {
                join(tree, me)?;
                tree.set_group(me.number(), a.pid, a.group, enclosure_lets).map_err(tree_error)?;
                // The group it left may have been a reaped leader's.
                let moved = if a.pid == 0 { me.number() } else { a.pid };
                if let Some(moved) = tree.get(moved).map(|member| member.handle.clone()) {
                    keep_names(tree, &moved, false);
                }
                Ok(())
            })?;
            answer(label, 0, [0; 8])
        }
        process::NEW_SESSION => {
            process::NewSessionArgs::decode(args)?;
            let session = with_tree(|tree| -> Result<u64> {
                join(tree, me)?;
                let session = tree.new_session(me.number()).map_err(tree_error)?;
                keep_names(tree, me, false);
                Ok(session)
            })?;
            // A new session has no controlling terminal.
            let old = me.posix.lock().terminal.take();
            drop(old);
            answer(
                label,
                process::NewSessionResults::WORDS,
                process::NewSessionResults { session }.encode(),
            )
        }
        process::SIGNAL_ACTION
        | process::SIGNAL_RETURN
        | process::SIGNAL_MASK
        | process::SIGNAL_PENDING
        | process::SIGNAL_STACK
        | process::SIGNAL_SUSPEND
        | process::SIGNAL_WAIT
        | process::SIGNAL_THREAD => signal::method(user, label, args),
        process::TIMER_CREATE | process::TIMER_SET | process::TIMER_GET | process::TIMER_DELETE => {
            timer::method(user, label, args)
        }
        process::PRIORITY
        | process::SCHEDULING
        | process::SET_AFFINITY
        | process::AFFINITY
        | process::IO_PRIORITY => priority::method(user, label, args),
        process::SET_DIRECTORY => {
            let a = process::SetDirectoryArgs::decode(args)?;
            if a.path.len > radix_vfs::PATH_MAX as u64 + 1 {
                return Err(Kernel::InvalidArgument.status(0));
            }
            if !radix_ipc::range::user_bytes(a.path.address, a.path.len) {
                return Err(error(Kernel::BadAddress));
            }
            let mut path = exec::zeroed(a.path.len as usize)?;
            if !Arch::copy_from_user(&mut path, a.path.address) {
                return Err(error(Kernel::BadAddress));
            }
            if path.first() != Some(&b'/') || path.contains(&0) {
                return Err(Kernel::InvalidArgument.status(0));
            }
            if !keep_directory(me, path) {
                return Err(error(Kernel::NoMemory));
            }
            answer(label, 0, [0; 8])
        }
        process::NOTIFY_CHILDREN => {
            let a = process::NotifyChildrenArgs::decode(args)?;
            let (cap, notification) =
                objects::notification(user.cspace, a.notification, Rights::SEND)?;
            *target.child_notify.lock() = Some((notification, cap.badge()));
            answer(label, 0, [0; 8])
        }
        process::TRACE => {
            let a = process::TraceArgs::decode(args)?;
            let (target, permitted) = with_tree(|tree| -> Result<(ProcessRef, bool)> {
                join(tree, me)?;
                let target = find(tree, a.pid).ok_or(error(Kernel::NoSuchProcess))?;
                finds(me, &target)?;
                Ok((target, tree.may_trace(me.number(), a.pid)))
            })?;
            if !permitted || !users::may_reach(me, &target, Reach::Trace) {
                return Err(error(Kernel::NotPermitted));
            }
            crate::fs::trace::start(user, &target, a.flags, a.to)?;
            answer(label, 0, [0; 8])
        }
        process::LIMITS | process::LIMITS_OF | process::FILE_MASK => {
            limits::method(user, label, args)
        }
        process::START_LIMIT => limits::start_limit(target, label, args),
        process::TIMES => {
            process::TimesArgs::decode(args)?;
            let (user_ns, system_ns) = me.cpu_times();
            let children = me.posix.lock().children_ns;
            let results = process::TimesResults {
                user_ns,
                system_ns,
                children_user_ns: children.0,
                children_system_ns: children.1.saturating_sub(children.0),
            };
            answer(label, process::TimesResults::WORDS, results.encode())
        }
        process::SET_TIMER => {
            let a = process::SetTimerArgs::decode(args)?;
            let (value_ns, interval_ns) = timer::set(me, a.timer, a.value_ns, a.interval_ns)?;
            let results = process::SetTimerResults { value_ns, interval_ns };
            answer(label, process::SetTimerResults::WORDS, results.encode())
        }
        process::PIPE => {
            let a = process::PipeArgs::decode(args)?;
            crate::fs::pipe::make(user, a.read, a.write, a.flags)?;
            answer(label, 0, [0; 8])
        }
        // A memory file, as Linux's memfd_create (ADR 0614).
        process::MEMORY_FILE => {
            let a = process::MemoryFileArgs::decode(args)?;
            let domain = crate::user::domain::to_charge(user, a.domain)?;
            crate::fs::shm::memory_file(user, a.name, a.to, a.flags, domain)?;
            answer(label, 0, [0; 8])
        }
        process::WATCH_FILE => {
            let a = process::WatchFileArgs::decode(args)?;
            crate::fs::watch_file::make(user, a.to, a.flags)?;
            answer(label, 0, [0; 8])
        }
        process::SOCKET_PAIR => {
            let a = process::SocketPairArgs::decode(args)?;
            crate::fs::socket::make_pair(user, a.first, a.second, a.flags)?;
            answer(label, 0, [0; 8])
        }
        process::SOCKET => {
            let a = process::SocketArgs::decode(args)?;
            crate::fs::socket::make(user, a.to, a.flags)?;
            answer(label, 0, [0; 8])
        }
        process::DATAGRAM_SOCKET => {
            let a = process::DatagramSocketArgs::decode(args)?;
            crate::fs::socket::make_datagram(user, a.to, a.flags)?;
            answer(label, 0, [0; 8])
        }
        process::DATAGRAM_PAIR => {
            let a = process::DatagramPairArgs::decode(args)?;
            crate::fs::socket::make_datagram_pair(user, a.first, a.second, a.flags)?;
            answer(label, 0, [0; 8])
        }
        process::EVENT_QUEUE => {
            let a = process::EventQueueArgs::decode(args)?;
            crate::user::queue::make_in(user, a.to, a.flags)?;
            answer(label, 0, [0; 8])
        }
        process::POLL => poll_method(user, target, args),
        process::CLOCK => {
            let a = process::ClockArgs::decode(args)?;
            let ns = clock(user, a.clock)?;
            answer(label, process::ClockResults::WORDS, process::ClockResults { ns }.encode())
        }
        process::CPU_TIME => {
            let a = process::CpuTimeArgs::decode(args)?;
            let ns = cpu_time(user, a.id, a.process)?;
            answer(label, process::CpuTimeResults::WORDS, process::CpuTimeResults { ns }.encode())
        }
        process::SLOTS_USED => slots_used(me, label, args),
        process::GROW => {
            let a = process::GrowArgs::decode(args)?;
            let slots = me.grow(a.slots)?;
            answer(label, process::GrowResults::WORDS, process::GrowResults { slots }.encode())
        }
        process::EXIT_THREAD => {
            let a = process::ExitThreadArgs::decode(args)?;
            Ok(Answer::Exit(a.code))
        }
        process::EXIT_THREAD_WAKING => {
            let a = process::ExitThreadWakingArgs::decode(args)?;
            Ok(Answer::ExitWaking(a.code, a.word))
        }
        process::SET_THREAD_POINTER => {
            let a = process::SetThreadPointerArgs::decode(args)?;
            if a.base >= radix_abi::address_space::USER_TOP {
                return Err(Kernel::InvalidArgument.status(0));
            }
            sched::current().ok_or(error(Kernel::Gone))?.set_thread_pointer(a.base);
            answer(label, 0, [0; 8])
        }
        process::SET_THREAD_NAME => {
            let a = process::SetThreadNameArgs::decode(args)?;
            let thread = own_thread(me, a.thread)?;
            if a.name.len > process::NAME_MAX {
                return Err(error(Kernel::OutOfRange));
            }
            let len = a.name.len as usize;
            let mut bytes = [0u8; process::NAME_MAX as usize];
            if !radix_ipc::range::user_bytes(a.name.address, a.name.len)
                || !Arch::copy_from_user(&mut bytes[..len], a.name.address)
            {
                return Err(error(Kernel::BadAddress));
            }
            let name = core::str::from_utf8(&bytes[..len])
                .map_err(|_| Kernel::InvalidArgument.status(0))?;
            thread.set_name(Name::new(name));
            answer(label, 0, [0; 8])
        }
        process::THREAD_NAME => {
            let a = process::ThreadNameArgs::decode(args)?;
            let name = own_thread(me, a.thread)?.name();
            let name = name.as_str().as_bytes();
            let length = name.len() as u64;
            if length > a.buffer.len {
                return Err(error(Kernel::OutOfRange));
            }
            if !radix_ipc::range::user_bytes(a.buffer.address, length)
                || !Arch::copy_to_user(a.buffer.address, name)
            {
                return Err(error(Kernel::BadAddress));
            }
            answer(
                label,
                process::ThreadNameResults::WORDS,
                process::ThreadNameResults { length }.encode(),
            )
        }
        process::THREAD_ID => {
            process::ThreadIdArgs::decode(args)?;
            let thread = sched::current().map_or(0, |me| me.id());
            answer(
                label,
                process::ThreadIdResults::WORDS,
                process::ThreadIdResults { thread }.encode(),
            )
        }
        // The kernel's own files (ADR 0613).
        process::EVENT_COUNTER => {
            let a = process::EventCounterArgs::decode(args)?;
            crate::fs::counter::make(user, a.to, a.initial, a.flags)?;
            answer(label, 0, [0; 8])
        }
        process::TIMER_FILE => {
            let a = process::TimerFileArgs::decode(args)?;
            crate::fs::timer_file::make(user, a.to, a.clock, a.flags)?;
            answer(label, 0, [0; 8])
        }
        process::SIGNAL_FILE => {
            let a = process::SignalFileArgs::decode(args)?;
            crate::fs::signal_file::make(user, a.to, a.mask, a.flags)?;
            answer(label, 0, [0; 8])
        }
        process::PROCESS_FILE => {
            let a = process::ProcessFileArgs::decode(args)?;
            crate::fs::process_file::make(user, a.pid, a.to, a.flags)?;
            answer(label, 0, [0; 8])
        }
        process::FORWARDED_CALL => {
            let a = process::ForwardedCallArgs::decode(args)?;
            super::linux::forward::claim(user, a.to)?;
            answer(label, 0, [0; 8])
        }
        process::MAKE_NUMBER_SPACE => {
            let a = process::MakeNumberSpaceArgs::decode(args)?;
            numbers::make_in(user, a.to)?;
            answer(label, 0, [0; 8])
        }
        process::MAKE_HOST_NAME => {
            let a = process::MakeHostNameArgs::decode(args)?;
            crate::user::host::make_in(user, &a)?;
            answer(label, 0, [0; 8])
        }
        process::CONFINE => {
            let a = process::ConfineArgs::decode(args)?;
            me.confine(
                a.flags.contains(ConfineFlags::KEEP_CODE),
                a.flags.contains(ConfineFlags::KEEP_SOCKETS),
            )?;
            answer(label, 0, [0; 8])
        }
        process::ADOPT_ORPHANS => {
            let a = process::AdoptOrphansArgs::decode(args)?;
            let (was, _) = orphan_settings(me, |reaper, _| *reaper = a.adopt)?;
            let results = process::AdoptOrphansResults { was };
            answer(label, process::AdoptOrphansResults::WORDS, results.encode())
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}

/// What [`wait_child`] found: none if `pid` is 0 (a `NO_HANG` wait with
/// nothing to report).
#[derive(Clone, Copy, Debug, Default)]
pub struct Waited {
    /// The child's machine number.
    pub pid: u64,
    /// Its number as the waiter sees it, 0 for none: read before a child
    /// that is reaped lets its numbers go, as it may as the wait returns
    /// (ADR 0631), so the Linux table reads it here rather than after.
    pub seen: u64,
    /// Its wait status.
    pub status: u32,
    /// Its CPU time in user mode.
    pub user_ns: u64,
    /// Its CPU time in the kernel.
    pub system_ns: u64,
}

/// `wait`: waits for a child of `me` that `pid` names to change as
/// `flags` asks. The Linux table's `wait4` and `waitid` call it directly,
/// for the number the waiter sees.
#[inline(never)]
pub fn wait_child(me: &ProcessRef, pid: i64, flags: ChildWaitFlags) -> Result<Waited> {
    let for_ = WaitFor {
        stopped: flags.contains(ChildWaitFlags::STOPPED),
        continued: flags.contains(ChildWaitFlags::CONTINUED),
        no_reap: flags.contains(ChildWaitFlags::NO_REAP),
        skip_ended: flags.contains(ChildWaitFlags::SKIP_ENDED),
    };
    if pid == i64::MIN {
        return Err(Kernel::InvalidArgument.status(0));
    }
    loop {
        let seen = me.child_events.load(Ordering::Acquire);
        let found = with_tree(|tree| -> Result<Found<ProcessRef>> {
            join(tree, me)?;
            let group = tree.get(me.number()).map_or(0, |m| m.group);
            let found = tree.wait(me.number(), Which::from_wait(pid, group), for_);
            if let Found::Child { reaped: Some(reaped), .. } = &found {
                keep_names(tree, reaped, true);
            }
            Ok(found)
        })?;
        match found {
            Found::Child { pid, status, times, reaped } => {
                if reaped.is_some() {
                    let mut posix = me.posix.lock();
                    posix.children_ns.0 += times.0;
                    posix.children_ns.1 += times.1;
                }
                if let Some(process) = &reaped {
                    process.reaped();
                }
                // Before the reaped child goes: the last reference lets
                // its numbers go.
                let seen = numbers::seen_by(me, pid).unwrap_or(0);
                drop(reaped);
                let (user_ns, system_ns) = (times.0, times.1.saturating_sub(times.0));
                return Ok(Waited { pid, seen, status, user_ns, system_ns });
            }
            Found::NoChild => return Err(error(Kernel::NoChild)),
            Found::NotYet if flags.contains(ChildWaitFlags::NO_HANG) => {
                return Ok(Waited::default());
            }
            Found::NotYet => {}
        }
        wait::wait_until(child_key(me), "wait", || {
            me.child_events.load(Ordering::Acquire) != seen || sched::interrupted()
        });
        if sched::interrupted() {
            return Err(signal::interrupted(signal::Restart::Always));
        }
    }
}

/// `kill`: sends `signal` to the processes `pid` names, as `me` may,
/// carrying `info`. A `sigqueue` signal (SI_QUEUE) for which there is no
/// room fails with would_block.
#[inline(never)]
fn kill(me: &ProcessRef, pid: i64, sig: u32, info: Info) -> Result<()> {
    if sig > SIGNALS || pid == i64::MIN {
        return Err(Kernel::InvalidArgument.status(1));
    }
    // A signal to the caller itself, as raise(3) and abort(3) send: it may
    // always signal itself, and is no zombie while it runs, so the tree,
    // whose lock every process shares, has nothing to add.
    if pid > 0 && pid.unsigned_abs() == me.number() {
        if sig != 0
            && !shielded(me, me, sig)
            && signal::send_process(me, sig, info) == signal::Sent::Full
            && info.code == radix_posix::signal::SI_QUEUE
        {
            return Err(error(Kernel::WouldBlock));
        }
        return Ok(());
    }
    // The first target is kept here, the others in the heap: most kills
    // name one process.
    let mut first: Option<ProcessRef> = None;
    let mut others: Vec<ProcessRef, Kmalloc> = Vec::new_in(kmalloc());
    let (count, allowed) = with_tree(|tree| -> Result<(usize, usize)> {
        join(tree, me)?;
        let tree = &*tree;
        let sender = me.number();
        let group = tree.get(sender).map_or(0, |m| m.group);
        let mut allowed = 0;
        let mut failed = false;
        let mut count = 0;
        tree.targets(sender, group, pid, &mut |member| {
            // From inside a number space, -1 reaches only the processes it
            // has numbers for, past its process 1, as on Linux.
            if pid == -1
                && me.in_space()
                && numbers::seen_by(me, member.pid).is_none_or(|number| number <= 1)
            {
                return;
            }
            count += 1;
            // In a user map, SIGCONT reaches every process of the sender's
            // session, as on Linux, where a shell's job may have become
            // another user.
            let lets = |one: &ProcessRef, other: &ProcessRef, same_session| {
                enclosure_lets(one, other)
                    && (sig == SIGCONT && same_session
                        || users::may_reach(one, other, Reach::Signal))
            };
            if !tree.may_signal(sender, member.pid, same_user, in_domain, lets) {
                return;
            }
            allowed += 1;
            // A zombie counts as signalled, and nothing happens to it.
            if matches!(member.life, radix_posix::tree::Life::Zombie { .. }) {
                return;
            }
            if shielded(me, &member.handle, sig) {
                return;
            }
            if first.is_none() {
                first = Some(member.handle.clone());
                return;
            }
            if others.try_reserve(1).is_err() {
                failed = true;
                return;
            }
            // Room was reserved above.
            let _ = others.push_within_capacity(member.handle.clone());
        });
        if failed {
            return Err(error(Kernel::NoMemory));
        }
        Ok((count, allowed))
    })?;
    if count == 0 {
        return Err(error(Kernel::NoSuchProcess));
    }
    if allowed == 0 {
        return Err(error(Kernel::NotPermitted));
    }
    if sig == 0 {
        return Ok(());
    }
    let mut full = false;
    for target in first.iter().chain(&others) {
        full |= signal::send_process(target, sig, info) == signal::Sent::Full;
    }
    if full && info.code == radix_posix::signal::SI_QUEUE {
        return Err(error(Kernel::WouldBlock));
    }
    Ok(())
}

/// `clock`: reads `clock`, for `user`'s thread, as its number space has
/// the monotonic and boot time clocks (ADR 0956).
fn clock(user: &UserRef, clock: ClockKind) -> Result<u64> {
    Ok(match clock {
        ClockKind::Realtime | ClockKind::RealtimeCoarse => {
            <Arch as radix_hal::Timer>::wall_clock_ns().unwrap_or(0)
        }
        ClockKind::Monotonic | ClockKind::MonotonicRaw | ClockKind::MonotonicCoarse => {
            user.process.clock_offsets().to_process(clock, sched::now_ns())
        }
        ClockKind::Boottime => {
            user.process.clock_offsets().to_process(clock, crate::sleep::boot_ns())
        }
        ClockKind::Process => cpu_ns(&user.process),
        ClockKind::Thread => sched::current().map_or(0, |me| me.runtime_ns()),
    })
}

/// `cpu_time`: the CPU time of thread `id` of `user`'s process, or with
/// `process`, of process `id` (0: the caller's own thread or process).
fn cpu_time(user: &UserRef, id: u64, process: bool) -> Result<u64> {
    let me = &user.process;
    if !process {
        return Ok(own_thread(me, id)?.runtime_ns());
    }
    if id == 0 || id == me.number() {
        return Ok(cpu_ns(me));
    }
    sees(me, id)?;
    let target = with_tree(|tree| -> Result<ProcessRef> {
        join(tree, me)?;
        find(tree, id).ok_or(error(Kernel::NoSuchProcess))
    })?;
    finds(me, &target)?;
    Ok(cpu_ns(&target))
}

/// Whether `owner` is the process `me` or one of its threads, the only
/// owners a confined process gives a file: the signals that a file sends its
/// owner would reach anyone else's process as `kill` does.
fn owns_as(me: &ProcessObject, owner: Owner) -> bool {
    match owner.kind {
        OwnerKind::Process => owner.id == me.number(),
        OwnerKind::Group => false,
        OwnerKind::Thread => find_thread(me, owner.id).is_some(),
    }
}

/// Whether `owner`, a description's owner, is still there: a thread,
/// process or process group that has ended no longer is, and one with
/// number 0 is none, which needs nothing. A process counts until it is
/// waited for, as the tree holds it, and a group while it has a member, of
/// those that [`finds`] does not keep `user`'s process from.
pub fn owner_lives(user: &UserRef, owner: Owner) -> Result<bool> {
    if owner.id == 0 {
        return Ok(true);
    }
    let me = &user.process;
    if me.confinement().confined() && !owns_as(me, owner) {
        return Ok(false);
    }
    match owner.kind {
        OwnerKind::Process => with_tree(|tree| {
            join(tree, me)?;
            Ok(tree.get(owner.id).is_some_and(|member| finds(me, &member.handle).is_ok()))
        }),
        // Not by `kill`'s lookup of a negative number: -1 names every
        // process there, not group 1.
        OwnerKind::Group => with_tree(|tree| {
            join(tree, me)?;
            let mut group = tree.members().filter(|member| member.group == owner.id);
            Ok(group.any(|member| finds(me, &member.handle).is_ok()))
        }),
        OwnerKind::Thread => match priority::thread_named(user, owner.id) {
            Ok(_) => Ok(true),
            Err(status) if status == error(Kernel::NoSuchProcess) => Ok(false),
            Err(status) => Err(status),
        },
    }
}

/// The slots a program started by `exec` or forked finds itself in.
pub(super) const OWN_SLOTS: [u32; 3] =
    [startup::SLOT_THREAD, startup::SLOT_SPACE, startup::SLOT_PROCESS];
