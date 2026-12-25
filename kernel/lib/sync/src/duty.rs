// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Work that one thread does and others wait for, as the lock checker sees
//! it.

use core::marker::PhantomData;
use core::panic::Location;

use crate::hooks::{self, Acquire, LockKind, LockSite};

/// Work that one thread does and others wait for: a disk's requests, say,
/// which the disk's own thread carries out.
///
/// A thread that waits for the work while it holds a lock the worker takes on
/// the way waits for good, as with two locks taken in both orders, but no
/// lock is there for the lock checker to see. This stands for one, as Linux's
/// `lock_map_acquire` does: the worker is [`Duty::on`] duty while others
/// depend on it, and whoever waits says so ([`Duty::awaited`]). The checker
/// then reports the two orders on the first run that has both, however seldom
/// they meet. Nothing is locked, and with the checker off each costs a load.
pub struct Duty {
    site: LockSite,
}

/// A thread is on duty until this is dropped ([`Duty::on`]).
pub struct OnDuty<'a> {
    duty: &'a Duty,
    /// The checker keeps what a thread holds with the thread.
    _this_thread: PhantomData<*const ()>,
}

impl Duty {
    /// A duty, whose class for the checker is this line of code.
    #[expect(clippy::new_without_default, reason = "each names the line that makes it")]
    #[track_caller]
    pub const fn new() -> Duty {
        Duty { site: LockSite::here() }
    }

    /// The running thread does the work from now on, until the guard goes:
    /// what it waits for meanwhile, those who wait for the work wait for too.
    /// It lets the guard go while it has nothing to do and waits to be asked.
    #[track_caller]
    pub fn on(&self) -> OnDuty<'_> {
        self.acquire(hooks::caller());
        OnDuty { duty: self, _this_thread: PhantomData }
    }

    /// The running thread is about to wait for the work.
    #[track_caller]
    pub fn awaited(&self) {
        self.acquire(hooks::caller());
        self.release();
    }

    fn acquire(&self, at: &'static Location<'static>) {
        if let Some(hooks) = hooks::checking(hooks::active()) {
            let (site, addr) = (&self.site, self.addr());
            let kind = LockKind::Mutex;
            hooks.lock_acquire(Acquire { site, addr, kind, subclass: 0, at, trylock: false });
        }
    }

    fn release(&self) {
        if let Some(hooks) = hooks::checking(hooks::active()) {
            hooks.lock_release(&self.site, self.addr());
        }
    }

    fn addr(&self) -> usize {
        core::ptr::from_ref(self) as usize
    }
}

impl Drop for OnDuty<'_> {
    fn drop(&mut self) {
        self.duty.release();
    }
}
