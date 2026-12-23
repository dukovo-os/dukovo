// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! LACP, between two bonds with a wire from each port to the other's.

use super::super::lacp::{ADDRESS, FRAME, Said, Side, answer_marker, state};
use super::*;

/// How often a bond is polled.
const STEP: u64 = 10_000_000;

/// Two bonds, or a bond and two switches, and the wires between them.
struct Wires {
    now: u64,
    bonds: Vec<Bond>,
    /// Each wire's ends: a bond and its port's number.
    wires: Vec<[(usize, usize); 2]>,
    /// The wires that lose every frame, with their links up.
    lost: BTreeSet<usize>,
    /// How many frames each wire carried, from its first end.
    carried: Vec<usize>,
}

impl Wires {
    /// Bonds that speak LACP, each with its MAC addresses, and `wires`
    /// between them.
    fn new(fast: bool, bonds: usize, wires: &[[(usize, usize); 2]]) -> Wires {
        let settings = Settings { mode: Mode::Lacp, fast, ..Settings::default() };
        let mut bonds: Vec<_> = (0..bonds).map(|_| Bond::new(settings, [0; 6], slots())).collect();
        for (bond, number) in wires.iter().flatten() {
            assert!(bonds[*bond].add(*number, [2, 0, 0, 0, *bond as u8, *number as u8], 0));
            bonds[*bond].link(*number, GIGABIT, 0);
        }
        let carried = vec![0; wires.len()];
        Wires { now: 0, bonds, wires: wires.to_vec(), lost: BTreeSet::new(), carried }
    }

    /// Lets `time` pass, with `check` looking at the bonds after each step.
    fn run(&mut self, time: u64, check: &mut dyn FnMut(&[Bond])) {
        let until = self.now + time;
        while self.now < until {
            self.now += STEP;
            for at in 0..self.bonds.len() {
                let ((), sent) = sent(|out| self.bonds[at].poll(self.now, out));
                for (number, frame) in sent {
                    self.carry((at, number), &frame);
                }
            }
            check(&self.bonds);
        }
    }

    /// Carries `frame` from an end of a wire to its other.
    fn carry(&mut self, from: (usize, usize), frame: &[u8]) {
        let wire = self.wires.iter().position(|ends| ends.contains(&from)).unwrap();
        let ends = self.wires[wire];
        self.carried[wire] += usize::from(ends[0] == from);
        let to = if ends[0] == from { ends[1] } else { ends[0] };
        if self.lost.contains(&wire) {
            return;
        }
        let bond = &mut self.bonds[to.0];
        let (verdict, sent) = sent(|out| bond.receive(to.1, frame, self.now, out));
        assert_eq!(verdict, Verdict::Drop);
        assert!(sent.is_empty());
    }

    /// Whether each of `numbers` of bond `at` sends and takes.
    fn uses(&self, at: usize, numbers: &[usize]) -> Vec<(bool, bool)> {
        let shown = numbers.iter().map(|number| self.bonds[at].shown(*number).unwrap());
        shown.map(|shown| (shown.sends, shown.takes)).collect()
    }
}

const BOTH: (bool, bool) = (true, true);
const NONE: (bool, bool) = (false, false);

/// Fails if a bond sends on a port that the other does not take from.
fn heard_by(wires: &[[(usize, usize); 2]]) -> impl FnMut(&[Bond]) {
    move |bonds| {
        for [a, b] in wires {
            let shown = |(bond, number): (usize, usize)| bonds[bond].shown(number).unwrap();
            for (one, other) in [(shown(*a), shown(*b)), (shown(*b), shown(*a))] {
                assert!(!one.sends || other.takes, "{one:?} {other:?}");
            }
        }
    }
}

#[test]
fn two_ends_agree_on_the_ports_between_them() {
    let wires = [[(0, ONE), (1, 1)], [(0, TWO), (1, 2)]];
    let mut both = Wires::new(true, 2, &wires);
    assert_eq!(both.bonds[0].wire(), Link::default());
    both.run(3 * SECOND, &mut heard_by(&wires));
    assert_eq!(both.uses(0, &[ONE, TWO]), [BOTH; 2]);
    assert_eq!(both.uses(1, &[1, 2]), [BOTH; 2]);
    assert_eq!(both.bonds[0].wire().mbps, 2_000);
    // Each knows the other.
    let partner = both.bonds[0].partner().unwrap();
    assert_eq!(partner.system, both.bonds[1].mac());
    let shown = both.bonds[0].shown(TWO).unwrap().lacp.unwrap();
    assert_eq!((shown.actor.port, shown.partner.port), (TWO as u16 + 1, 3));
    assert_eq!(shown.actor.key, shown.partner.key);
    let used = state::IN_SYNC | state::COLLECTING | state::DISTRIBUTING;
    assert_eq!(shown.actor.state & used, used);
    assert_eq!(shown.actor.state & (state::DEFAULTED | state::EXPIRED), 0);
    // Then each says so once a second.
    let before = both.carried.clone();
    both.run(60 * SECOND, &mut heard_by(&wires));
    for (before, after) in before.iter().zip(&both.carried) {
        assert!((58..=62).contains(&(after - before)), "{before} {after}");
    }
    assert_eq!(both.uses(0, &[ONE, TWO]), [BOTH; 2]);
    // One is taken away on one side: the other end sees it, and goes on
    // with the one that is left.
    both.bonds[1].link(1, Link::default(), both.now);
    both.bonds[0].link(ONE, Link::default(), both.now);
    both.run(SECOND, &mut heard_by(&wires));
    assert_eq!(both.uses(0, &[ONE, TWO]), [NONE, BOTH]);
    assert_eq!(both.bonds[0].wire(), GIGABIT);
    // It is back, and the other is used all the time.
    both.bonds[1].link(1, GIGABIT, both.now);
    both.bonds[0].link(ONE, GIGABIT, both.now);
    both.run(4 * SECOND, &mut |bonds| assert!(bonds[0].shown(TWO).unwrap().sends));
    assert_eq!(both.uses(0, &[ONE, TWO]), [BOTH; 2]);
}

#[test]
fn slow_partners_hear_every_half_minute() {
    let wires = [[(0, ONE), (1, 1)], [(0, TWO), (1, 2)]];
    let mut both = Wires::new(false, 2, &wires);
    both.run(5 * SECOND, &mut heard_by(&wires));
    assert_eq!(both.uses(0, &[ONE, TWO]), [BOTH; 2]);
    let before = both.carried[0];
    both.run(300 * SECOND, &mut heard_by(&wires));
    assert!((9..=11).contains(&(both.carried[0] - before)));
    // They are to be heard every second from now on.
    let fast = Settings { fast: true, ..both.bonds[0].settings() };
    both.bonds[0].set(fast, both.now);
    both.run(SECOND, &mut heard_by(&wires));
    assert_eq!(both.uses(0, &[ONE, TWO]), [BOTH; 2]);
    // A wire loses what goes over it, with its links up: it is left after
    // three seconds here, and the other end hears of it in a minute and a
    // half.
    both.lost.insert(0);
    both.run(3 * SECOND + 2 * STEP, &mut |_| ());
    assert_eq!(both.uses(0, &[ONE, TWO]), [NONE, BOTH]);
    assert_eq!(both.uses(1, &[1, 2]), [BOTH, BOTH]);
    both.run(90 * SECOND, &mut |_| ());
    assert_eq!(both.uses(1, &[1, 2]), [NONE, BOTH]);
    // It is whole again.
    both.lost.clear();
    both.run(35 * SECOND, &mut |_| ());
    assert_eq!(both.uses(0, &[ONE, TWO]), [BOTH; 2]);
    assert_eq!(both.uses(1, &[1, 2]), [BOTH; 2]);
}

#[test]
fn ports_to_a_second_switch_wait() {
    // Two ports to each of two switches.
    let wires = [[(0, 1), (1, 1)], [(0, 2), (1, 2)], [(0, 3), (2, 1)], [(0, 4), (2, 2)]];
    let mut all = Wires::new(true, 3, &wires);
    all.run(10 * SECOND, &mut heard_by(&wires));
    assert_eq!(all.uses(0, &[1, 2, 3, 4]), [BOTH, BOTH, NONE, NONE]);
    // The second switch is told not to send to them.
    assert_eq!(all.uses(2, &[1, 2]), [NONE, NONE]);
    let groups: Vec<_> = (1..5)
        .map(|number| all.bonds[0].shown(number).unwrap().lacp.unwrap().group.unwrap())
        .collect();
    assert!(groups[0] == groups[1] && groups[2] == groups[3] && groups[0] != groups[2]);
    // One port to the first is left, which is still used; then none, and
    // the second switch has its turn at once.
    for (number, uses) in [(1, [NONE, BOTH, NONE, NONE]), (2, [NONE, NONE, BOTH, BOTH])] {
        all.bonds[0].link(number, Link::default(), all.now);
        all.bonds[1].link(number, Link::default(), all.now);
        all.run(SECOND, &mut |_| ());
        assert_eq!(all.uses(0, &[1, 2, 3, 4]), uses);
    }
    // The first is back, and waits now.
    for number in [1, 2] {
        all.bonds[0].link(number, GIGABIT, all.now);
        all.bonds[1].link(number, GIGABIT, all.now);
    }
    all.run(10 * SECOND, &mut heard_by(&wires));
    assert_eq!(all.uses(0, &[1, 2, 3, 4]), [NONE, NONE, BOTH, BOTH]);
}

#[test]
fn links_of_another_speed_are_another_group() {
    let wires = [[(0, 1), (1, 1)], [(0, 2), (1, 2)], [(0, 3), (1, 3)]];
    let mut both = Wires::new(true, 2, &wires);
    for bond in &mut both.bonds {
        bond.link(3, Link { mbps: 10_000, ..GIGABIT }, 0);
    }
    both.run(5 * SECOND, &mut heard_by(&wires));
    // The one with the most bandwidth.
    assert_eq!(both.uses(0, &[1, 2, 3]), [NONE, NONE, BOTH]);
    assert_eq!(both.bonds[0].wire().mbps, 10_000);
}

#[test]
fn a_switch_that_does_not_speak_it_is_reached_by_one_port() {
    let wires = [[(0, ONE), (1, 1)], [(0, TWO), (1, 2)]];
    let mut both = Wires::new(true, 2, &wires);
    both.lost.extend([0, 1]);
    both.run(5 * SECOND + 2 * STEP, &mut |_| ());
    assert_eq!(both.uses(0, &[ONE, TWO]), [BOTH, NONE]);
    assert_eq!(both.bonds[0].partner(), None);
    let shown = both.bonds[0].shown(ONE).unwrap().lacp.unwrap();
    assert_ne!(shown.actor.state & state::DEFAULTED, 0);
    both.run(60 * SECOND, &mut |_| ());
    assert_eq!(both.uses(0, &[ONE, TWO]), [BOTH, NONE]);
    // It is set up for it: both ports are used.
    both.lost.clear();
    both.run(35 * SECOND, &mut |_| ());
    assert_eq!(both.uses(0, &[ONE, TWO]), [BOTH; 2]);
    assert!(both.bonds[0].partner().is_some());
}

#[test]
fn a_port_that_hears_its_own_bond_is_not_one_with_a_partner() {
    // A cable from one port to another, up before the switch answers.
    let wires = [[(0, ONE), (0, THREE)], [(0, TWO), (1, 2)]];
    let mut both = Wires::new(true, 2, &wires);
    both.lost.insert(1);
    both.run(10 * SECOND, &mut |_| ());
    assert_eq!(both.bonds[0].partner(), None);
    both.lost.clear();
    both.run(35 * SECOND, &mut |_| ());
    assert_eq!(both.uses(0, &[ONE, TWO, THREE]), [NONE, BOTH, NONE]);
    assert_eq!(both.bonds[0].partner().unwrap().system, both.bonds[1].mac());
}

#[test]
fn only_what_is_sent_to_a_ports_other_end_is_heard() {
    let wires = [[(0, ONE), (1, 1)], [(0, TWO), (1, 2)]];
    let mut both = Wires::new(true, 2, &wires);
    both.run(5 * SECOND, &mut |_| ());
    // Another machine's word, and a marker, to a port's own address and to
    // everyone: what a switch passes on.
    let mut marker = from_switch(0);
    marker[14..18].copy_from_slice(&[2, 1, 1, 16]);
    for to in [mac(ONE), both.bonds[0].mac(), ALL] {
        for mut frame in [from_switch(0x3f), marker] {
            frame[..6].copy_from_slice(&to);
            assert_eq!(verdict(&mut both.bonds[0], ONE, &frame, both.now), Verdict::Drop);
            assert_eq!(both.uses(0, &[ONE, TWO]), [BOTH; 2]);
            both.run(SECOND, &mut |bonds| assert!(bonds[0].shown(ONE).unwrap().sends));
        }
    }
}

/// The frame a switch sends whose port 0x17 with key 0x21 is up to `state`,
/// to this machine's port 5, byte by byte.
fn from_switch(state: u8) -> [u8; FRAME] {
    let mut frame = [0; FRAME];
    frame[..58].copy_from_slice(&[
        // To the slow protocols' address, from the port's.
        0x01, 0x80, 0xc2, 0, 0, 2, 0x00, 0x1b, 0x21, 0, 0, 0x17, 0x88, 0x09, //
        // LACP's version 1; the actor.
        1, 1, 1, 20, 0x80, 0, 0x00, 0x1b, 0x21, 0, 0, 0, 0, 0x21, 0x80, 0, 0, 0x17, state, 0, 0, 0,
        // The partner.
        2, 20, 0xff, 0xff, 2, 0, 0, 0, 0, 4, 0, 0x15, 0, 0xff, 0, 5, 0x3d, 0, 0, 0,
        // The collector.
        3, 16,
    ]);
    frame
}

#[test]
fn a_frame_says_what_a_port_and_its_partner_are() {
    let frame = from_switch(0x3f);
    let said = Said::read(&frame).unwrap();
    let actor = Side {
        system_priority: 0x8000,
        system: [0, 0x1b, 0x21, 0, 0, 0],
        key: 0x21,
        port_priority: 0x8000,
        port: 0x17,
        state: 0x3f,
    };
    let partner = Side {
        system_priority: 0xffff,
        system: mac(ONE),
        key: 0x15,
        port_priority: 0xff,
        port: 5,
        state: 0x3d,
    };
    assert_eq!(said, Said { actor, partner });
    assert_eq!(said.write([0, 0x1b, 0x21, 0, 0, 0x17]), frame);
    // The first thing a port says.
    let mut bond = bond(Mode::Lacp, &[ONE]);
    let ((), sent) = sent(|out| bond.poll(STEP, out));
    assert_eq!(sent.len(), 1);
    let first = Said::read(&sent[0].1).unwrap();
    assert_eq!(layer2::addresses(&sent[0].1), Some((ADDRESS, mac(ONE))));
    assert_eq!((first.actor.system, first.actor.key, first.actor.port), (mac(ONE), 0x15, 5));
    assert_eq!(
        first.actor.state,
        state::ACTIVE | state::GROUPS | state::DEFAULTED | state::EXPIRED
    );
}

#[test]
fn a_changed_or_cut_frame_does_no_harm() {
    let whole = from_switch(0x3f);
    let mut marker = whole;
    marker[14..18].copy_from_slice(&[2, 1, 1, 16]);
    for good in [whole, marker] {
        for at in 12..FRAME {
            for change in [0xff, 0x01, 0x80] {
                let mut bond = bond(Mode::Lacp, &[ONE, TWO]);
                let mut frame = good;
                frame[at] ^= change;
                for step in 1..400 {
                    let now = step * STEP;
                    if step % 40 == 1 {
                        sent(|out| bond.receive(ONE, &frame, now, out));
                    }
                    sent(|out| bond.poll(now, out));
                }
                bond.shown(ONE);
            }
            let mut bond = bond(Mode::Lacp, &[ONE, TWO]);
            sent(|out| bond.receive(ONE, &good[..at], 0, out));
            assert_eq!(Said::read(&good[..at]).is_some(), good == whole && at >= 56);
        }
    }
}

#[test]
fn a_marker_comes_back() {
    let mut bond = bond(Mode::Lacp, &[ONE, TWO]);
    let mut marker = from_switch(0);
    marker[14..18].copy_from_slice(&[2, 1, 1, 16]);
    let (verdict, sent) = sent(|out| bond.receive(TWO, &marker, 0, out));
    assert_eq!(verdict, Verdict::Drop);
    assert_eq!(sent.len(), 1);
    let (number, answer) = &sent[0];
    assert_eq!((*number, layer2::addresses(answer)), (TWO, Some((ADDRESS, mac(TWO)))));
    assert_eq!(answer[16], 2);
    assert!(answer[17..] == marker[17..]);
    // An answer is not answered.
    assert!(answer_marker(answer, mac(TWO)).is_none());
}

#[test]
fn a_port_says_no_more_than_three_things_a_second() {
    let mut bond = bond(Mode::Lacp, &[ONE]);
    let mut at = Vec::new();
    for step in 1..2_000u64 {
        let now = step * STEP;
        // A partner that changes all the time.
        let mut frame = from_switch(0x07 | (step as u8 & 0x38));
        frame[27] = step as u8;
        let ((), said) = sent(|out| {
            bond.receive(ONE, &frame, now, out);
            bond.poll(now, out);
        });
        at.extend(said.iter().map(|_| now));
    }
    assert!(at.len() > 20);
    // In any second, those of two windows at most.
    assert!(at.windows(7).all(|times| times[6] - times[0] >= SECOND));
    // One whose queue is full tries again.
    let mut full = super::bond(Mode::Lacp, &[ONE]);
    full.poll(STEP, &mut |_, _| false);
    let ((), said) = sent(|out| full.poll(2 * STEP, out));
    assert_eq!(said.len(), 1);
}
