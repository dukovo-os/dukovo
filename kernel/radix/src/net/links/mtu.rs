// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The MTUs of the machine's interfaces (ADR 0676): how long a packet each
//! takes, which a program with the control right sets, and which follow
//! those of the interfaces beneath ([`radix_net::mtu`]).
//!
//! What each is to be is kept with the links, under their lock, and given
//! to the stacks after it, which their own locks are taken for. A stack is
//! given what the links say as it is given, so that of two changes at once
//! the later stands on every stack.

use radix_klog::{info, warn};
use radix_net::mtu::{Beneath, USUAL};
use radix_net::{LARGE, Longer};

use super::{LinkError, MAX_INTERFACES, Role, STATE, State, lan};
use crate::net::{Interface, forever, numbered};

impl State {
    /// What the MTU of interface `number` goes by: `None` for `lo` and for
    /// one that is not there.
    fn beneath(&self, number: usize) -> Option<Beneath> {
        let ports = |bridge| {
            (0..MAX_INTERFACES)
                .filter(|&port| self.master[port] == Some(bridge))
                .fold(0, |all, port| all | 1 << port)
        };
        // A bond has one that every port's card takes, and they all have it.
        let bond = || {
            let cards = (0..MAX_INTERFACES).filter(|&port| self.master[port] == Some(number));
            let own = cards.filter_map(|port| match self.own_mtu[port] {
                Some(Beneath::Own { most, usual }) => Some((most, usual)),
                _ => None,
            });
            let least = own.reduce(|(a, b), (c, d)| (a.min(c), b.min(d)));
            let (most, usual) = least.unwrap_or((USUAL, USUAL));
            Beneath::Own { most, usual }
        };
        if let Some(bond) = self.bond_of(number) {
            return Some(Beneath::Bond(bond));
        }
        match self.roles.get(number)? {
            Some(Role::Bond) => Some(bond()),
            Some(Role::Vlan { parent, .. }) => Some(Beneath::Parent(*parent)),
            Some(Role::Bridge) => Some(Beneath::Ports(ports(number))),
            Some(Role::Tunnel) | None => self.own_mtu[number],
        }
    }

    /// As [`State::beneath`], if interface `number` can be told an MTU.
    fn can_tell(&self, number: usize) -> Option<Beneath> {
        self.beneath(number).filter(|beneath| !matches!(beneath, Beneath::Bond(_)))
    }
}

/// Interface `number`'s MTU, as it is to be.
pub fn mtu(number: usize) -> usize {
    STATE.lock().mtus.now(number) as usize
}

/// The most that interface `number`'s MTU can be told to be now: `None` for
/// `lo`, whose stays as it is, and a bond's port, which has the bond's.
pub fn mtu_most(number: usize) -> Option<u32> {
    let state = STATE.lock();
    state.can_tell(number).map(|beneath| state.mtus.most(beneath))
}

/// Notes what the card of `interface`, a new one, says of its MTU, and gives
/// it that.
pub fn add_card(interface: &Interface) {
    let own = interface.stack.lock().link().mtus();
    STATE.lock().own_mtu[interface.number] = Some(own);
    settle();
}

/// Has interface `number` have the MTU `mtu`, or as much as it would without
/// being told, for `None`; those above it follow.
///
/// # Errors
///
/// NoDevice; NotSupported for `lo` and a bond's port; Mtu for one out of range; NoMemory for
/// the longer buffers, and nothing changes.
pub fn set_mtu(number: usize, mtu: Option<u32>) -> Result<(), LinkError> {
    let interface = numbered(number).filter(|it| !it.gone()).ok_or(LinkError::NoDevice)?;
    let was = {
        let mut state = STATE.lock();
        let beneath = state.can_tell(number).ok_or(LinkError::NotSupported)?;
        let (most, was) = (state.mtus.most(beneath), state.mtus.told(number));
        if !state.mtus.tell(number, mtu, most) {
            return Err(LinkError::Mtu);
        }
        was
    };
    if !settle() {
        // The buffers were long enough for what it had.
        STATE.lock().mtus.tell(number, was, u32::MAX);
        settle();
        return Err(LinkError::NoMemory);
    }
    info!("Net: {} has the MTU {}", interface.name, self::mtu(number));
    crate::net::changed();
    Ok(())
}

/// Gives every interface the MTU it is to have, after one was made, joined,
/// taken away or told of another: false if there was no memory for one's
/// longer buffers, which keeps the one it had.
pub fn settle() -> bool {
    let changed = {
        let mut state = STATE.lock();
        let mut mtus = state.mtus;
        let changed = mtus.settle(|number| state.beneath(number));
        state.mtus = mtus;
        changed
    };
    if changed == 0 {
        return true;
    }
    let mut all = true;
    for number in (0..MAX_INTERFACES).filter(|number| changed & (1 << number) != 0) {
        if let Some(interface) = numbered(number)
            && !give(interface)
        {
            warn!("Net: no memory for longer packets on {}", interface.name);
            all = false;
        }
    }
    lan::settle_ports();
    all
}

/// Gives `interface`'s card and stack the MTU it is to have: false without
/// the memory for its buffers.
fn give(interface: &Interface) -> bool {
    loop {
        let shorter = interface.stack.lock().shorter(mtu(interface.number));
        // Made with no lock held, and at least twice as long as those they
        // take the place of, which are not given back: all of them together
        // are no longer than the longest twice.
        let make = |short: bool| {
            let needed = mtu(interface.number) + radix_nic::BESIDES;
            let len = needed.next_power_of_two().min(LARGE).max(needed);
            if short { forever(len).map(Some) } else { Some(None) }
        };
        let Some((frame, ahead)) = make(shorter.frame).zip(make(shorter.ahead)) else {
            return false;
        };
        let mut stack = interface.stack.lock();
        let mtu = mtu(interface.number);
        if !stack.set_mtu(mtu, Longer { frame, ahead }) {
            // Told of a longer one meanwhile.
            continue;
        }
        if let Err(err) = stack.link().set_mtu(mtu) {
            warn!("Net: {}'s card does not take packets of {mtu} bytes: {err}", interface.name);
        }
        return true;
    }
}
