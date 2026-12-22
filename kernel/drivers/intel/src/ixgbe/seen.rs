// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A link that only tending can find out, as asking takes waiting: what was
//! seen last is kept here, where the card and its jack, which are apart,
//! both reach it.

use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use radix_nic::Link;

/// More ports of this kind than a machine has.
const PORTS: usize = 32;

/// Each port's speed in megabits a second, 0 while its link is down.
static MBPS: [AtomicU32; PORTS] = [const { AtomicU32::new(0) }; PORTS];
static NEXT: AtomicUsize = AtomicUsize::new(0);

/// One port's place.
#[derive(Clone, Copy)]
pub(super) struct Seen(usize);

impl Seen {
    /// A place for a port being set up, its link down.
    pub fn new() -> Seen {
        let at = NEXT.fetch_add(1, Ordering::Relaxed) % PORTS;
        MBPS[at].store(0, Ordering::Relaxed);
        Seen(at)
    }

    pub fn set(self, mbps: u32) {
        MBPS[self.0].store(mbps, Ordering::Relaxed);
    }

    pub fn link(self) -> Link {
        let mbps = MBPS[self.0].load(Ordering::Relaxed);
        Link { up: mbps > 0, mbps, full_duplex: mbps > 0 }
    }
}
