// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Connections whose buffers grow with their speed (ADR 0679).
//!
//! A program's own call gives its connection a longer buffer, when the
//! connection says that it waits for one: the caller has the time, and
//! holds the socket's lock, which its leases are under. The socket is noted
//! then, and the reclaim thread, which looks once a second, has those that
//! are quiet give the longer buffers back: after a minute, or after a
//! second when memory, or the share of it for these, is short.

use alloc::sync::Weak;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering};

use radix_mm::{Flags, HEAP, Kmalloc};
use radix_net::Buffer;
use radix_sync::Mutex;

use super::{InetSocket, Leases, Part, State};
use crate::net::memory;
use crate::sched;

/// How long a connection that got no longer buffer waits before it asks
/// for one again.
const AGAIN_NS: u64 = 1_000_000_000;

/// How long a connection is quiet before it gives its longer buffers back,
/// and when memory is short.
const QUIET_NS: u64 = 60_000_000_000;
const QUIET_SHORT_NS: u64 = 1_000_000_000;

/// How many of the reclaim thread's looks, one a second, come before one
/// at the noted sockets when memory is not short.
const LOOKS: u32 = 30;

/// The sockets whose connections have longer buffers.
static NOTED: Mutex<Vec<Weak<InetSocket, Kmalloc>, Kmalloc>> =
    Mutex::new(Vec::new_in(HEAP.with(Flags::MAY_SLEEP)));

impl Part {
    /// Gives its connection a buffer twice as long for what goes by `way`:
    /// false if there is none to be had, and none to ask for in a while.
    pub(super) fn grow(&mut self, way: Buffer) -> bool {
        let Leases::Tcp(leases) = &mut self.leases else { return false };
        let now = sched::now_ns();
        if now < self.grows_at_ns {
            return false;
        }
        let grown = memory::grow_tcp(&self.interface.stack, self.handle, leases, way);
        if !grown {
            self.grows_at_ns = now.saturating_add(AGAIN_NS);
        }
        grown
    }
}

impl InetSocket {
    /// Notes it, once `state` has a connection with longer buffers.
    pub(super) fn note_grown(&self, state: &mut State) {
        if state.noted {
            return;
        }
        let Some(me) = self.me.get() else { return };
        let mut noted = NOTED.lock();
        // One that cannot be noted keeps its buffers until it closes.
        state.noted =
            noted.try_reserve(1).is_ok() && noted.push_within_capacity(me.clone()).is_ok();
    }

    /// Has its connection give its longer buffers back if it was quiet for
    /// `quiet_ns`: whether it has any still.
    fn shorten(&self, quiet_ns: u64) -> bool {
        // One in a call is not quiet, and may wait for memory.
        let Some(mut state) = self.state.try_lock() else { return true };
        let now = sched::now_ns();
        let mut long = false;
        for part in &mut state.parts {
            if let Leases::Tcp(leases) = &mut part.leases
                && leases.is_long()
            {
                let stack = &part.interface.stack;
                memory::shorten_tcp(stack, part.handle, leases, (now, quiet_ns));
                long |= leases.is_long();
                // The other end hears of the shorter window.
                part.interface.kick();
            }
        }
        state.noted = long;
        long
    }
}

/// The reclaim thread's look, once a second, at the sockets with longer
/// buffers, whether memory is `short`. It ends early while somebody notes
/// one, who may wait for memory and so for this thread.
pub fn look(short: bool) {
    static LOOKED: AtomicU32 = AtomicU32::new(0);
    let quiet_ns = if short || memory::is_long_scarce() {
        QUIET_SHORT_NS
    } else if LOOKED.fetch_add(1, Ordering::Relaxed) % LOOKS == LOOKS - 1 {
        QUIET_NS
    } else {
        return;
    };
    // One at a time, from the last, without the lock: a socket noted
    // meanwhile comes after, and one taken off moves none not looked at.
    let Some(mut at) = NOTED.try_lock().map(|noted| noted.len()) else { return };
    while at > 0 {
        at -= 1;
        let Some(socket) = NOTED.try_lock().map(|noted| noted.get(at).cloned()) else { return };
        let Some(socket) = socket else { continue };
        let long = socket.upgrade().is_some_and(|socket| socket.shorten(quiet_ns));
        if !long {
            let Some(mut noted) = NOTED.try_lock() else { return };
            if noted.get(at).is_some_and(|other| other.ptr_eq(&socket)) {
                noted.swap_remove(at);
            }
        }
    }
}
