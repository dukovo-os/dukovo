// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The process tree: which process is whose child, which process group and
//! session each is in, and what each has to tell its parent's `wait`.
//!
//! Every process a POSIX program can name is a [`Member`], found by its
//! number. A member's parent is the process that forked it (or ran `exec`
//! on it, for a process made with `process.create`), or none: a process
//! the kernel or a loader started, or one whose parent ended before it.
//! A process with no parent is never waited for, so when it ends it is
//! reaped at once: its parent's part falls to the kernel, which is Spark's
//! auto-reaping as the root of the tree. So a member that has ended (a
//! zombie) always has a parent that is alive. A member whose parent ends
//! goes to the nearest ancestor that adopts orphans (a subreaper, Linux's
//! PR_SET_CHILD_SUBREAPER), or has none. In a number space (ADR 0631),
//! the search stays in the space, and an orphan with no subreaper there
//! goes to the space's process 1, as Linux's PID namespaces give a
//! namespace's orphans to its init.
//!
//! A process group is named by its leader's number and a session by its
//! leader's; both live as long as any member is in them, the leader or
//! not. These invariants hold after every operation, and the property
//! tests check them:
//!
//! - numbers are unique;
//! - a member's parent, if it has one, is a member that has not ended;
//! - every member of a process group is in the same session;
//! - a session leader leads its own process group.
//!
//! The tree holds a handle of the caller's for each member (the kernel's
//! process object), and gives it back when the member goes.

use alloc::vec::Vec;
use core::alloc::Allocator;

use crate::status::{CONTINUED, Ended};

/// Where a member is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Life {
    /// Running, or waiting.
    Alive,
    /// Stopped by a signal, until SIGCONT.
    Stopped,
    /// Ended, until its parent waits for it.
    Zombie {
        /// How.
        ended: Ended,
        /// The CPU time it used, in user mode and in all, in nanoseconds.
        times: (u64, u64),
    },
}

/// What a member has to tell its parent's `wait` besides its end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// It stopped with this signal, and `wait` has not said so yet.
    pub stopped: Option<u32>,
    /// It continued, and `wait` has not said so yet.
    pub continued: bool,
}

/// A process in the tree.
#[derive(Clone, Debug)]
pub struct Member<T> {
    /// Its number.
    pub pid: u64,
    /// Its parent's number, or 0 for none.
    pub parent: u64,
    /// Its process group.
    pub group: u64,
    /// Its session.
    pub session: u64,
    /// Whether it has run `exec` since it was forked, after which its
    /// parent may no longer move it to another process group.
    pub execed: bool,
    /// Where it is in its life.
    pub life: Life,
    /// What its parent's `wait` has yet to hear.
    pub report: Report,
    /// Whether it adopts the orphans of its descendants (a subreaper).
    pub subreaper: bool,
    /// The signal it gets when its parent ends, 0 for none (Linux's
    /// PR_SET_PDEATHSIG).
    pub parent_death: u32,
    /// The number of its number space's process 1, itself for that
    /// process, 0 in the machine's space (ADR 0631).
    pub space_first: u64,
    /// The caller's handle.
    pub handle: T,
}

/// Which children `wait` waits for, as its `pid` argument names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    /// Any child.
    Any,
    /// The child with this number.
    Pid(u64),
    /// Any child in this process group.
    Group(u64),
}

impl Which {
    /// What `pid` names, for a caller in process group `group`: -1 any
    /// child, 0 any in the caller's process group, a negative number any
    /// in that process group, a positive one that child.
    pub const fn from_wait(pid: i64, group: u64) -> Which {
        match pid {
            -1 => Which::Any,
            0 => Which::Group(group),
            p if p < 0 => Which::Group(p.unsigned_abs()),
            p => Which::Pid(p as u64),
        }
    }
}

/// What `wait` may report besides children that have ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WaitFor {
    /// Children that have stopped.
    pub stopped: bool,
    /// Children that have continued.
    pub continued: bool,
    /// Leave the child as it is, to be waited for again.
    pub no_reap: bool,
    /// Leave out children that have ended: POSIX's `waitid` without
    /// WEXITED.
    pub skip_ended: bool,
}

/// What `wait` found.
#[derive(Debug, PartialEq, Eq)]
pub enum Found<T> {
    /// A child to report: its number, wait status and CPU times, and its
    /// handle if it was reaped (it had ended, and `no_reap` was not
    /// asked).
    Child {
        /// Its number.
        pid: u64,
        /// Its wait status.
        status: u32,
        /// The CPU time it used, in user mode and in all (zero unless it
        /// ended).
        times: (u64, u64),
        /// Its handle, if it left the tree.
        reaped: Option<T>,
    },
    /// Children that could be reported later, but none to report now.
    NotYet,
    /// No child the call could wait for.
    NoChild,
}

/// Whether the members [`Tree::exit`] hands an ended member to reap it at
/// once, not waiting for it: SIGCHLD's action ignores it, or has
/// SA_NOCLDWAIT.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reaps {
    /// The ending member's parent.
    pub parent: bool,
    /// The subreaper that adopts its children.
    pub reaper: bool,
}

/// Whom a member's end is for, from [`Tree::exit`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Exit {
    /// Its parent, if it has one.
    pub parent: Option<u64>,
    /// A subreaper that adopted children of it that had ended, to tell as
    /// their parent would be: the subreaper, the first such child, and how
    /// it ended.
    pub adopted: Option<(u64, u64, Ended)>,
}

/// Why a change to the tree was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeError {
    /// No member has the number.
    NoSuchProcess,
    /// The caller may not do that (EPERM).
    NotPermitted,
    /// The caller's child has run `exec` (EACCES).
    Execed,
    /// An argument makes no sense (EINVAL).
    Invalid,
    /// No memory for another member.
    NoMemory,
    /// A member has that number already.
    Exists,
}

/// The process tree.
pub struct Tree<T, A: Allocator> {
    members: Vec<Member<T>, A>,
}

impl<T: Clone, A: Allocator> Tree<T, A> {
    /// An empty tree whose memory comes from `alloc`.
    pub fn new(alloc: A) -> Self {
        Tree { members: Vec::new_in(alloc) }
    }

    /// How many members.
    pub fn len(&self) -> usize {
        self.members.len()
    }

    /// Whether it has no member.
    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    /// Every member.
    pub fn members(&self) -> impl Iterator<Item = &Member<T>> {
        self.members.iter()
    }

    fn index(&self, pid: u64) -> Option<usize> {
        self.members.iter().position(|m| m.pid == pid)
    }

    /// The member numbered `pid`.
    pub fn get(&self, pid: u64) -> Option<&Member<T>> {
        self.members.iter().find(|m| m.pid == pid)
    }

    /// The member numbered `pid`, to change what the tree does not check
    /// (`execed`, `report`).
    pub fn get_mut(&mut self, pid: u64) -> Option<&mut Member<T>> {
        self.members.iter_mut().find(|m| m.pid == pid)
    }

    /// Makes room for one more member, so that [`Tree::insert`] cannot
    /// fail for want of memory.
    pub fn reserve(&mut self) -> Result<(), TreeError> {
        self.members.try_reserve(1).map_err(|_| TreeError::NoMemory)
    }

    /// Adds a process that has no parent, as the leader of a new session
    /// and process group: one the kernel or a loader started, when it
    /// first does something that needs the tree.
    pub fn insert_root(&mut self, pid: u64, handle: T) -> Result<(), TreeError> {
        self.insert(Member {
            pid,
            parent: 0,
            group: pid,
            session: pid,
            execed: false,
            life: Life::Alive,
            report: Report::default(),
            subreaper: false,
            parent_death: 0,
            space_first: 0,
            handle,
        })
    }

    /// Adds `pid` as a child of `parent`, in its process group and
    /// session, and in its number space until [`Tree::set_space`] says
    /// otherwise: a forked process, or one that `exec` started for it.
    pub fn insert_child(&mut self, pid: u64, parent: u64, handle: T) -> Result<(), TreeError> {
        self.insert_child_beside(pid, parent, parent, handle)
    }

    /// Adds `pid` as a child of `parent`, as [`Tree::insert_child`] does,
    /// but in the process group and session of `beside`: one started for
    /// that process by another.
    pub fn insert_child_beside(
        &mut self,
        pid: u64,
        parent: u64,
        beside: u64,
        handle: T,
    ) -> Result<(), TreeError> {
        let lives = |pid: u64| {
            self.get(pid)
                .filter(|m| matches!(m.life, Life::Alive | Life::Stopped))
                .ok_or(TreeError::NoSuchProcess)
        };
        let space_first = lives(parent)?.space_first;
        let beside = lives(beside)?;
        let (group, session) = (beside.group, beside.session);
        self.insert(Member {
            pid,
            parent,
            group,
            session,
            execed: false,
            life: Life::Alive,
            report: Report::default(),
            subreaper: false,
            parent_death: 0,
            space_first,
            handle,
        })
    }

    /// Notes that member `pid` is in the number space whose process 1 is
    /// `first` (itself for that process, 0 for the machine's space): one
    /// put in a space before it ran, whose parent is outside it.
    pub fn set_space(&mut self, pid: u64, first: u64) {
        if let Some(member) = self.get_mut(pid) {
            member.space_first = first;
        }
    }

    fn insert(&mut self, member: Member<T>) -> Result<(), TreeError> {
        if self.get(member.pid).is_some() {
            return Err(TreeError::Exists);
        }
        self.reserve()?;
        // Room was reserved above.
        let _ = self.members.push_within_capacity(member);
        Ok(())
    }

    /// Member `pid` has ended, `ended`, having used `times` of CPU time.
    /// It becomes a zombie for its parent to wait for, or leaves the tree
    /// at once if it has no parent, or its parent does not wait for
    /// children (`reaps.parent`, from SIGCHLD's action). Its children go
    /// to the nearest subreaper above it ([`Tree::reaper`]); with none,
    /// they lose their parent and those of them that had ended leave the
    /// tree, as do those a subreaper that does not wait (`reaps.reaper`)
    /// adopts. Says whom to tell; the handles of the members that left go
    /// to `gone`, which the caller drops.
    pub fn exit(
        &mut self,
        pid: u64,
        ended: Ended,
        times: (u64, u64),
        reaps: Reaps,
        gone: &mut dyn FnMut(T),
    ) -> Exit {
        let Some(index) = self.index(pid) else { return Exit::default() };
        let parent = self.members[index].parent;
        let space_first = self.members[index].space_first;
        let member = &mut self.members[index];
        member.life = Life::Zombie { ended, times };
        member.report = Report::default();
        let reaper = self.reaper_in(parent, space_first);
        let mut adopted = None;
        let mut i = 0;
        while i < self.members.len() {
            let child = &mut self.members[i];
            if child.parent == pid {
                child.parent = reaper;
                if let Life::Zombie { ended, .. } = child.life {
                    if reaper == 0 || reaps.reaper {
                        gone(self.members.swap_remove(i).handle);
                        continue;
                    }
                    adopted.get_or_insert((reaper, child.pid, ended));
                }
            }
            i += 1;
        }
        if (parent == 0 || reaps.parent)
            && let Some(index) = self.index(pid)
        {
            gone(self.members.swap_remove(index).handle);
        }
        Exit { parent: (parent != 0).then_some(parent), adopted }
    }

    /// The member that adopts the orphans of a child of `from` in
    /// `from`'s number space: as [`Tree::reaper_in`] finds it.
    pub fn reaper(&self, from: u64) -> u64 {
        self.reaper_in(from, self.get(from).map_or(0, |member| member.space_first))
    }

    /// The member that adopts the orphans of member `pid` when it ends, as
    /// [`Tree::exit`] gives them: as [`Tree::reaper_in`] finds it, from its
    /// parent, in its own number space.
    pub fn orphans_go_to(&self, pid: u64) -> u64 {
        self.get(pid).map_or(0, |member| self.reaper_in(member.parent, member.space_first))
    }

    /// The member that adopts orphans of the number space whose process 1
    /// is `space_first` (0 for the machine's), from `from` up: `from` if it
    /// is a subreaper that has not ended, or the nearest such ancestor of
    /// it in that space; else the space's process 1 if it has not ended,
    /// as Linux gives a namespace's orphans to its init; 0 for none.
    pub fn reaper_in(&self, from: u64, space_first: u64) -> u64 {
        let alive = |member: &Member<T>| !matches!(member.life, Life::Zombie { .. });
        let mut at = from;
        // Each step goes up, and the tree has no cycles: at most one step
        // for each member.
        for _ in 0..=self.members.len() {
            let Some(member) = self.get(at) else { break };
            // A subreaper outside the space does not reach into it.
            if member.space_first != space_first {
                break;
            }
            if member.subreaper && alive(member) {
                return at;
            }
            at = member.parent;
        }
        match self.get(space_first) {
            Some(first) if space_first != 0 && alive(first) => space_first,
            _ => 0,
        }
    }

    /// The members the end of process 1 of a number space ends, and hands
    /// to `each`: those of the space whose process 1 is `first`, and those
    /// `below` says are in a space below it, but `first` and members that
    /// have ended. Returns how many there were. The caller sends them
    /// SIGKILL once it has let go of the tree, as sending one may end a
    /// process.
    pub fn end_space(
        &self,
        first: u64,
        below: impl Fn(&Member<T>) -> bool,
        each: &mut dyn FnMut(&Member<T>),
    ) -> usize {
        let mut count = 0;
        for member in &self.members {
            if member.pid != first
                && !matches!(member.life, Life::Zombie { .. })
                && ((first != 0 && member.space_first == first) || below(member))
            {
                each(member);
                count += 1;
            }
        }
        count
    }

    /// Takes member `pid` out of the tree whatever it is doing: for a
    /// process that goes before it ends, such as one a failed `fork` made.
    /// Its children lose their parent as in [`Tree::exit`].
    pub fn remove(&mut self, pid: u64, gone: &mut dyn FnMut(T)) {
        let reaps = Reaps { parent: true, reaper: false };
        let _ = self.exit(pid, Ended::Exited(0), (0, 0), reaps, gone);
    }

    /// Looks for a child of `caller` that `which` names and has something
    /// to report: an end (unless `skip_ended`), or with `for_` a stop or a
    /// continue. An ended child is reaped unless `no_reap`.
    pub fn wait(&mut self, caller: u64, which: Which, for_: WaitFor) -> Found<T> {
        let mut any = false;
        let mut found = None;
        for (index, member) in self.members.iter().enumerate() {
            let named = member.parent == caller
                && match which {
                    Which::Any => true,
                    Which::Pid(pid) => member.pid == pid,
                    Which::Group(group) => member.group == group,
                };
            if !named {
                continue;
            }
            any = true;
            let ready = match member.life {
                Life::Zombie { .. } => !for_.skip_ended,
                _ => {
                    (for_.stopped && member.report.stopped.is_some())
                        || (for_.continued && member.report.continued)
                }
            };
            if ready {
                found = Some(index);
                break;
            }
        }
        let Some(index) = found else {
            return if any { Found::NotYet } else { Found::NoChild };
        };
        let member = &mut self.members[index];
        let pid = member.pid;
        match member.life {
            Life::Zombie { ended, times } => {
                let reaped =
                    if for_.no_reap { None } else { Some(self.members.swap_remove(index).handle) };
                Found::Child { pid, status: ended.status(), times, reaped }
            }
            _ => {
                let status = match member.report.stopped {
                    Some(signal) if for_.stopped => {
                        if !for_.no_reap {
                            member.report.stopped = None;
                        }
                        crate::status::stopped(signal)
                    }
                    _ => {
                        if !for_.no_reap {
                            member.report.continued = false;
                        }
                        CONTINUED
                    }
                };
                Found::Child { pid, status, times: (0, 0), reaped: None }
            }
        }
    }

    /// Member `pid` stopped with `signal`: its parent's `wait` hears of it.
    /// Returns its parent, if it has one.
    pub fn stopped(&mut self, pid: u64, signal: u32) -> Option<u64> {
        let member = self.get_mut(pid)?;
        if member.life != Life::Alive {
            return None;
        }
        member.life = Life::Stopped;
        member.report = Report { stopped: Some(signal), continued: false };
        (member.parent != 0).then_some(member.parent)
    }

    /// Member `pid` continued after a stop: its parent's `wait` hears of
    /// it. Returns its parent, if it has one, or `None` if it was not
    /// stopped.
    pub fn continued(&mut self, pid: u64) -> Option<u64> {
        let member = self.get_mut(pid)?;
        if member.life != Life::Stopped {
            return None;
        }
        member.life = Life::Alive;
        member.report = Report { stopped: None, continued: true };
        (member.parent != 0).then_some(member.parent)
    }

    /// Whether `sender` may send signals to `target`: itself, a process
    /// below it in the tree, or one that `same_user` says acts for the same
    /// user as it, in its session (ADR 0214) or, as `in_domain` says, in its
    /// resource domain (ADR 0526), given their handles. Any but itself only
    /// if `lets` allows it too, which is asked with whether the two are in
    /// one session: the user maps they are in may tell apart users who are
    /// one person outside, and a domain may be enclosed (ADR 1481).
    pub fn may_signal(
        &self,
        sender: u64,
        target: u64,
        same_user: impl Fn(&T, &T) -> bool,
        in_domain: impl Fn(&T, &T) -> bool,
        lets: impl Fn(&T, &T, bool) -> bool,
    ) -> bool {
        if sender == target {
            return true;
        }
        let (Some(from), Some(to)) = (self.get(sender), self.get(target)) else {
            return false;
        };
        let (one, other) = (&from.handle, &to.handle);
        let same_session = from.session == to.session;
        let reaches = (same_user(one, other) && (same_session || in_domain(one, other)))
            || self.is_below(sender, to);
        reaches && lets(one, other, same_session)
    }

    /// Whether `sender` may trace `target`: itself, which the caller turns
    /// away for its own reasons, or a process below it in the tree, as
    /// Linux's Yama has it at level 1 (ADR 0214).
    pub fn may_trace(&self, sender: u64, target: u64) -> bool {
        sender == target || self.get(target).is_some_and(|to| self.is_below(sender, to))
    }

    /// Whether `member` is below `above` in the tree.
    fn is_below(&self, above: u64, member: &Member<T>) -> bool {
        // Up from it, at most as many steps as there are members.
        let mut at = member.parent;
        for _ in 0..self.members.len() {
            if at == 0 {
                break;
            }
            if at == above {
                return true;
            }
            at = self.get(at).map_or(0, |m| m.parent);
        }
        false
    }

    /// The members `kill`'s `pid` names, for a sender numbered `sender` in
    /// process group `group`: a positive number that process, 0 the
    /// sender's process group, -1 every member but the sender and process
    /// 1 (as Linux leaves init out), another negative number that process
    /// group. Gives each one's number and handle to `each`; returns how
    /// many there were.
    pub fn targets(
        &self,
        sender: u64,
        group: u64,
        pid: i64,
        each: &mut dyn FnMut(&Member<T>),
    ) -> usize {
        let mut count = 0;
        for member in &self.members {
            let named = match pid {
                -1 => member.pid != sender && member.pid != 1,
                0 => member.group == group,
                p if p < 0 => member.group == p.unsigned_abs(),
                p => member.pid == p as u64,
            };
            if named {
                each(member);
                count += 1;
            }
        }
        count
    }

    /// `setpgid`: `caller` puts `pid` (0: itself), itself or a child of
    /// its that has not run `exec`, in process group `group` (0: a new one
    /// numbered after `pid`), which must already be one of the caller's
    /// session unless it is that new one, with a member that `lets` allows
    /// the caller to reach, given their handles: a group is stopped as one
    /// at its terminal. A session leader stays where it is.
    pub fn set_group(
        &mut self,
        caller: u64,
        pid: u64,
        group: u64,
        lets: impl Fn(&T, &T) -> bool,
    ) -> Result<(), TreeError> {
        let pid = if pid == 0 { caller } else { pid };
        let group = if group == 0 { pid } else { group };
        let me = self.get(caller).ok_or(TreeError::NoSuchProcess)?;
        let session = me.session;
        let target = self.get(pid).ok_or(TreeError::NoSuchProcess)?;
        if pid != caller {
            if target.parent != caller {
                return Err(TreeError::NoSuchProcess);
            }
            if target.session != session {
                return Err(TreeError::NotPermitted);
            }
            if target.execed {
                return Err(TreeError::Execed);
            }
        }
        if matches!(target.life, Life::Zombie { .. }) {
            return Err(TreeError::NoSuchProcess);
        }
        if target.session == pid {
            return Err(TreeError::NotPermitted);
        }
        let joins =
            |m: &Member<T>| m.group == group && m.session == session && lets(&me.handle, &m.handle);
        if group != pid && !self.members.iter().any(joins) {
            return Err(TreeError::NotPermitted);
        }
        if let Some(target) = self.get_mut(pid) {
            target.group = group;
        }
        Ok(())
    }

    /// `setsid`: `caller` leaves its session for a new one, of which it
    /// leads the only process group. Refused if it leads a process group
    /// already (so that the group would not span two sessions).
    pub fn new_session(&mut self, caller: u64) -> Result<u64, TreeError> {
        if self.members.iter().any(|m| m.group == caller) {
            return Err(TreeError::NotPermitted);
        }
        let me = self.get_mut(caller).ok_or(TreeError::NoSuchProcess)?;
        me.group = caller;
        me.session = caller;
        Ok(caller)
    }

    /// Whether process `pid`, not in the tree, may join it in process
    /// group `group` of session `session`, as a restore puts a process
    /// back, and the invariants hold after: a session's leader leads its
    /// own group and never leaves the session; and a group is in one
    /// session, its members' and that of the process it is named for,
    /// which `setsid` keeps in the session while the group lives. Members
    /// in group or session `pid` are in those it names for itself.
    pub fn fits(&self, pid: u64, group: u64, session: u64) -> bool {
        if session == pid && group != pid {
            return false;
        }
        let named_for = |id: u64| self.get(id).filter(|_| id != pid);
        let group_fits =
            self.members.iter().filter(|m| m.group == group).all(|m| m.session == session)
                && named_for(group).is_none_or(|leader| leader.session == session);
        let session_fits = named_for(session)
            .is_none_or(|leader| leader.session == session && leader.group == session);
        let own_fit = self.members.iter().all(|m| {
            (m.group != pid || m.session == session) && (m.session != pid || session == pid)
        });
        group_fits && session_fits && own_fit
    }

    /// Whether process group `group` is orphaned: no member of it has a
    /// parent in another process group of the same session, so no shell
    /// is left to continue it.
    pub fn orphaned(&self, group: u64) -> bool {
        !self
            .members
            .iter()
            .filter(|m| m.group == group && !matches!(m.life, Life::Zombie { .. }))
            .any(|m| {
                self.get(m.parent)
                    .is_some_and(|parent| parent.group != group && parent.session == m.session)
            })
    }

    /// Whether any member of process group `group` is stopped.
    pub fn has_stopped(&self, group: u64) -> bool {
        self.members.iter().any(|m| m.group == group && m.life == Life::Stopped)
    }

    /// Whether a member, live or not, is in process group or session
    /// `id`: whether a number space holds the number of a reaped leader
    /// (`numbers::Numbers::hold`).
    pub fn names_group_or_session(&self, id: u64) -> bool {
        self.members.iter().any(|m| m.group == id || m.session == id)
    }

    /// Whether any live member is in process group `group`.
    pub fn group_exists(&self, group: u64) -> bool {
        self.members.iter().any(|m| m.group == group && !matches!(m.life, Life::Zombie { .. }))
    }

    /// Checks the invariants the module describes, for the tests.
    pub fn check(&self) -> Result<(), &'static str> {
        for (i, member) in self.members.iter().enumerate() {
            if self.members[i + 1..].iter().any(|m| m.pid == member.pid) {
                return Err("two members have the same number");
            }
            if member.parent != 0 {
                match self.get(member.parent) {
                    Some(parent) if !matches!(parent.life, Life::Zombie { .. }) => {}
                    _ => return Err("a member's parent is gone or has ended"),
                }
            }
            let mixed =
                self.members.iter().any(|m| m.group == member.group && m.session != member.session);
            if mixed {
                return Err("a process group spans two sessions");
            }
            if member.session == member.pid && member.group != member.pid {
                return Err("a session leader is not its own group's leader");
            }
        }
        Ok(())
    }
}
