// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Login sessions (Phase 22, radix-process(2)'s `new_login`,
//! `join_login` and `signal_login`, ADRs 1121 and 1139): which sign-in
//! each process came from.
//!
//! A login session is a number and a kind. Every process has one, a
//! service's being none: a child `fork` makes and a process made for
//! another take their maker's, and no process changes its own. Only the
//! holder of the domain `people` names one, which is authd, as it is
//! authd that starts people's sessions (ADR 0630): it gives the first
//! process of a sign-in a session of its own, numbered with that
//! process's number, which is never used again while the machine runs,
//! and puts the other processes it starts for that sign-in in it. Either
//! is done before the process first runs, and it never changes after,
//! so it is read without a lock. The same holder may signal every process
//! of a session, which it may not do by `kill` once they are no longer
//! below it, as after authd started again.
//!
//! authd also starts an app for the program that asked for it, which it
//! tells the kernel with `start_beside` (ADR 1098), as only that holder
//! may: the app starts in the asker's process group and session, at its
//! terminal, while the process tree says who started it.
//!
//! What reads it: `/processes/<n>/status`'s `login:` line, and a Unix
//! socket's peer report (radix-file(2)'s `socket_peer`), by which the
//! graphical session's services tell whether a client is in the session
//! they serve. The `login-sessions` boot test covers both calls.

use radix_abi::errors::Kernel;
use radix_abi::process::{
    JoinLoginArgs, LoginKind, NewLoginArgs, NewLoginResults, SignalLoginArgs, SignalLoginResults,
    StartBesideArgs,
};
use radix_cap::{ObjectKind, Rights, SlotRef};

use super::methods::{Answer, answer};
use super::objects::{self, Object};
use super::posix;
use super::process::ProcessRef;
use super::{Result, UserRef, cap_error, error};
use crate::{caps, domains};

/// A process's login session: its number, 0 for none, and its kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Login {
    pub number: u64,
    pub kind: LoginKind,
}

impl Login {
    /// No login session: a service's, or the kernel's own.
    pub const NONE: Login = Login { number: 0, kind: LoginKind::None };

    /// It in one word, as a process keeps it: the number above the kind's
    /// byte. Process numbers stay far below 2^56.
    pub const fn pack(self) -> u64 {
        (self.number << 8) | self.kind.raw() as u64
    }

    /// What [`Login::pack`] made.
    pub const fn unpack(word: u64) -> Login {
        let kind = match LoginKind::from_raw(word as u8) {
            Some(kind) => kind,
            None => LoginKind::None,
        };
        Login { number: word >> 8, kind }
    }
}

/// NEW_LOGIN: gives a process the caller made, which has not run, a login
/// session of its own.
#[inline(never)]
pub fn new_login(user: &UserRef, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = NewLoginArgs::decode(args)?;
    names_logins(user, a.logins)?;
    let process = process_in(user, a.process)?;
    if a.kind == LoginKind::None {
        return Err(error(Kernel::InvalidArgument));
    }
    let login = Login { number: process.number(), kind: a.kind };
    if !process.set_login(login) {
        return Err(error(Kernel::Busy));
    }
    let results = NewLoginResults { number: login.number };
    answer(label, NewLoginResults::WORDS, results.encode())
}

/// JOIN_LOGIN: puts a process the caller made, which has not run, in a
/// login session a live process is in.
#[inline(never)]
pub fn join_login(user: &UserRef, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = JoinLoginArgs::decode(args)?;
    names_logins(user, a.logins)?;
    let process = process_in(user, a.process)?;
    let login = posix::live_login(a.number).ok_or(error(Kernel::InvalidArgument))?;
    if !process.set_login(login) {
        return Err(error(Kernel::Busy));
    }
    answer(label, 0, [0; 8])
}

/// SIGNAL_LOGIN: sends a signal to every live process in a login session,
/// whoever runs it.
#[inline(never)]
pub fn signal_login(user: &UserRef, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = SignalLoginArgs::decode(args)?;
    names_logins(user, a.logins)?;
    if a.number == 0 {
        return Err(error(Kernel::InvalidArgument));
    }
    let count = posix::signal_login(&user.process, a.number, a.signal)?;
    let results = SignalLoginResults { count };
    answer(label, SignalLoginResults::WORDS, results.encode())
}

/// START_BESIDE: has a process the caller made, which has not run, start
/// beside another, as a child that one forked would.
#[inline(never)]
pub fn start_beside(user: &UserRef, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = StartBesideArgs::decode(args)?;
    names_logins(user, a.logins)?;
    let process = process_in(user, a.process)?;
    if a.pid == 0 {
        return Err(error(Kernel::InvalidArgument));
    }
    // One that starts meanwhile starts without it: only its maker, which
    // is the caller, starts it.
    if !process.not_started() {
        return Err(error(Kernel::Busy));
    }
    process.posix.lock().beside = a.pid;
    answer(label, 0, [0; 8])
}

/// Whether the caller's slot `slot` holds the domain `people` with the
/// write right, which is what names login sessions.
///
/// # Errors
///
/// What looking the capability up gives, and not_permitted for any other
/// domain.
fn names_logins(user: &UserRef, slot: u32) -> Result<()> {
    let domain =
        caps::domain_at(SlotRef::new(user.cspace, slot), Rights::WRITE).map_err(cap_error)?;
    if !domains::is_people(&domain) {
        return Err(error(Kernel::NotPermitted));
    }
    Ok(())
}

/// The process in the caller's slot `slot`, with the control right.
pub(super) fn process_in(user: &UserRef, slot: u32) -> Result<ProcessRef> {
    let (_, Object::Process(process)) =
        objects::lookup(user.cspace, slot, ObjectKind::Process, Rights::CONTROL)?
    else {
        return Err(error(Kernel::Gone));
    };
    Ok(process)
}
