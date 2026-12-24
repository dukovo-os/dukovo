// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of a hot-plug slot: the registers, each rule of the module's
//! list, and every order of the things that can happen to a slot.

use core::cell::Cell;

use super::*;

/// A card is in, and the latch is shut.
const IN: Seen = Seen { card: true, latch_open: false };
/// Nothing is in.
const OUT: Seen = Seen { card: false, latch_open: false };
const QUIET: Happened = Happened { button: false, power_fault: false, card: false, link: false };
const CARD: Happened = Happened { card: true, ..QUIET };
const LINK: Happened = Happened { link: true, ..QUIET };
const PRESS: Happened = Happened { button: true, ..QUIET };
const FAULT: Happened = Happened { power_fault: true, ..QUIET };

/// A slot whose card runs.
fn running() -> Slot {
    Slot::new(true)
}

/// A slot whose card was let go through a program.
fn let_go() -> Slot {
    let mut slot = running();
    slot.ask(false, IN).unwrap();
    assert_eq!(slot.next(QUIET, IN, 0), Action::LetGo);
    slot.let_go(true);
    slot
}

#[test]
fn registers_say_what_a_slot_has() {
    // What a root port of QEMU's says: button, power controller, both
    // lights, surprise, hot-plug, number 5.
    let has = Has(5 << 19 | 0x7b);
    assert!(has.button() && has.power() && has.attention_light() && has.power_light());
    assert!(has.hot_plug() && !has.latch() && has.completes_commands());
    assert_eq!(has.number(), 5);
    let on = control::INTERRUPT | control::PRESENCE | control::LINK;
    assert_eq!(has.interrupts(), on | control::BUTTON | control::POWER_FAULT);
    // A drive bay's: hot-plug and surprise alone, no command completed.
    let bay = Has(1 << 18 | 0x60);
    assert!(bay.hot_plug() && !bay.power() && !bay.completes_commands());
    assert_eq!(bay.interrupts(), on);
    assert_eq!(Has(1 << 2).interrupts(), on | control::LATCH);
    assert_eq!(Has(u32::MAX).number(), 0x1fff);
}

#[test]
fn lights_take_their_own_bits() {
    let control = 0b1111_1100_0011_1111;
    assert_eq!(Light::On.attention(control), control | 1 << 6);
    assert_eq!(Light::Blinking.power(control), control | 2 << 8);
    assert_eq!(Light::Off.power(u16::MAX), u16::MAX);
    assert_eq!(Light::Off.attention(0), 3 << 6);
    for light in [Light::On, Light::Blinking, Light::Off] {
        assert_eq!(Light::of_attention(light.attention(control)), light);
    }
    assert_eq!(Light::of_attention(0), Light::Off);
}

#[test]
fn status_bits_are_told_apart() {
    assert_eq!(Happened::of(0), QUIET);
    assert_eq!(Happened::of(status::PRESENT | status::COMMAND_COMPLETED), QUIET);
    assert_eq!(Happened::of(status::BUTTON), PRESS);
    assert_eq!(Happened::of(status::POWER_FAULT), FAULT);
    assert_eq!(Happened::of(status::PRESENCE_CHANGED), CARD);
    assert_eq!(Happened::of(status::LATCH_CHANGED), CARD);
    assert_eq!(Happened::of(status::LINK_CHANGED), LINK);
}

#[test]
fn a_card_put_in_starts_once_it_has_settled() {
    let mut slot = Slot::new(false);
    assert_eq!((slot.state(), slot.light()), (State::Empty, Light::Off));
    assert_eq!(slot.next(CARD, IN, 1000), Action::Nothing);
    // It bounces: the wait starts again.
    assert_eq!(slot.next(CARD, IN, 1000 + SETTLE_NS / 2), Action::Nothing);
    assert_eq!(slot.deadline(), Some(1000 + SETTLE_NS / 2 + SETTLE_NS));
    assert_eq!(slot.next(QUIET, IN, 1000 + SETTLE_NS), Action::Nothing);
    assert_eq!(slot.next(QUIET, IN, 1000 + 2 * SETTLE_NS), Action::Start);
    assert_eq!((slot.state(), slot.light()), (State::Starting, Light::Blinking));
    slot.started(true);
    assert_eq!((slot.state(), slot.light()), (State::On, Light::On));
    assert_eq!(slot.deadline(), None);
}

#[test]
fn a_card_put_in_and_the_button_pressed_at_once_starts_without_the_wait() {
    // What QEMU's root port does for `device_add`.
    let mut slot = Slot::new(false);
    let both = Happened { button: true, ..CARD };
    assert_eq!(slot.next(both, IN, 0), Action::Nothing);
    assert_eq!(slot.next(QUIET, IN, SETTLE_NS), Action::Start);
}

#[test]
fn an_open_latch_keeps_a_card_from_starting() {
    let open = Seen { card: true, latch_open: true };
    let mut slot = Slot::new(false);
    assert_eq!(slot.next(CARD, open, 0), Action::Nothing);
    assert_eq!(slot.next(QUIET, open, SETTLE_NS), Action::Nothing);
    assert_eq!(slot.state(), State::Empty);
    assert_eq!(slot.ask(true, open), Err(Refused::LatchOpen));
    // The latch shuts.
    assert_eq!(slot.next(CARD, IN, 2 * SETTLE_NS), Action::Nothing);
    assert_eq!(slot.next(QUIET, IN, 3 * SETTLE_NS), Action::Start);
}

#[test]
fn the_button_waits_and_a_second_press_takes_it_back() {
    let mut slot = running();
    assert_eq!(slot.next(PRESS, IN, 7), Action::Show);
    assert_eq!((slot.state(), slot.light()), (State::Stopping, Light::Blinking));
    assert_eq!(slot.deadline(), Some(7 + BUTTON_NS));
    assert_eq!(slot.next(QUIET, IN, 6 + BUTTON_NS), Action::Nothing);
    assert_eq!(slot.next(PRESS, IN, 6 + BUTTON_NS), Action::Show);
    assert_eq!((slot.state(), slot.light(), slot.deadline()), (State::On, Light::On, None));
    // Again, and this time it is let go, but something uses it.
    assert_eq!(slot.next(PRESS, IN, 0), Action::Show);
    assert_eq!(slot.next(QUIET, IN, BUTTON_NS), Action::LetGo);
    slot.let_go(false);
    assert_eq!((slot.state(), slot.light()), (State::On, Light::On));
    // And once nothing does.
    assert_eq!(slot.next(PRESS, IN, 0), Action::Show);
    assert_eq!(slot.next(QUIET, IN, BUTTON_NS), Action::LetGo);
    slot.let_go(true);
    assert_eq!((slot.state(), slot.light()), (State::Off, Light::Off));
}

#[test]
fn a_card_let_go_stays_off_until_it_has_been_out() {
    let mut slot = let_go();
    // The link of a slot without power goes down.
    assert_eq!(slot.next(LINK, IN, 0), Action::Nothing);
    assert_eq!(slot.next(QUIET, IN, SETTLE_NS), Action::Nothing);
    assert_eq!(slot.state(), State::Off);
    assert_eq!(slot.next(CARD, OUT, SETTLE_NS), Action::Nothing);
    assert_eq!(slot.next(QUIET, OUT, 2 * SETTLE_NS), Action::Nothing);
    assert_eq!(slot.state(), State::Empty);
    assert_eq!(slot.next(CARD, IN, 0), Action::Nothing);
    assert_eq!(slot.next(QUIET, IN, SETTLE_NS), Action::Start);
}

#[test]
fn a_card_changed_while_nobody_looked_starts() {
    let mut slot = let_go();
    assert_eq!(slot.next(CARD, IN, 0), Action::Nothing);
    assert_eq!(slot.next(QUIET, IN, SETTLE_NS), Action::Start);
    // A power fault with nothing in the slot is forgotten.
    let mut slot = Slot::new(false);
    assert_eq!(slot.next(FAULT, OUT, 0), Action::SwitchOff);
    assert_eq!(slot.state(), State::Empty);
}

#[test]
fn a_card_let_go_starts_again_when_asked() {
    let mut slot = let_go();
    assert_eq!(slot.next(PRESS, IN, 0), Action::Show);
    assert_eq!(slot.state(), State::Starting);
    // A second press leaves it off.
    assert_eq!(slot.next(PRESS, IN, 1), Action::Show);
    assert_eq!(slot.state(), State::Off);
    assert_eq!(slot.next(PRESS, IN, 2), Action::Show);
    assert_eq!(slot.next(QUIET, IN, 2 + BUTTON_NS), Action::Start);
    let mut slot = let_go();
    slot.ask(true, IN).unwrap();
    assert_eq!(slot.next(QUIET, IN, 0), Action::Start);
}

#[test]
fn a_program_is_told_why_not() {
    let mut slot = Slot::new(false);
    assert_eq!(slot.ask(true, OUT), Err(Refused::Empty));
    assert_eq!(slot.ask(false, OUT), Err(Refused::Empty));
    let mut slot = running();
    assert_eq!(slot.ask(true, IN), Ok(false), "it runs already");
    assert_eq!(slot.next(QUIET, IN, 0), Action::Nothing);
    assert_eq!(slot.ask(false, IN), Ok(true));
    assert!(slot.is_asked());
    assert_eq!(slot.ask(false, IN), Err(Refused::Busy));
    assert_eq!(slot.next(QUIET, IN, 0), Action::LetGo);
    assert_eq!(slot.ask(true, IN), Err(Refused::Busy), "it is being let go");
    slot.let_go(true);
    assert!(!slot.is_asked());
    assert_eq!(slot.ask(false, IN), Ok(false), "it is off already");
}

#[test]
fn a_program_ends_the_buttons_wait() {
    let mut slot = running();
    slot.next(PRESS, IN, 0);
    slot.ask(true, IN).unwrap();
    assert_eq!(slot.next(QUIET, IN, 1), Action::Show);
    assert_eq!(slot.state(), State::On);
    slot.next(PRESS, IN, 0);
    slot.ask(false, IN).unwrap();
    assert_eq!(slot.next(QUIET, IN, 1), Action::LetGo);
    slot.let_go(true);
    slot.next(PRESS, IN, 0);
    slot.ask(false, IN).unwrap();
    assert_eq!(slot.next(QUIET, IN, 1), Action::Show);
    assert_eq!(slot.state(), State::Off);
}

#[test]
fn a_card_pulled_out_is_given_up_at_once() {
    let mut slot = running();
    assert_eq!(slot.next(CARD, OUT, 0), Action::GiveUp);
    slot.gone(0);
    assert_eq!(slot.next(QUIET, OUT, SETTLE_NS), Action::Nothing);
    assert_eq!((slot.state(), slot.deadline()), (State::Empty, None));
    // While the button's wait runs too.
    let mut slot = running();
    slot.next(PRESS, IN, 0);
    assert_eq!(slot.next(CARD, OUT, 1), Action::GiveUp);
    // Another card is in by the time the drivers have given up.
    slot.gone(1);
    assert_eq!(slot.next(QUIET, IN, 1 + SETTLE_NS), Action::Start);
}

#[test]
fn a_link_that_was_down_is_looked_at() {
    let mut slot = running();
    assert_eq!(slot.next(LINK, IN, 0), Action::Nothing);
    assert_eq!(slot.next(QUIET, IN, SETTLE_NS), Action::Look);
    slot.looked(true, SETTLE_NS);
    assert_eq!((slot.state(), slot.deadline()), (State::On, None));
    slot.next(LINK, IN, 0);
    assert_eq!(slot.next(QUIET, IN, SETTLE_NS), Action::Look);
    slot.looked(false, SETTLE_NS);
    assert_eq!(slot.next(QUIET, IN, 2 * SETTLE_NS), Action::Start, "another card");
    slot.started(false);
    assert_eq!((slot.state(), slot.light()), (State::Fault, Light::Off));
}

#[test]
fn a_slot_without_power_stays_off() {
    let mut slot = running();
    assert_eq!(slot.next(FAULT, IN, 0), Action::GiveUp);
    slot.gone(0);
    assert_eq!((slot.state(), slot.deadline()), (State::Fault, None));
    assert_eq!(slot.next(LINK, IN, 0), Action::Nothing);
    assert_eq!(slot.next(QUIET, IN, SETTLE_NS), Action::Nothing);
    assert_eq!(slot.state(), State::Fault);
    // Asked for, it is tried again.
    slot.ask(true, IN).unwrap();
    assert_eq!(slot.next(QUIET, IN, 0), Action::Start);
    slot.started(false);
    // Or once the card has been out.
    slot.next(CARD, OUT, 0);
    slot.next(QUIET, OUT, SETTLE_NS);
    slot.next(CARD, IN, 0);
    assert_eq!(slot.next(QUIET, IN, SETTLE_NS), Action::Start);
}

/// A slot with its card, for [`every_order`]: what is so, apart from what
/// the slot makes of it.
#[derive(Clone, Copy)]
struct World {
    slot: Slot,
    now: u64,
    card: bool,
    /// Something uses the card's disk.
    used: bool,
    /// The card's drivers have it.
    bound: bool,
    /// The slot's power failed since the card was last started.
    failed: bool,
}

impl World {
    /// Lets `ns` go by with `happened` at its start, and does what the
    /// slot says until it says nothing more.
    fn run(&mut self, happened: Happened, ns: u64) {
        let end = self.now + ns;
        let mut happened = happened;
        for _ in 0..32 {
            let seen = Seen { card: self.card, latch_open: false };
            let action = self.slot.next(core::mem::take(&mut happened), seen, self.now);
            match action {
                Action::Show | Action::SwitchOff => {}
                Action::Start => {
                    assert!(self.card && !self.bound, "a card that is there is started once");
                    self.bound = true;
                    self.failed = false;
                    self.slot.started(true);
                }
                Action::LetGo => {
                    assert!(self.bound, "only a running card is let go");
                    self.bound = self.used;
                    self.slot.let_go(!self.used);
                }
                Action::GiveUp => {
                    assert!(self.bound, "only a running card is given up");
                    assert!(!self.card || self.failed, "a card that is there is not given up");
                    self.bound = false;
                    self.slot.gone(self.now);
                }
                Action::Look => {
                    assert!(self.bound && self.card);
                    self.slot.looked(true, self.now);
                }
                Action::Nothing => match self.slot.deadline() {
                    Some(at) if at <= end => self.now = self.now.max(at),
                    _ => {
                        self.now = end;
                        return;
                    }
                },
            }
        }
        panic!("the slot never comes to rest: {:?}", self.slot);
    }

    /// Something happens: `what` of eight things, then `ns` go by.
    fn step(mut self, what: usize, ns: u64) -> World {
        let seen = Seen { card: self.card, latch_open: false };
        let happened = match what {
            0 => {
                self.card = !self.card;
                self.used &= self.card;
                CARD
            }
            1 => PRESS,
            2 => LINK,
            3 => {
                self.failed = true;
                FAULT
            }
            4 => {
                self.used = !self.used && self.bound;
                QUIET
            }
            5 | 6 => {
                let _ = self.slot.ask(what == 5, seen);
                QUIET
            }
            _ => QUIET,
        };
        let running = self.bound && self.card && !self.failed && self.used;
        self.run(happened, ns);
        assert!(!running || self.bound, "a disk in use was let go: {:?}", self.slot);
        assert!(!self.bound || self.card, "a card that is gone is still bound");
        let runs = matches!(self.slot.state(), State::On | State::Stopping);
        assert_eq!(self.bound, runs, "{:?}", self.slot);
        self
    }
}

/// Every order of five of eight things that happen, each followed by a
/// moment, by time enough to settle, or by the button's wait: the slot
/// always comes to rest, never lets go of a disk in use, and knows
/// whether its card runs.
#[test]
fn every_order() {
    fn go(world: World, left: usize) {
        if left == 0 {
            // A card that is put in, or taken out, then runs, or does not.
            let end = world.step(0, 2 * SETTLE_NS).step(7, BUTTON_NS + SETTLE_NS);
            assert_eq!(end.card, end.bound, "{:?}", end.slot);
            return;
        }
        for what in 0..8 {
            for ns in [1, 2 * SETTLE_NS, BUTTON_NS + SETTLE_NS] {
                // Time alone is tried once.
                if what != 7 || ns != 1 {
                    go(world.step(what, ns), left - 1);
                }
            }
        }
    }
    for card in [false, true] {
        let slot = Slot::new(card);
        go(World { slot, now: 0, card, used: false, bound: card, failed: false }, 5);
    }
}

/// A slot status register: the events in `set` are cleared by writing them,
/// but for a power fault, which comes back as long as `failing`.
struct Register {
    set: Cell<u16>,
    failing: Cell<bool>,
    writes: Cell<u32>,
}

impl Register {
    fn new(set: u16) -> Register {
        let failing = set & status::POWER_FAULT != 0;
        Register { set: Cell::new(set), failing: Cell::new(failing), writes: Cell::new(0) }
    }

    fn read(&self) -> u16 {
        self.set.get()
    }

    fn write(&self, bits: u16) {
        let fault = if self.failing.get() { status::POWER_FAULT } else { 0 };
        self.set.set(self.set.get() & !bits | fault);
        self.writes.set(self.writes.get() + 1);
    }

    fn collect(&self, events: &Events) -> bool {
        events.collect(|| self.read(), |bits| self.write(bits))
    }

    fn power_is_off(&self, events: &Events) -> bool {
        events.power_is_off(|| self.read(), |bits| self.write(bits))
    }
}

/// A port sends no message for what comes next until every bit was clear.
#[test]
fn what_happened_is_cleared_as_it_is_collected() {
    let events = Events::new();
    let register = Register::new(status::BUTTON | status::PRESENCE_CHANGED | status::PRESENT);
    assert!(register.collect(&events));
    assert_eq!(register.read(), status::PRESENT);
    assert!(!register.collect(&events), "nothing more happened");
    assert_eq!(events.take(), Happened { button: true, card: true, ..QUIET });
    assert_eq!(events.take(), QUIET);
    // All ones are a port that has gone, which is not written.
    let gone = Register::new(u16::MAX);
    assert!(!gone.collect(&events));
    assert_eq!((gone.writes.get(), events.take()), (0, QUIET));
}

/// Clearing the bit while the slot has power would interrupt at once
/// again, for as long as the fault lasts.
#[test]
fn a_power_fault_is_told_of_once_and_cleared_with_the_power_off() {
    let events = Events::new();
    let register = Register::new(status::POWER_FAULT | status::PRESENT);
    assert!(register.collect(&events));
    assert_eq!(register.writes.get(), 0, "its bit is left alone");
    assert_eq!(events.take(), FAULT);
    assert!(events.is_failed());
    for _ in 0..3 {
        assert!(!register.collect(&events), "it is no news");
    }
    assert_eq!((register.writes.get(), events.take()), (0, QUIET));
    // What else happens is told of, and cleared, all the same.
    register.set.set(register.read() | status::BUTTON);
    assert!(register.collect(&events));
    assert_eq!((register.writes.get(), events.take()), (1, PRESS));
    // The bit does not go while the fault is there.
    assert!(!register.power_is_off(&events) && events.is_failed());
    register.failing.set(false);
    assert!(register.power_is_off(&events) && !events.is_failed());
    assert_eq!(register.read(), status::PRESENT);
    let writes = register.writes.get();
    assert!(register.power_is_off(&events), "with no fault there is nothing to clear");
    assert_eq!(register.writes.get(), writes);
    // The next fault is news.
    register.failing.set(true);
    register.write(0);
    assert!(register.collect(&events));
    assert_eq!(events.take(), FAULT);
}

/// A card with a switch on it: its upstream port on the slot's bus, its
/// downstream ports on the next, and a disk or a card behind each.
#[test]
fn a_card_is_all_that_is_behind_its_slot() {
    let at = |bus, device, function| Address { segment: 0, bus, device, function };
    let port = at(0, 0x1c, 4);
    let below = Some((3, 6));
    let card = [at(3, 0, 0), at(4, 0, 0), at(4, 1, 0), at(5, 0, 0), at(6, 0, 0), at(6, 0, 1)];
    let others =
        [port, at(2, 0, 0), at(7, 0, 0), at(0, 0, 0), Address { segment: 1, ..at(5, 0, 0) }];
    for address in card {
        assert!(is_behind(address, port, below), "{address}");
    }
    for address in others {
        assert!(!is_behind(address, port, below), "{address}");
    }
    let mut order = card;
    deepest_first(&mut order);
    let place = |address| order.iter().position(|&other| other == address).unwrap();
    assert!(place(at(5, 0, 0)) < place(at(4, 0, 0)), "a disk before its port");
    assert!(place(at(6, 0, 1)) < place(at(4, 1, 0)));
    assert!(place(at(4, 1, 0)) < place(at(3, 0, 0)), "the switch itself last");
    // The firmware gave a port no buses, or it is no bridge: the root
    // bus's functions are not its card.
    for address in card.into_iter().chain(others) {
        assert!(!is_behind(address, port, Some((0, 0))) && !is_behind(address, port, None));
    }
}

#[test]
fn a_bay_is_shown_without_changing_its_other_lights() {
    use enclosure::{ENABLE, LOCATE, OK, locates, show};
    assert!(locates(ENABLE | LOCATE | OK));
    assert!(!locates(ENABLE | OK) && !locates(LOCATE) && !locates(u32::MAX));
    assert_eq!(show(OK, true), OK | LOCATE | ENABLE);
    assert_eq!(show(OK | LOCATE | ENABLE, false), OK | ENABLE);
}
