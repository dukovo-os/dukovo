// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! LLDP on the machine's cards (ADR 0678): the frames each heard from what
//! it is plugged into, which `/kernel/class/net/<name>/lldp` gives, and the
//! machine's own, which netd(8) writes and each card's thread sends every
//! [`SAY_NS`], from the time its link is up.
//!
//! Each card has its own, whether it is a bond's or a bridge's port or
//! none's: that is how the two ends of each cable are told.

use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

use radix_mm::{Kmalloc, bytes};
use radix_net::lldp::{self, FRAME, Heard, NEIGHBORS};
use radix_sync::Mutex;

use super::links::{self, LinkError};
use super::{Interface, MAX_INTERFACES, kmalloc, numbered};
use crate::sched;

/// How often a card says who the machine is, as the standard has it.
const SAY_NS: u64 = 30_000_000_000;
/// How long until a card whose link was down, or that had no room, tries
/// again.
const AGAIN_NS: u64 = 1_000_000_000;

/// What a card heard, and what it says.
struct Talk {
    heard: Heard<Vec<u8, Kmalloc>>,
    /// The frame, empty if it says nothing.
    says: Vec<u8, Kmalloc>,
}

/// Each card's: `None` for `lo`, for an interface that is no card, and where
/// there was no memory for it. Taken with a stack's lock held, or alone.
static TALKS: [Mutex<Option<Talk>>; MAX_INTERFACES] = [const { Mutex::new(None) }; MAX_INTERFACES];
/// When each is to say it next, `u64::MAX` if it says nothing.
static NEXT: [AtomicU64; MAX_INTERFACES] = [const { AtomicU64::new(u64::MAX) }; MAX_INTERFACES];

/// Has the card of `interface`, a new one, keep what it hears, if there is
/// the memory for it.
pub fn add_card(interface: &Interface) {
    let mut says = Vec::new_in(kmalloc());
    if says.try_reserve_exact(FRAME).is_ok()
        && let Ok(room) = bytes::zeroed(NEIGHBORS * FRAME, kmalloc())
    {
        *TALKS[interface.number].lock() = Some(Talk { heard: Heard::new(room), says });
    }
}

/// Keeps `frame`, which interface `number` received, if it is LLDP's:
/// whether it is, and goes no further.
pub fn hear(number: usize, frame: &[u8]) -> bool {
    let is_lldp = lldp::is_lldp(frame);
    if is_lldp && let Some(talk) = TALKS[number].lock().as_mut() {
        talk.heard.hear(frame, sched::now_ns());
    }
    is_lldp
}

/// Calls `f` with each frame that interface `number` heard and how many
/// seconds ago.
pub fn heard(
    number: usize,
    mut f: impl FnMut(u64, &[u8]) -> core::fmt::Result,
) -> core::fmt::Result {
    let now = sched::now_ns();
    let Some(talk) = TALKS.get(number).map(Mutex::lock) else { return Ok(()) };
    let frames = talk.iter().flat_map(|talk| talk.heard.frames());
    for (at, frame) in frames {
        f(now.saturating_sub(at) / 1_000_000_000, frame)?;
    }
    Ok(())
}

/// Has the card of interface `number` say `data` at once and every half a
/// minute from now on, or nothing if that is empty.
///
/// # Errors
///
/// NoDevice; NotSupported for an interface that is no card; NoMemory if it
/// has no memory for it. `data` is at most what a frame holds.
pub fn announce(number: usize, data: &[u8]) -> Result<(), LinkError> {
    let interface = numbered(number).filter(|it| !it.gone()).ok_or(LinkError::NoDevice)?;
    if interface.is_loopback() || links::role(number).is_some() {
        return Err(LinkError::NotSupported);
    }
    let mac = interface.stack.lock().mac().ok_or(LinkError::NotSupported)?.0;
    let mut next = u64::MAX;
    {
        let mut talk = TALKS[number].lock();
        let says = &mut talk.as_mut().ok_or(LinkError::NoMemory)?.says;
        says.clear();
        if !data.is_empty() {
            let header = lldp::header(mac);
            // There is room for the longest frame.
            for part in [&header[..], data] {
                bytes::extend(says, part).map_err(|_| LinkError::NoMemory)?;
            }
            next = 0;
        }
    }
    NEXT[number].store(next, Ordering::Relaxed);
    interface.wake();
    Ok(())
}

/// Says what the card of `interface` is to, if it is time: for its thread,
/// at each turn, which holds no lock.
pub fn say(interface: &Interface) {
    let now = sched::now_ns();
    let next = &NEXT[interface.number];
    let due = next.load(Ordering::Relaxed);
    if now < due {
        return;
    }
    let mut stack = interface.stack.lock();
    let is_up = stack.link().wire().is_none_or(|wire| wire.up);
    let talk = TALKS[interface.number].lock();
    let says = talk.as_ref().map_or(&[][..], |talk| &talk.says);
    let sent = is_up && !says.is_empty() && stack.send_frame(says);
    let after = if sent { SAY_NS } else { AGAIN_NS };
    // Unless it was told of something else meanwhile.
    let _ = next.compare_exchange(due, now + after, Ordering::Relaxed, Ordering::Relaxed);
}
