// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Native PCI Express hot-plug (PCIe 6.0, 6.7; ADR 0672): the slots whose
//! cards come and go while the machine runs, where the host bridge's
//! `_OSC` gives them to the kernel.
//!
//! What is to be done with a slot is [`radix_hw::pcie::slot`]'s to say; the
//! `pcie-hotplug` thread here does it, one slot at a time, with the port's
//! `card` held, so that a reset after an error ([`super::recover`]) and a
//! card that is let go never meet.
//!
//! - *Start*: the slot is switched on, the link comes up, the card's
//!   functions are found, their registers get addresses in the window the
//!   firmware left the port ([`card::place`]), they are listed, and their
//!   drivers take them. Only NVMe disks have a driver that takes a card
//!   after boot; another card is listed without one, and one with a bridge
//!   on it, which would need bus numbers, is not used.
//! - *Let go*: nothing uses a disk of the card, its drivers end their use,
//!   and the slot is switched off.
//! - *Give up*: the card is gone. Its disks go as a USB disk's that was
//!   pulled out do (ADR 0163).
//! - *Switch off*: the power failed with no card running.
//! - *Look*: the link was down for a moment. If the same card is there its
//!   drivers set it up again.
//!
//! A card whose driver cannot let go of it stays the driver's until the
//! machine restarts, even once it is gone: the driver still reaches for
//! the registers, so another card is not started in its place.

use core::fmt::{self, Write};
use core::sync::atomic::{AtomicU16, Ordering};

use alloc::vec::Vec;

use radix_hal::Devices;
use radix_hw::Mmio;
use radix_hw::pci::card::{self, Windows};
use radix_hw::pci::{Address, CONFIG_SIZE, Function, command};
use radix_hw::pcie::slot::{Action, Events, Has, Light, Refused, Seen, State, register, status};
use radix_hw::pcie::{aer as aer_regs, express, slot};
use radix_klog::{TextBuf, error, info, warn};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_sync::{Mutex, Once, SpinLock};

use super::bay::{BayLight, light_of};
use super::port::{self, POLL_NS, Port, READY_NS, wait};
use super::recover::{ANSWER_NS, revive};
use super::{Entry, aer, config_address, link, osc};
use crate::Arch;
use crate::fs::disk::{self, Kept};
use crate::sched::{self, Options, ThreadRef};

/// How long a write of the slot control register may take, in nanoseconds
/// (PCIe 6.0, 6.7.3.2).
const COMMAND_NS: u64 = 1_000_000_000;
/// How long after a slot is switched off its card and link settle, in
/// nanoseconds (PCIe 6.0, 6.7.1.8).
const OFF_NS: u64 = 1_000_000_000;
/// How soon a slot whose port contains an error is looked at again.
const CONTAINED_NS: u64 = 100_000_000;
/// How long a program waits for a slot at most, in nanoseconds: a card
/// takes a few seconds, and other slots may come first.
const REQUEST_NS: u64 = 60_000_000_000;
/// The uncorrectable error of a link that goes down of itself, which in a
/// slot is a card pulled out.
const SURPRISE_DOWN: u32 = 1 << 5;
/// How many functions a card may have.
const FUNCTIONS: usize = 8;

/// The slot of a port, as the kernel runs it.
pub(super) struct Socket {
    /// The port's PCI Express capability's offset.
    express: usize,
    has: Has,
    /// What tells it from another slot of the same number.
    copy: AtomicU16,
    /// What the status register said since the thread last looked.
    events: Events,
    machine: SpinLock<slot::Slot>,
    /// Held while the control register is written.
    control: Mutex<()>,
    /// The configuration space of the card's functions.
    functions: Once<Mmio>,
    /// Held by the program whose request the thread answers.
    request: Mutex<()>,
    answer: SpinLock<Answer>,
}

/// Where a program's request stands.
enum Answer {
    /// There is none.
    None,
    /// The thread is to answer it.
    Wanted,
    /// How it went.
    Given(Result<(), Refusal>),
}

/// Why a program's request for a slot came to nothing.
#[derive(Clone, Debug)]
pub enum Refusal {
    /// No card is in the slot.
    Empty,
    /// The slot's latch is open.
    LatchOpen,
    /// The slot is busy with a card.
    Busy,
    /// The card is not let go.
    Kept(Kept),
    /// The card did not start, or something else failed; the log says why.
    Failed,
}

impl From<Refused> for Refusal {
    fn from(refused: Refused) -> Refusal {
        match refused {
            Refused::Empty => Refusal::Empty,
            Refused::LatchOpen => Refusal::LatchOpen,
            Refused::Busy => Refusal::Busy,
        }
    }
}

static THREAD: Once<ThreadRef> = Once::new();

/// Wakes the thread, for what a slot's interrupt handler collected.
pub(super) fn wake() {
    if let Some(thread) = THREAD.get() {
        sched::wake(thread);
    }
}

impl Socket {
    /// The slot of `entry`, if its card may come and go, and the firmware
    /// leaves that to the kernel.
    pub(super) fn of(entry: &Entry) -> Option<Socket> {
        let function = &entry.function;
        let capabilities = function.read16(entry.express + express::CAPABILITIES);
        let ours = entry.control & osc::HOTPLUG != 0
            && entry.port.is_downstream()
            && capabilities & register::IMPLEMENTED != 0;
        let has = Has(function.read32(entry.express + register::CAPABILITIES));
        (ours && has.0 != u32::MAX && has.hot_plug()).then(|| Socket {
            express: entry.express,
            has,
            copy: AtomicU16::new(0),
            events: Events::new(),
            machine: SpinLock::new(slot::Slot::new(false)),
            control: Mutex::new(()),
            functions: Once::new(),
            request: Mutex::new(()),
            answer: SpinLock::new(Answer::None),
        })
    }

    /// Has the slot of the port `function` tell of what happens to it,
    /// with interrupts if the port has a vector.
    pub(super) fn watch(&self, function: &Function, interrupts: bool) {
        // A fault from before the card had its power; one that lasts sets
        // the bit again.
        function.write16(self.express + register::STATUS, status::POWER_FAULT);
        self.write_control(function, |control| {
            let all = self.has.interrupts() | slot::control::COMMAND_COMPLETED;
            if interrupts { control & !all | self.has.interrupts() } else { control & !all }
        });
    }

    /// Takes what the slot's status register says happened, and returns
    /// whether there is news ([`Events::collect`]). From the port's
    /// interrupt handler, or the thread.
    pub(super) fn collect(&self, function: &Function) -> bool {
        let at = self.express + register::STATUS;
        self.events.collect(|| function.read16(at), |bits| function.write16(at, bits))
    }

    /// Clears the bit of a power fault that is known, once the slot's power
    /// is off. A bit that stays set is masked, since the port would tell of
    /// nothing else as long as it interrupts.
    fn clear_fault(&self, function: &Function) {
        let at = self.express + register::STATUS;
        let clear =
            self.events.power_is_off(|| function.read16(at), |bits| function.write16(at, bits));
        let enable = self.has.interrupts() & slot::control::POWER_FAULT;
        self.write_control(function, |control| {
            if control & slot::control::INTERRUPT == 0 {
                control
            } else if clear {
                control | enable
            } else {
                control & !enable
            }
        });
    }

    /// Changes the slot control register of the port `function`, and waits
    /// until it took effect.
    fn write_control(&self, function: &Function, change: impl FnOnce(u16) -> u16) {
        let _only = self.control.lock();
        let (at, status) = (self.express + register::CONTROL, self.express + register::STATUS);
        let old = function.read16(at);
        let new = change(old);
        if old == u16::MAX || new == old {
            return;
        }
        // The one before has completed: its bit is cleared, and set again
        // by this one.
        function.write16(status, status::COMMAND_COMPLETED);
        function.write16(at, new);
        if self.has.completes_commands() {
            // Some ports never say so for a change of the interrupts.
            wait(|| function.read16(status) & status::COMMAND_COMPLETED == 0, COMMAND_NS);
            function.write16(status, status::COMMAND_COMPLETED);
        }
    }

    /// Has the power light show how the slot stands.
    fn show(&self, function: &Function) {
        if self.has.power_light() {
            let light = self.machine.lock().light();
            self.write_control(function, |control| light.power(control));
        }
    }

    /// Switches the slot on.
    fn switch_on(&self, function: &Function) {
        self.show(function);
        if self.has.power() {
            self.clear_fault(function);
            self.write_control(function, |control| control & !slot::control::POWER_OFF);
        }
        // Its link may have been turned off by the firmware, with no card
        // there at boot.
        let link = self.express + express::LINK_CONTROL;
        let control = function.read16(link);
        if control & express::LINK_DISABLE != 0 {
            function.write16(link, control & !express::LINK_DISABLE);
        }
    }

    /// Switches the slot of `port` off, with its power light, in one write.
    /// The card's presence and link change with it, which is no news; but a
    /// card that is out, or was, is.
    fn switch_off(&self, port: &Port) {
        let function = &port.entry.function;
        let dark = |control: u16| {
            if self.has.power_light() { Light::Off.power(control) } else { control }
        };
        if !self.has.power() {
            self.write_control(function, dark);
            self.clear_fault(function);
            return;
        }
        self.write_control(function, |control| dark(control) | slot::control::POWER_OFF);
        let mut out = false;
        let end = sched::now_ns() + OFF_NS;
        while sched::now_ns() < end {
            out |= !self.is_present(function);
            sched::sleep_ns(READY_NS / 10);
        }
        // The fault first: the port tells of what comes next only once
        // every bit was clear.
        self.clear_fault(function);
        self.collect(function);
        self.events.drop_bits(status::PRESENCE_CHANGED | status::LINK_CHANGED);
        if out {
            self.events.add(status::PRESENCE_CHANGED);
        }
    }

    /// Whether the slot's status register says a card is in it.
    fn is_present(&self, function: &Function) -> bool {
        let now = function.read16(self.express + register::STATUS);
        now != u16::MAX && now & status::PRESENT != 0
    }

    /// What the slot of `port` looks like now.
    fn seen(&self, port: &Port) -> Seen {
        let now = port.entry.function.read16(self.express + register::STATUS);
        Seen {
            card: self.is_present(&port.entry.function) || port.link_up() == Some(true),
            latch_open: self.has.latch() && now & status::LATCH_OPEN != 0,
        }
    }

    /// The configuration space of the card's functions behind `port`,
    /// mapped the first time it is asked for.
    fn functions(&self, port: &Port) -> Option<&Mmio> {
        if let Some(functions) = self.functions.get() {
            return Some(functions);
        }
        let phys = config_address(first_function(&port.entry)?)?;
        let window = <Arch as Devices>::map_device(phys, FUNCTIONS * CONFIG_SIZE)?;
        self.functions.set(window).ok()
    }
}

/// Where the card behind `port` has its first function; `None` for a port
/// the firmware gave no bus.
fn first_function(port: &Entry) -> Option<Address> {
    let (bus, _) = port.below.filter(|&(first, _)| first != 0)?;
    Some(Address { segment: port.address().segment, bus, device: 0, function: 0 })
}

/// A slot whose card may come and go, for its files.
#[derive(Clone, Copy)]
pub struct Slot {
    port: &'static Port,
    socket: &'static Socket,
}

impl fmt::Display for Slot {
    /// Its number on the chassis; a second slot with the same number has
    /// `-1` after it, as on Linux.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.socket.has.number())?;
        match self.socket.copy.load(Ordering::Relaxed) {
            0 => Ok(()),
            copy => write!(f, "-{copy}"),
        }
    }
}

/// The slots whose cards may come and go.
pub fn slots() -> impl Iterator<Item = Slot> {
    port::ports().iter().filter_map(|port| Some(Slot { port, socket: port.slot.as_ref()? }))
}

/// The slot the function at `address` is in, if its card may come and go.
pub fn slot_above(address: Address) -> Option<Slot> {
    let port = port::above(address)?;
    Some(Slot { port, socket: port.slot.as_ref()? })
}

impl Slot {
    /// Where the card's functions are: segment, bus and device.
    pub fn address(self) -> Address {
        let port = &self.port.entry;
        first_function(port).unwrap_or(Address { bus: 0, device: 0, function: 0, ..port.address() })
    }

    /// Whether a card is in it.
    pub fn has_card(self) -> bool {
        self.socket.seen(self.port).card
    }

    /// Whether its latch is open; `None` for a slot without a sensor.
    pub fn latch_open(self) -> Option<bool> {
        self.socket.has.latch().then(|| self.socket.seen(self.port).latch_open)
    }

    /// How it stands.
    pub fn state(self) -> State {
        self.socket.machine.lock().state()
    }

    /// Whether its card runs, or is being let go of.
    pub fn is_on(self) -> bool {
        matches!(self.state(), State::On | State::Stopping)
    }

    /// What its attention light shows; `None` for a slot without one.
    pub fn attention(self) -> Option<Light> {
        let control = self.port.entry.function.read16(self.socket.express + register::CONTROL);
        self.socket.has.attention_light().then(|| Light::of_attention(control))
    }

    /// Has its attention light show `light`; false for a slot without one.
    pub fn set_attention(self, light: Light) -> bool {
        if !self.socket.has.attention_light() {
            return false;
        }
        self.socket.write_control(&self.port.entry.function, |control| light.attention(control));
        true
    }

    /// Starts its card, or has the card let go of and the slot switched
    /// off, and waits until that is done.
    ///
    /// # Errors
    ///
    /// Why it was not.
    pub fn set_power(self, on: bool) -> Result<(), Refusal> {
        let Slot { port, socket } = self;
        let _one = socket.request.lock();
        let seen = socket.seen(port);
        {
            let mut machine = socket.machine.lock();
            if !machine.ask(on, seen)? {
                return Ok(());
            }
            *socket.answer.lock() = Answer::Wanted;
        }
        wake();
        let key = core::ptr::from_ref(&socket.answer) as usize;
        let deadline = sched::now_ns().saturating_add(REQUEST_NS);
        sched::wait::wait_until_or_timeout(key, "pci-slot", deadline, || {
            !matches!(*socket.answer.lock(), Answer::Wanted)
        });
        match core::mem::replace(&mut *socket.answer.lock(), Answer::None) {
            Answer::Given(result) => result,
            _ => Err(Refusal::Busy),
        }
    }

    /// Its card's functions the kernel lists, with all that is behind a
    /// bridge of the card, as their drivers let go of them; `None` without
    /// memory for the list.
    fn listed(self) -> Option<Vec<Address, Kmalloc>> {
        let mut listed = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
        let mut room = true;
        let port = &self.port.entry;
        disk::pci_functions(|function| {
            if slot::is_behind(function.address, port.address(), port.below) {
                room &= listed.try_reserve(1).is_ok();
                let _ = listed.push_within_capacity(function.address);
            }
        });
        slot::deepest_first(&mut listed);
        room.then_some(listed)
    }

    /// Whether the kernel lists a function of its card, or cannot tell.
    fn has_listed(self) -> bool {
        self.listed().is_none_or(|listed| !listed.is_empty())
    }

    /// Does what there is to do in the slot, until there is nothing more;
    /// returns when to look again if nothing happens before. From the
    /// thread.
    fn turn(self) -> Option<u64> {
        let Slot { port, socket } = self;
        let _card = port.card.lock();
        // The port holds its link down until the error was read, whose
        // thread then sees to the card.
        if port.is_containing() {
            return Some(sched::now_ns().saturating_add(CONTAINED_NS));
        }
        let function = &port.entry.function;
        let mut outcome = Ok(());
        loop {
            if port.polled() || socket.events.is_failed() {
                socket.collect(function);
            }
            let happened = socket.events.take();
            let seen = socket.seen(port);
            let (before, action, state) = {
                let mut machine = socket.machine.lock();
                let before = machine.state();
                let action = machine.next(happened, seen, sched::now_ns());
                (before, action, machine.state())
            };
            if happened.button {
                self.tell_button(before, state);
            }
            if happened.card && !seen.card {
                self.darken();
            }
            if happened.power_fault {
                error!("PCIe: slot {self}: its power failed; it stays off until its card was out");
            }
            match action {
                Action::Nothing => {
                    self.answer(outcome);
                    return socket.machine.lock().deadline();
                }
                Action::Show => {}
                Action::Start => {
                    let runs = self.start();
                    outcome = if runs { Ok(()) } else { Err(Refusal::Failed) };
                    socket.machine.lock().started(runs);
                }
                Action::LetGo => {
                    outcome = self.let_go();
                    socket.machine.lock().let_go(outcome.is_ok());
                }
                Action::GiveUp => {
                    self.give_up();
                    outcome = Err(Refusal::Failed);
                    socket.machine.lock().gone(sched::now_ns());
                }
                Action::SwitchOff => {
                    socket.switch_off(port);
                    outcome = Err(Refusal::Failed);
                }
                Action::Look => {
                    let same = port.wait_for_link(true) && {
                        sched::sleep_ns(READY_NS);
                        revive(port)
                    };
                    if !same {
                        self.give_up();
                    }
                    socket.machine.lock().looked(same, sched::now_ns());
                }
            }
            socket.show(function);
        }
    }

    /// Answers the program that waits for the slot, if its request was
    /// seen to.
    fn answer(self, outcome: Result<(), Refusal>) {
        let machine = self.socket.machine.lock();
        let mut answer = self.socket.answer.lock();
        if matches!(*answer, Answer::Wanted) && !machine.is_asked() {
            *answer = Answer::Given(outcome);
            drop((answer, machine));
            sched::wait::wake_all(core::ptr::from_ref(&self.socket.answer) as usize);
        }
    }

    /// The card is out: the light at its bay has shown where it is.
    fn darken(self) {
        if let Some(light) = light_of(self.address()).filter(BayLight::is_lit) {
            light.set(false);
        }
    }

    /// Logs what a press of the button did.
    fn tell_button(self, before: State, now: State) {
        match (before, now) {
            (State::On, State::Stopping) => info!(
                "PCIe: slot {self}: its button was pressed: its card is let go in 5 s, unless \
                 it is pressed again"
            ),
            (State::Off | State::Fault, State::Starting) => info!(
                "PCIe: slot {self}: its button was pressed: its card starts in 5 s, unless it is \
                 pressed again"
            ),
            (State::Stopping, State::On) | (State::Starting, State::Off) => {
                info!("PCIe: slot {self}: its button was pressed again: nothing is done");
            }
            _ => {}
        }
    }

    /// Starts the slot's card; returns whether it runs. A card none of
    /// whose functions has a driver runs too.
    fn start(self) -> bool {
        let Slot { port, socket } = self;
        if self.has_listed() {
            error!(
                "PCIe: slot {self}: the driver of the card that was in it still has it; another \
                 card can be used there once the machine restarts"
            );
            return false;
        }
        link::start_anew(&port.entry);
        socket.switch_on(&port.entry.function);
        match self.set_up() {
            Ok(count) => {
                // An error of the port before was of the card before.
                port.entry.failed.store(false, Ordering::Relaxed);
                info!(
                    "PCIe: slot {self}: a card with {count} function{} is in",
                    if count == 1 { "" } else { "s" }
                );
                true
            }
            Err(why) => {
                error!("PCIe: slot {self}: its card is not used: {why}");
                socket.switch_off(port);
                false
            }
        }
    }

    /// Waits for the card, finds its functions, gives them addresses and
    /// gives them to their drivers. Returns how many there are.
    fn set_up(self) -> Result<usize, TextBuf<96>> {
        let Slot { port, socket } = self;
        let words = |why: fmt::Arguments<'_>| {
            let mut text = TextBuf::<96>::new();
            let _ = text.write_fmt(why);
            text
        };
        if !port.wait_for_link(true) {
            return Err(words(format_args!("its link did not come up")));
        }
        sched::sleep_ns(READY_NS);
        let window = socket
            .functions(port)
            .ok_or_else(|| words(format_args!("the firmware gave the slot no bus number")))?;
        let config = |index: usize| window.window(index * CONFIG_SIZE, CONFIG_SIZE);
        let first = config(0).ok_or_else(|| words(format_args!("it has no functions")))?;
        if !wait(|| !Function::answers(&first), ANSWER_NS) {
            return Err(words(format_args!("it did not answer")));
        }
        let mut functions: Vec<Function, Kmalloc> = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
        functions
            .try_reserve_exact(FUNCTIONS)
            .map_err(|_| words(format_args!("there is no memory for it")))?;
        for index in 0..FUNCTIONS {
            let address = Address { function: index as u8, ..self.address() };
            let found = config(index).and_then(|config| Function::probe(address, config));
            let Some(function) = found else { continue };
            if function.header_type() != 0 {
                let why = "it has a bridge, which would need bus numbers";
                return Err(words(format_args!("{why}")));
            }
            let _ = functions.push_within_capacity(function);
            if functions.first().is_some_and(|first| !first.multifunction()) {
                break;
            }
        }
        let bridge = &port.entry.function;
        card::place(&mut functions, Windows::of(bridge)).map_err(|none| {
            words(format_args!(
                "the firmware left the slot no room for the {} KiB of its BAR {}",
                none.size / 1024,
                none.bar
            ))
        })?;
        fit_packets(&port.entry, &functions).map_err(|why| words(format_args!("{why}")))?;
        bridge.set_command(bridge.command() | command::MEMORY | command::BUS_MASTER);
        for function in &functions {
            disk::add_function(function, port.entry.numa_root);
        }
        disk::pci_functions(|found| {
            let ours = functions.iter().any(|function| function.address() == found.address);
            if let Some(entry) =
                found.now().filter(|_| ours).and_then(|now| super::entry_of(found, now))
            {
                if entry.native() {
                    aer::enable_reporting(&entry);
                }
                super::add(entry);
            }
        });
        link::settle(&port.entry);
        for function in &functions {
            if !disk::bind_added(function) {
                info!(
                    "PCIe: slot {self}: {} has no driver that takes it while the machine runs",
                    function.address()
                );
            }
        }
        for entry in super::entries(|entry| entry.is_below(&port.entry)) {
            entry.keep_settings();
        }
        Ok(functions.len())
    }

    /// Has the drivers of the slot's card let go of it, and switches the
    /// slot off.
    fn let_go(self) -> Result<(), Refusal> {
        let Some(functions) = self.listed() else {
            warn!("PCIe: slot {self}: its card is not let go: out of memory");
            return Err(Refusal::Failed);
        };
        if let Err(kept) = disk::let_go(&functions) {
            match &kept {
                Kept::InUse(name) => {
                    warn!("PCIe: slot {self}: its card is not let go: {name} is in use");
                }
                Kept::Driver(driver) => warn!(
                    "PCIe: slot {self}: its card is not let go: {driver} cannot let go of a \
                     device while the machine runs"
                ),
            }
            return Err(Refusal::Kept(kept));
        }
        for entry in super::entries(|entry| entry.is_below(&self.port.entry)) {
            let off = command::IO | command::MEMORY | command::BUS_MASTER;
            entry.function.set_command(entry.function.command() & !off | command::INTX_DISABLE);
        }
        Slot::forget(&functions);
        self.socket.switch_off(self.port);
        info!("PCIe: slot {self}: its card was let go and can be taken out");
        Ok(())
    }

    /// The card is gone, or is not the one that was there: its drivers give
    /// up on it, and the slot is switched off.
    fn give_up(self) {
        warn!("PCIe: slot {self}: its card is gone while it was in use");
        let Some(functions) = self.listed() else {
            // They stay listed, so another card is not started in the slot.
            error!("PCIe: slot {self}: out of memory; its drivers do not give up on its card");
            self.socket.switch_off(self.port);
            return;
        };
        for &address in &functions {
            disk::give_up(address);
            if !disk::leaves(address)
                && let Some(entry) = super::entry(address)
            {
                entry.failed.store(true, Ordering::Relaxed);
            }
        }
        Slot::forget(&functions);
        self.socket.switch_off(self.port);
    }

    /// Takes `functions` off the lists, but for those whose driver cannot
    /// let go.
    fn forget(functions: &[Address]) {
        for &address in functions.iter().filter(|&&address| disk::leaves(address)) {
            disk::remove_function(address);
            super::remove(address);
        }
    }
}

/// Has the packets the port sends to `functions` and they to it be no
/// larger than both take (Max Payload Size; PCIe 6.0, 7.5.3.4): the card's
/// setting follows the port's, and a root port's the card's.
fn fit_packets(port: &Entry, functions: &[Function]) -> Result<(), &'static str> {
    use radix_hw::pci::capability;
    use radix_hw::pcie::PortType;
    let control = port.express + express::DEVICE_CONTROL;
    let mut size = express::packet_size(port.function.read16(control));
    let express_of = |function: &Function| function.find_capability(capability::EXPRESS);
    let most = |function: &Function| {
        let at = express_of(function)?;
        Some(express::largest_packet(function.read32(at + express::DEVICE_CAPABILITIES)))
    };
    let least = functions.iter().filter_map(most).min().unwrap_or(size);
    if least < size {
        if port.port != PortType::RootPort {
            return Err("it takes smaller packets than its switch sends");
        }
        size = least;
        let old = port.function.read16(control);
        port.function.write16(control, express::with_packet_size(old, size));
    }
    for function in functions {
        if let Some(at) = express_of(function) {
            let control = at + express::DEVICE_CONTROL;
            let old = function.read16(control);
            function.write16(control, express::with_packet_size(old, size));
        }
    }
    Ok(())
}

/// Tells the slots apart, sees which have their card, and starts the
/// thread that runs them.
pub(super) fn start() {
    let mut count = 0;
    for (index, slot) in slots().enumerate() {
        let Slot { port, socket } = slot;
        let number = socket.has.number();
        let same = slots().take(index).filter(|other| other.socket.has.number() == number).count();
        socket.copy.store(same as u16, Ordering::Relaxed);
        // A card pulled out takes its link down, which is no error.
        if let Some((at, _)) = &port.entry.aer
            && port.entry.native()
        {
            let mask = at + aer_regs::UNCORRECTABLE_MASK;
            let masked = port.entry.function.read32(mask);
            port.entry.function.write32(mask, masked | SURPRISE_DOWN);
        }
        // What the scan found runs. A card it did not find has no power
        // yet, or came since.
        let runs = slot.has_listed();
        *socket.machine.lock() = slot::Slot::new(runs);
        if slot.has_card() != runs {
            socket.events.add(status::PRESENCE_CHANGED);
        }
        socket.show(&port.entry.function);
        count += 1;
    }
    if count == 0 {
        return;
    }
    if let Err(err) = sched::spawn("pcie-hotplug", run, 0, Options::new()) {
        error!("PCIe: could not start the thread `pcie-hotplug`: {err}; cards stay as they are");
        return;
    }
    let plural = if count == 1 { "" } else { "s" };
    info!("PCIe: {count} slot{plural} whose card may come and go while the machine runs");
}

/// The `pcie-hotplug` thread: runs the slots, one after another.
fn run(_: usize) {
    if let Some(me) = sched::current() {
        let _ = THREAD.set(me);
    }
    let polled = slots().any(|slot| slot.port.polled());
    loop {
        let look = polled.then(|| sched::now_ns().saturating_add(POLL_NS));
        let turns = slots().filter_map(Slot::turn);
        match turns.chain(look).min() {
            Some(next) => sched::block_until(next, "pcie-hotplug"),
            None => sched::block("pcie-hotplug"),
        }
    }
}

/// Starts every card that is in a slot and does not run: one let go
/// before, or that did not start.
pub fn rescan() {
    for slot in slots().filter(|slot| slot.has_card()) {
        // Why not is in the log.
        let _ = slot.set_power(true);
    }
}
