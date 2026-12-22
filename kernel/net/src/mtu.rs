// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How long a packet each of a machine's interfaces takes, its MTU, when
//! some of them are above others (ADR 0676).
//!
//! An interface has the MTU it was told, or else the usual one: a card's
//! own, and for one above others as much as they take. One above others
//! never has more than they do, whatever it was told, as a longer frame of
//! its would be lost beneath it: a VLAN no more than its parent, a bridge no
//! more than the least of its ports. When those beneath get a longer one, so
//! does it, up to what it was told. A bond is one interface with several
//! cards: it has an MTU that each of them takes, and they all have it.

/// The least MTU an interface can have: the least that IPv6 works with.
pub const LEAST: u32 = 1280;
/// The MTU of an interface that was told nothing: Ethernet's.
pub const USUAL: u32 = 1500;

/// What the MTU of an interface goes by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beneath {
    /// Its card, or the program at the other end of a tunnel.
    Own {
        /// The most it takes.
        most: u32,
        /// What it has until it is told another.
        usual: u32,
    },
    /// The interface a VLAN is on, by number.
    Parent(usize),
    /// A bridge's ports, a bit for each number.
    Ports(u32),
    /// The bond that this is a port of, by number, whose own goes by its
    /// ports' cards: they all have its MTU, whatever each was told.
    Bond(usize),
}

/// The MTUs of `N` interfaces, at most 32, by number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mtus<const N: usize> {
    told: [Option<u32>; N],
    now: [u32; N],
}

impl<const N: usize> Mtus<N> {
    /// Every interface with the usual one, until [`Mtus::settle`].
    pub const fn new() -> Mtus<N> {
        const { assert!(N <= 32) };
        Mtus { told: [None; N], now: [USUAL; N] }
    }

    /// Interface `number`'s.
    pub fn now(&self, number: usize) -> u32 {
        self.now.get(number).copied().unwrap_or(USUAL)
    }

    /// What interface `number` was told, if it was.
    pub fn told(&self, number: usize) -> Option<u32> {
        self.told.get(number).copied().flatten()
    }

    /// The most that interface `number` can be told, with `beneath` it. A
    /// bridge without ports has the usual one.
    pub fn most(&self, beneath: Beneath) -> u32 {
        match beneath {
            Beneath::Own { most, .. } => most,
            Beneath::Parent(above) | Beneath::Bond(above) => self.now(above),
            Beneath::Ports(ports) => (0..N)
                .filter(|port| ports & (1 << port) != 0)
                .map(|port| self.now[port])
                .min()
                .unwrap_or(USUAL),
        }
    }

    /// Has interface `number` have `mtu` from the next [`Mtus::settle`] on,
    /// or as much as it would without being told, for `None`. False, and
    /// nothing changes, if it is not from [`LEAST`] to `most`.
    pub fn tell(&mut self, number: usize, mtu: Option<u32>, most: u32) -> bool {
        let fits = mtu.is_none_or(|mtu| (LEAST..=most).contains(&mtu));
        if let Some(told) = self.told.get_mut(number).filter(|_| fits) {
            *told = mtu;
        }
        fits
    }

    /// Gives every interface the MTU it is to have, where `beneath` says
    /// what each one's goes by, or `None` for one whose MTU stays: a bit for
    /// each that changed.
    pub fn settle(&mut self, beneath: impl Fn(usize) -> Option<Beneath>) -> u32 {
        let before = self.now;
        // One pass for each interface that may be above the one before, and
        // no more, should some be above themselves.
        for _ in 0..N {
            let last = self.now;
            for number in 0..N {
                let Some(beneath) = beneath(number) else { continue };
                let most = self.most(beneath);
                let usual = if let Beneath::Own { usual, .. } = beneath { usual } else { most };
                let told = self.told[number].filter(|_| !matches!(beneath, Beneath::Bond(_)));
                self.now[number] = told.unwrap_or(usual).min(most).max(LEAST);
            }
            if self.now == last {
                break;
            }
        }
        (0..N).filter(|&n| self.now[n] != before[n]).fold(0, |all, n| all | 1 << n)
    }
}

impl<const N: usize> Default for Mtus<N> {
    fn default() -> Mtus<N> {
        Mtus::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{Beneath, Mtus};

    /// Cards 1 and 2, VLAN 3 on card 1, bridge 4 of the VLAN and card 2, and
    /// VLAN 5 on the bridge.
    fn beneath(number: usize) -> Option<Beneath> {
        match number {
            1 => Some(Beneath::Own { most: 9216, usual: 1500 }),
            2 => Some(Beneath::Own { most: 9710, usual: 1460 }),
            3 => Some(Beneath::Parent(1)),
            4 => Some(Beneath::Ports(1 << 2 | 1 << 3)),
            5 => Some(Beneath::Parent(4)),
            _ => None,
        }
    }

    fn told(mtus: &mut Mtus<8>, number: usize, mtu: Option<u32>) -> (u32, [u32; 5]) {
        let most = mtus.most(beneath(number).unwrap());
        assert!(mtus.tell(number, mtu, most));
        let changed = mtus.settle(beneath);
        (changed, [1, 2, 3, 4, 5].map(|number| mtus.now(number)))
    }

    #[test]
    fn those_above_have_no_more_than_those_beneath() {
        let mut mtus = Mtus::<8>::new();
        assert_eq!(mtus.settle(beneath), 1 << 2 | 1 << 4 | 1 << 5);
        assert_eq!(
            told(&mut mtus, 1, Some(9000)),
            (1 << 1 | 1 << 3, [9000, 1460, 9000, 1460, 1460])
        );
        // The bridge and the VLAN on it follow the least of its ports.
        assert_eq!(told(&mut mtus, 2, Some(9710)).1, [9000, 9710, 9000, 9000, 9000]);
        assert_eq!(told(&mut mtus, 3, Some(4000)).1, [9000, 9710, 4000, 4000, 4000]);
        assert_eq!(told(&mut mtus, 5, Some(1400)).1, [9000, 9710, 4000, 4000, 1400]);
        // One that was told more than it can have now gets it back later.
        assert_eq!(told(&mut mtus, 1, Some(1280)).1, [1280, 9710, 1280, 1280, 1280]);
        assert_eq!(told(&mut mtus, 1, Some(9216)).1, [9216, 9710, 4000, 4000, 1400]);
        for (number, mtu) in [(3, 9216), (5, 9216), (2, 1460), (1, 1500)] {
            let _ = told(&mut mtus, number, None);
            assert_eq!(mtus.told(number), None);
            assert_eq!(mtus.now(number), mtu);
        }
        assert_eq!([1, 2, 3, 4, 5].map(|number| mtus.now(number)), [1500, 1460, 1500, 1460, 1460]);
        assert_eq!(mtus.settle(beneath), 0);
    }

    #[test]
    fn one_out_of_range_is_refused() {
        let mut mtus = Mtus::<8>::new();
        mtus.settle(beneath);
        for (number, mtu) in [(1, 1279), (1, 9217), (3, 1501), (4, 1461), (5, 0)] {
            assert!(!mtus.tell(number, Some(mtu), mtus.most(beneath(number).unwrap())), "{number}");
            assert_eq!(mtus.told(number), None);
        }
        assert_eq!(mtus.settle(beneath), 0);
    }

    #[test]
    fn a_bridge_without_ports_has_the_usual_one() {
        let mut mtus = Mtus::<2>::new();
        assert_eq!(mtus.settle(|_| Some(Beneath::Ports(0))), 0);
        assert_eq!(mtus.now(1), 1500);
    }

    #[test]
    fn a_bonds_ports_have_its_own() {
        // Cards 1 and 2 are bond 3's.
        let joined = |number| match number {
            1 | 2 => Some(Beneath::Bond(3)),
            3 => Some(Beneath::Own { most: 9216, usual: 1460 }),
            _ => None,
        };
        let mut mtus = Mtus::<4>::new();
        assert!(mtus.tell(1, Some(1400), 9216));
        mtus.settle(joined);
        assert_eq!([1, 2, 3].map(|number| mtus.now(number)), [1460; 3]);
        assert!(mtus.tell(3, Some(9000), 9216));
        assert_eq!(mtus.settle(joined), 1 << 1 | 1 << 2 | 1 << 3);
        assert_eq!([1, 2, 3].map(|number| mtus.now(number)), [9000; 3]);
        // Out of it, each has what it was told before.
        mtus.settle(|number| (number < 3).then_some(Beneath::Own { most: 9216, usual: 1500 }));
        assert_eq!([1, 2].map(|number| mtus.now(number)), [1400, 1500]);
    }

    #[test]
    fn some_above_one_another_in_a_ring_settle() {
        let mut mtus = Mtus::<2>::new();
        let ring = |number| Some(Beneath::Parent(1 - number));
        assert!(mtus.tell(0, Some(1400), 1500));
        assert_eq!(mtus.settle(ring), 3);
        assert_eq!((mtus.now(0), mtus.now(1)), (1400, 1400));
    }
}
