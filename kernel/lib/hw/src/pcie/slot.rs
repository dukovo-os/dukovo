// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A slot whose card may come and go while the machine runs: native PCI
//! Express hot-plug (PCIe 6.0, 6.7 and 7.5.3.9 to 7.5.3.11), as a root
//! port or a switch's downstream port offers it.
//!
//! [`Slot`] decides what is done with the slot, from what the port tells:
//! that a card went in or came out, that its link went down or up, that
//! somebody pressed the attention button, that the power failed, or that
//! a program asked. The kernel's `pcie::hotplug` thread does it and says
//! how it went. No register is touched here, so the tests try every
//! order in which things can happen.
//!
//! The rules:
//!
//! - A card that is put in is started at once. The button starts one that
//!   was let go before, after [`BUTTON_NS`] in which a second press takes
//!   the first back.
//! - A card somebody asks to take out, with the button or a program, is
//!   let go only if nothing uses it, and then the slot is switched off.
//!   It stays off until the card has been out, or somebody asks for it.
//! - A card that is gone is gone, used or not.
//! - A link that went down with the card still there is looked at once it
//!   had time to come back: the card may be the same one, which its
//!   driver then sets up again, or another.
//! - After a power fault the slot is switched off, with a card that runs
//!   or without, and stays off until the card has been out or somebody
//!   asks for it.
//!
//! [`Events`] collects what the status register says, and [`is_behind`] and
//! [`deepest_first`] say which functions the slot's card has.

use core::cmp::Reverse;
use core::sync::atomic::{AtomicBool, AtomicU16, Ordering};

use crate::pci::Address;

/// Offsets from the PCI Express capability's start.
pub mod register {
    /// Slot capabilities (32 bits).
    pub const CAPABILITIES: usize = 0x14;
    /// Slot control (16 bits).
    pub const CONTROL: usize = 0x18;
    /// Slot status (16 bits); bits 0 to 4 and 8 are write-1-to-clear.
    pub const STATUS: usize = 0x1a;
    /// The bit of the PCI Express capabilities register that says the
    /// port has a slot.
    pub const IMPLEMENTED: u16 = 1 << 8;
}

/// Bits of the slot control register.
pub mod control {
    /// Interrupt when the attention button is pressed.
    pub const BUTTON: u16 = 1 << 0;
    /// Interrupt when the power fails.
    pub const POWER_FAULT: u16 = 1 << 1;
    /// Interrupt when the latch opens or closes.
    pub const LATCH: u16 = 1 << 2;
    /// Interrupt when a card goes in or comes out.
    pub const PRESENCE: u16 = 1 << 3;
    /// Interrupt when a write of this register has taken effect.
    pub const COMMAND_COMPLETED: u16 = 1 << 4;
    /// The interrupts above are raised at all.
    pub const INTERRUPT: u16 = 1 << 5;
    /// The attention light's two bits.
    pub const ATTENTION: u16 = 0x3 << 6;
    /// The power light's two bits.
    pub const POWER_LIGHT: u16 = 0x3 << 8;
    /// The slot's power is off.
    pub const POWER_OFF: u16 = 1 << 10;
    /// Interrupt when the link goes up or down.
    pub const LINK: u16 = 1 << 12;
}

/// Bits of the slot status register.
pub mod status {
    /// The attention button was pressed.
    pub const BUTTON: u16 = 1 << 0;
    /// The power failed.
    pub const POWER_FAULT: u16 = 1 << 1;
    /// The latch opened or closed.
    pub const LATCH_CHANGED: u16 = 1 << 2;
    /// A card went in or came out.
    pub const PRESENCE_CHANGED: u16 = 1 << 3;
    /// A write of the control register has taken effect.
    pub const COMMAND_COMPLETED: u16 = 1 << 4;
    /// The latch is open.
    pub const LATCH_OPEN: u16 = 1 << 5;
    /// A card is in the slot.
    pub const PRESENT: u16 = 1 << 6;
    /// The link went up or down.
    pub const LINK_CHANGED: u16 = 1 << 8;
    /// The bits that say something happened, cleared by writing them.
    pub const EVENTS: u16 = BUTTON | POWER_FAULT | LATCH_CHANGED | PRESENCE_CHANGED | LINK_CHANGED;
}

/// What a light of the slot shows, as the control register has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    /// Lit.
    On,
    /// Blinking.
    Blinking,
    /// Dark.
    Off,
}

impl Light {
    /// Its two bits, at the bottom.
    fn bits(self) -> u16 {
        match self {
            Light::On => 1,
            Light::Blinking => 2,
            Light::Off => 3,
        }
    }

    /// `control` with the attention light set so.
    pub fn attention(self, control: u16) -> u16 {
        control & !control::ATTENTION | self.bits() << 6
    }

    /// `control` with the power light set so.
    pub fn power(self, control: u16) -> u16 {
        control & !control::POWER_LIGHT | self.bits() << 8
    }

    /// What the attention light shows, from the control register. The
    /// reserved value reads as dark.
    pub fn of_attention(control: u16) -> Light {
        match (control & control::ATTENTION) >> 6 {
            1 => Light::On,
            2 => Light::Blinking,
            _ => Light::Off,
        }
    }
}

/// What a slot has, from its capabilities register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Has(pub u32);

impl Has {
    /// An attention button.
    pub fn button(self) -> bool {
        self.0 & 1 << 0 != 0
    }

    /// A power controller.
    pub fn power(self) -> bool {
        self.0 & 1 << 1 != 0
    }

    /// A sensor for its latch.
    pub fn latch(self) -> bool {
        self.0 & 1 << 2 != 0
    }

    /// An attention light.
    pub fn attention_light(self) -> bool {
        self.0 & 1 << 3 != 0
    }

    /// A power light.
    pub fn power_light(self) -> bool {
        self.0 & 1 << 4 != 0
    }

    /// Hot-plug: its card may come and go.
    pub fn hot_plug(self) -> bool {
        self.0 & 1 << 6 != 0
    }

    /// Whether it says when a write of the control register has taken
    /// effect.
    pub fn completes_commands(self) -> bool {
        self.0 & 1 << 18 == 0
    }

    /// Its number on the chassis.
    pub fn number(self) -> u16 {
        (self.0 >> 19) as u16
    }

    /// The control register's interrupt enables for what the slot has.
    /// A slot without a presence interrupt of its own still tells of its
    /// link.
    pub fn interrupts(self) -> u16 {
        let mut enables = control::INTERRUPT | control::PRESENCE | control::LINK;
        if self.button() {
            enables |= control::BUTTON;
        }
        if self.power() {
            enables |= control::POWER_FAULT;
        }
        if self.latch() {
            enables |= control::LATCH;
        }
        enables
    }
}

/// How long after the button is pressed the slot waits before it acts,
/// in nanoseconds: a second press meanwhile takes the first back.
pub const BUTTON_NS: u64 = 5_000_000_000;
/// How long a slot is left alone after its card or link changed before it
/// is looked at, in nanoseconds: contacts bounce as a card goes in.
pub const SETTLE_NS: u64 = 100_000_000;

/// What the port says of the slot now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    /// A card is there: the presence bit, or a link that is up, since some
    /// slots do not have the first.
    pub card: bool,
    /// The latch is open.
    pub latch_open: bool,
}

/// What happened since the slot was last looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Happened {
    /// The attention button was pressed.
    pub button: bool,
    /// The power failed.
    pub power_fault: bool,
    /// A card went in or came out, or the latch moved.
    pub card: bool,
    /// The link went down or up.
    pub link: bool,
}

impl Happened {
    /// What the bits of the status register say.
    pub fn of(status: u16) -> Happened {
        Happened {
            button: status & status::BUTTON != 0,
            power_fault: status & status::POWER_FAULT != 0,
            card: status & (status::PRESENCE_CHANGED | status::LATCH_CHANGED) != 0,
            link: status & status::LINK_CHANGED != 0,
        }
    }
}

/// What a slot's status register said happened, from when it is collected,
/// by the port's interrupt handler or the thread, until the thread takes it.
#[derive(Debug, Default)]
pub struct Events {
    happened: AtomicU16,
    /// The power failed, was told of, and its bit is still set.
    fault: AtomicBool,
}

impl Events {
    /// Nothing has happened.
    pub const fn new() -> Events {
        Events { happened: AtomicU16::new(0), fault: AtomicBool::new(false) }
    }

    /// Takes what happened out of the status register, which `read` reads
    /// and `clear` writes: every bit is cleared, since a port sends its next
    /// message only once all were clear. Returns whether there is news.
    ///
    /// The bit of a power fault is left set and told of once: as long as the
    /// slot has power the port sets it again at once, with an interrupt each
    /// time. It is cleared with the power off ([`Events::power_is_off`]).
    pub fn collect(&self, mut read: impl FnMut() -> u16, mut clear: impl FnMut(u16)) -> bool {
        let mut all = 0;
        for _ in 0..8 {
            let now = read();
            // All ones: the port itself has gone.
            if now == u16::MAX {
                break;
            }
            all |= now & status::EVENTS;
            let done = now & status::EVENTS & !status::POWER_FAULT;
            if done == 0 {
                break;
            }
            clear(done);
        }
        if all & status::POWER_FAULT != 0 && self.fault.swap(true, Ordering::AcqRel) {
            all &= !status::POWER_FAULT;
        }
        self.happened.fetch_or(all, Ordering::AcqRel);
        all != 0
    }

    /// Whether a power fault is known whose bit is still set. The port may
    /// send no message for anything else then, so the thread has to look.
    pub fn is_failed(&self) -> bool {
        self.fault.load(Ordering::Acquire)
    }

    /// The slot has no power: the bit of a power fault that is known can be
    /// cleared. Returns whether none is left.
    pub fn power_is_off(&self, mut read: impl FnMut() -> u16, mut clear: impl FnMut(u16)) -> bool {
        if self.is_failed() {
            clear(status::POWER_FAULT);
            let now = read();
            self.fault.store(now & status::POWER_FAULT != 0, Ordering::Release);
        }
        !self.is_failed()
    }

    /// Adds the bits `more` to what happened.
    pub fn add(&self, more: u16) {
        self.happened.fetch_or(more, Ordering::AcqRel);
    }

    /// Takes the bits `quiet`, which are no news, out of what happened.
    pub fn drop_bits(&self, quiet: u16) {
        self.happened.fetch_and(!quiet, Ordering::AcqRel);
    }

    /// What happened since this was last asked.
    pub fn take(&self) -> Happened {
        Happened::of(self.happened.swap(0, Ordering::AcqRel))
    }
}

/// Whether the function at `address` is behind the port at `port`, whose
/// bridge registers name the buses `below`, the first and the last. A port
/// the firmware gave no buses names bus 0, its root's, which is not behind
/// it.
pub fn is_behind(address: Address, port: Address, below: Option<(u8, u8)>) -> bool {
    address.segment == port.segment
        && below.is_some_and(|(first, last)| first != 0 && (first..=last).contains(&address.bus))
}

/// Sorts a card's functions as their drivers let go of them: what is behind
/// a bridge, whose buses have the higher numbers, before the bridge.
pub fn deepest_first(functions: &mut [Address]) {
    functions.sort_unstable_by_key(|&address| Reverse(address));
}

/// How a slot stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// No card is in it.
    Empty,
    /// Its card was let go, and may be taken out.
    Off,
    /// Its card starts soon, unless the button is pressed again.
    Starting,
    /// Its card runs.
    On,
    /// Its card is let go soon, unless the button is pressed again.
    Stopping,
    /// Its power failed, or its card did not start.
    Fault,
}

impl State {
    /// The word for it in the slot's `state` file.
    pub fn as_str(self) -> &'static str {
        match self {
            State::Empty => "empty",
            State::Off => "off",
            State::Starting => "starting",
            State::On => "on",
            State::Stopping => "stopping",
            State::Fault => "fault",
        }
    }
}

/// What is to be done with a slot. Each but [`Action::Nothing`],
/// [`Action::Show`] and [`Action::SwitchOff`] is answered with the call it
/// names before the slot is asked again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Nothing for now.
    Nothing,
    /// The power light shows the slot's new state ([`Slot::light`]).
    Show,
    /// Switch the slot on, find the card's functions and give them to
    /// their drivers; then [`Slot::started`].
    Start,
    /// Have the card's drivers let it go, if nothing uses it, and switch
    /// the slot off; then [`Slot::let_go`].
    LetGo,
    /// The card is gone or has no power: its drivers give up on it, and
    /// the slot is switched off; then [`Slot::gone`].
    GiveUp,
    /// The power of a slot whose card does not run failed: the slot is
    /// switched off, and the power light shows its state.
    SwitchOff,
    /// The link was down: see whether the card is the same, and have its
    /// drivers set it up again if so; then [`Slot::looked`].
    Look,
}

/// Why a program's request for a slot was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// No card is in it.
    Empty,
    /// Its latch is open.
    LatchOpen,
    /// It is busy with a card.
    Busy,
}

/// A slot, and what is to be done with it.
#[derive(Clone, Copy, Debug)]
pub struct Slot {
    state: State,
    /// When the state of [`State::Starting`] or [`State::Stopping`] ends.
    until: u64,
    /// The card or its link changed, and is looked at then.
    settle: Option<u64>,
    /// A card went in or came out, or the latch moved, since the slot
    /// was last looked at.
    moved: bool,
    /// A program asked for the slot to be switched on (true) or off.
    asked: Option<bool>,
}

impl Slot {
    /// A slot as the kernel finds it at boot: with a card, which the scan
    /// gave to its drivers, or without.
    pub fn new(card: bool) -> Slot {
        let state = if card { State::On } else { State::Empty };
        Slot { state, until: 0, settle: None, moved: false, asked: None }
    }

    /// How it stands.
    pub fn state(&self) -> State {
        self.state
    }

    /// What its power light shows.
    pub fn light(&self) -> Light {
        match self.state {
            State::On => Light::On,
            State::Starting | State::Stopping => Light::Blinking,
            State::Empty | State::Off | State::Fault => Light::Off,
        }
    }

    /// When the slot is to be asked again though nothing happened.
    pub fn deadline(&self) -> Option<u64> {
        let button = matches!(self.state, State::Starting | State::Stopping).then_some(self.until);
        match (button, self.settle) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// A program asks for the slot to be switched `on` or off. Returns
    /// whether there is something to do for it, which the next
    /// [`Slot::next`] says.
    ///
    /// # Errors
    ///
    /// Why it is not.
    pub fn ask(&mut self, on: bool, seen: Seen) -> Result<bool, Refused> {
        if !seen.card {
            return Err(Refused::Empty);
        }
        if on && seen.latch_open {
            return Err(Refused::LatchOpen);
        }
        let working =
            matches!(self.state, State::Starting | State::Stopping) && self.until == u64::MAX;
        if working || self.asked.is_some() || self.settle.is_some() {
            return Err(Refused::Busy);
        }
        self.asked = match self.state {
            State::On if on => None,
            State::Empty | State::Off | State::Fault if !on => None,
            _ => Some(on),
        };
        Ok(self.asked.is_some())
    }

    /// Whether what a program asked for is still to be begun.
    pub fn is_asked(&self) -> bool {
        self.asked.is_some()
    }

    /// What to do now that `happened`, with the slot as `seen`, at `now`.
    pub fn next(&mut self, happened: Happened, seen: Seen, now: u64) -> Action {
        let has_card = matches!(self.state, State::On | State::Stopping);
        if happened.power_fault {
            self.settle = None;
            self.asked = None;
            self.state = if seen.card { State::Fault } else { State::Empty };
            return if has_card { Action::GiveUp } else { Action::SwitchOff };
        }
        // A card that is gone is told of at once: what waits for it would
        // wait for nothing.
        if has_card && !seen.card {
            self.settle = None;
            self.asked = None;
            self.state = State::Empty;
            return Action::GiveUp;
        }
        if happened.card || happened.link {
            self.moved |= happened.card;
            self.settle = Some(now.saturating_add(SETTLE_NS));
        }
        if let Some(settled) = self.settle {
            if now < settled {
                return Action::Nothing;
            }
            self.settle = None;
            if let Some(action) = self.settled(seen) {
                return action;
            }
        }
        if let Some(on) = self.asked.take() {
            // A program takes a press of the button back at once.
            return match self.state {
                State::Starting if !on => self.become_now(State::Off),
                State::Stopping if on => self.become_now(State::On),
                _ => self.begin(on),
            };
        }
        if happened.button {
            return self.pressed(seen, now);
        }
        match self.state {
            State::Starting if now >= self.until => self.begin(true),
            State::Stopping if now >= self.until => self.begin(false),
            _ => Action::Nothing,
        }
    }

    /// What to do once the card and its link have had time to settle;
    /// `None` when the change means nothing.
    fn settled(&mut self, seen: Seen) -> Option<Action> {
        let moved = core::mem::take(&mut self.moved);
        match self.state {
            State::On | State::Stopping => Some(Action::Look),
            _ if !seen.card => {
                let shown = self.light();
                self.state = State::Empty;
                (shown != self.light()).then_some(Action::Show)
            }
            // The link of a slot that is switched off went down, which is
            // no news; a card that moved is another, or was put back.
            State::Off | State::Fault if !moved => None,
            _ if seen.latch_open => None,
            _ => Some(self.begin(true)),
        }
    }

    /// The button was pressed.
    fn pressed(&mut self, seen: Seen, now: u64) -> Action {
        self.state = match self.state {
            State::On => State::Stopping,
            State::Stopping => State::On,
            State::Starting => State::Off,
            State::Off | State::Fault if seen.card && !seen.latch_open => State::Starting,
            State::Off | State::Fault | State::Empty => return Action::Nothing,
        };
        self.until = now.saturating_add(BUTTON_NS);
        Action::Show
    }

    /// The slot stands as `state` from now on, which its light shows.
    fn become_now(&mut self, state: State) -> Action {
        self.state = state;
        Action::Show
    }

    /// Starts the card, or has it let go.
    fn begin(&mut self, on: bool) -> Action {
        if on {
            self.state = State::Starting;
            self.until = u64::MAX;
            Action::Start
        } else {
            self.state = State::Stopping;
            self.until = u64::MAX;
            Action::LetGo
        }
    }

    /// The card was started, or not, as [`Action::Start`] asked.
    pub fn started(&mut self, runs: bool) {
        self.state = if runs { State::On } else { State::Fault };
    }

    /// The card's drivers let it go, or something uses it, as
    /// [`Action::LetGo`] asked.
    pub fn let_go(&mut self, done: bool) {
        self.state = if done { State::Off } else { State::On };
    }

    /// The card's drivers gave up on it, as [`Action::GiveUp`] asked. If
    /// a card is there again, or still, it is started unless the power
    /// failed.
    pub fn gone(&mut self, now: u64) {
        if self.state != State::Fault {
            self.state = State::Empty;
            self.settle = Some(now.saturating_add(SETTLE_NS));
        }
    }

    /// The card was looked at, as [`Action::Look`] asked: it is the same
    /// and runs again, or it is another or did not come back, and its
    /// drivers gave up on it.
    pub fn looked(&mut self, same: bool, now: u64) {
        if !same {
            self.state = State::Empty;
            self.settle = Some(now.saturating_add(SETTLE_NS));
        }
    }
}

/// Native PCIe Enclosure Management (PCIe 6.0, 6.28 and 7.9.19): the
/// lights of a drive's bay, which the port above the drive, or the drive
/// itself, drives. Offsets are from the extended capability's own start.
pub mod enclosure {
    /// Its extended capability ID.
    pub const ID: u16 = 0x0029;
    /// The capability register (32 bits): which states it shows.
    pub const CAPABILITY: usize = 0x04;
    /// The control register (32 bits): which states it shows now.
    pub const CONTROL: usize = 0x08;
    /// The status register (32 bits).
    pub const STATUS: usize = 0x0c;
    /// Capability and control: enclosure management is there, or on.
    pub const ENABLE: u32 = 1 << 0;
    /// Capability and control: the drive is in order.
    pub const OK: u32 = 1 << 2;
    /// Capability and control: the bay shows where it is.
    pub const LOCATE: u32 = 1 << 3;
    /// Status: a write of the control register has taken effect (write 1
    /// to clear).
    pub const COMMAND_COMPLETED: u32 = 1 << 0;

    /// Whether the capability register `capability` offers to show where
    /// the bay is.
    pub fn locates(capability: u32) -> bool {
        capability != u32::MAX && capability & ENABLE != 0 && capability & LOCATE != 0
    }

    /// `control` with the bay shown, or not; the other states are kept.
    pub fn show(control: u32, on: bool) -> u32 {
        (if on { control | LOCATE } else { control & !LOCATE }) | ENABLE
    }
}

#[cfg(test)]
mod tests;
