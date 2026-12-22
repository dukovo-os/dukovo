// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The firmware's power devices, through uACPI (Phase 11c, ADR 0201):
//! batteries (`PNP0C0A`), AC adapters (`ACPI0003`), lids (`PNP0C0D`) and
//! power buttons of the namespace (`PNP0C0C`), found once the namespace is
//! initialized.
//!
//! A battery's description (`_BIX`, else `_BIF`) is read when it is found
//! and again after the firmware notifies 0x81; its state (`_BST`) when one
//! of its files is read, at most once a second as Linux's `cache_time`
//! has it, and at once after a notify of 0x80 or 0x81, and after an
//! adapter's notify, since much firmware notifies only the adapter when
//! the charger is pulled. While a battery charges or discharges the
//! thread `battery` reads it again on a timer (`radix_uacpi::supply`).
//! An adapter's `_PSR` and a lid's `_LID` are read at each look.
//! `/kernel/class/power_supply` shows the batteries and adapters in
//! Linux's layout (`fs::sysfs`), and `/processes/acpi/button/lid` the
//! lids (`fs::procfs`). AML is never run under a lock: on a laptop it
//! reads the embedded controller, which takes milliseconds.
//!
//! Every read counts what moved, in `/kernel/supply_changes`
//! (`fs::device_changes`): an adapter that went online or offline, a
//! battery whose status or whole percent changed, or that came or went.
//!
//! Each lid is an input device, `Lid Switch`, on `BUS_HOST`, with the
//! switch SW_LID (1 is closed). Its first state is read from `_LID`, and a
//! notify reports only a change, since firmware also notifies when
//! nothing changed. Look in `/kernel/class/input/state` and
//! `/processes/acpi/button/lid/*/state` when a closed lid is not heard.

use core::ffi::CStr;
use core::fmt::{self, Write};
use core::sync::atomic::{AtomicBool, Ordering};

use radix_abi::input::{BUS_HOST, EV_SW, SW_LID};
use radix_hal::Timer;
use radix_klog::{TextBuf, error, info, warn};
use radix_sync::{Once, SpinLock};
use radix_uacpi::power::{Info, State};
use radix_uacpi::supply::{self, Look, Supplies};
use radix_uacpi::{Node, NodeName};

use crate::input::{self, About, Few, Said};
use crate::sched::{self, Options, ThreadRef};
use crate::{Arch, fs};

const MAX_BATTERIES: usize = supply::BATTERIES;
const MAX_ADAPTERS: usize = supply::ADAPTERS;
pub const MAX_LIDS: usize = 2;
const MAX_BUTTONS: usize = 2;

/// How long a battery's state is kept before a look reads it again.
const STATE_LIFE_NS: u64 = 1_000_000_000;

/// `_STA`: a battery is in its bay.
const BATTERY_PRESENT: u64 = 1 << 4;

/// Notify values: a battery's or adapter's state changed; a battery's
/// description changed (another battery, or a new full capacity).
const STATUS_CHANGED: u64 = 0x80;
const INFO_CHANGED: u64 = 0x81;

/// A battery.
pub struct Battery {
    node: Node,
    name: NodeName,
    /// Its place in [`SUPPLIES`].
    index: usize,
    info_stale: AtomicBool,
    state_stale: AtomicBool,
    last: SpinLock<Reading>,
}

/// What a battery said when last read.
#[derive(Clone, Copy, Default)]
pub struct Reading {
    /// Whether it is in its bay.
    pub present: bool,
    pub info: Option<Info>,
    pub state: Option<State>,
    /// When the state was read.
    read_ns: u64,
}

/// An AC adapter.
pub struct Adapter {
    node: Node,
    name: NodeName,
    /// Its place in [`SUPPLIES`].
    index: usize,
}

/// A lid.
pub struct Lid {
    node: Node,
    name: NodeName,
    /// Its input device's number, if the input hub had room for it.
    input: Once<u32>,
    /// Whether it last said it was closed.
    closed: AtomicBool,
}

static BATTERIES: [Once<Battery>; MAX_BATTERIES] = [const { Once::new() }; MAX_BATTERIES];
static ADAPTERS: [Once<Adapter>; MAX_ADAPTERS] = [const { Once::new() }; MAX_ADAPTERS];
static LIDS: [Once<Lid>; MAX_LIDS] = [const { Once::new() }; MAX_LIDS];
static BUTTONS: [Once<Node>; MAX_BUTTONS] = [const { Once::new() }; MAX_BUTTONS];

/// What the batteries and adapters last said, from which the change
/// count and the timer follow. Its lock is held for no AML and no log.
static SUPPLIES: SpinLock<Supplies> = SpinLock::new(Supplies::new());

/// The thread `battery`, which reads the batteries on the timer.
static WATCH: Once<ThreadRef> = Once::new();

/// What a press of a power button of the namespace calls.
static PRESSED: Once<fn()> = Once::new();

/// The batteries found.
pub fn batteries() -> impl Iterator<Item = &'static Battery> {
    BATTERIES.iter().map_while(Once::get)
}

/// The AC adapters found.
pub fn adapters() -> impl Iterator<Item = &'static Adapter> {
    ADAPTERS.iter().map_while(Once::get)
}

/// The lids found.
pub fn lids() -> impl Iterator<Item = &'static Lid> {
    LIDS.iter().map_while(Once::get)
}

/// Puts the devices with `hid` into `slots`, in the order uACPI finds
/// them, each made from its place in the list and its node.
fn collect<T>(hid: &CStr, what: &str, slots: &'static [Once<T>], make: impl Fn(usize, Node) -> T) {
    let mut count = 0;
    radix_uacpi::find_devices(hid, &mut |node| {
        if let Some(slot) = slots.get(count) {
            let _ = slot.set(make(count, node));
        }
        count += 1;
    });
    if count > slots.len() {
        warn!("ACPI: the firmware has {count} {what}; the kernel shows the first {}", slots.len());
    }
}

/// Finds the devices, hears their notifies and logs what they are and
/// say. Called once, once uACPI has started.
pub fn find() {
    collect(c"PNP0C0A", "batteries", &BATTERIES, |index, node| Battery {
        node,
        name: node.name_text(),
        index,
        info_stale: AtomicBool::new(true),
        state_stale: AtomicBool::new(true),
        last: SpinLock::new(Reading::default()),
    });
    collect(c"ACPI0003", "AC adapters", &ADAPTERS, |index, node| Adapter {
        node,
        name: node.name_text(),
        index,
    });
    collect(c"PNP0C0D", "lids", &LIDS, |_, node| Lid {
        node,
        name: node.name_text(),
        input: Once::new(),
        closed: AtomicBool::new(false),
    });
    collect(c"PNP0C0C", "power buttons", &BUTTONS, |_, node| node);

    for battery in batteries() {
        listen(battery.node, battery.name, battery_notified);
        let mut line = Line::new();
        let _ = battery.read().describe(&mut line);
        info!("Power: {}: {}", battery.name, line.as_str());
    }
    for adapter in adapters() {
        listen(adapter.node, adapter.name, adapter_notified);
        let state = match adapter.read() {
            Some(true) => "plugged in",
            Some(false) => "unplugged",
            None => "that does not say whether it is plugged in",
        };
        info!("Power: {}: an AC adapter, {state}", adapter.name);
    }
    for lid in lids() {
        listen(lid.node, lid.name, lid_notified);
        let open = lid.open();
        match open {
            Some(open) => info!("Lid: {} is {}", lid.name, if open { "open" } else { "closed" }),
            None => info!("Lid: {} does not say whether it is open", lid.name),
        }
        lid.add_input(open);
    }
    start_watching();
}

/// Starts the thread `battery`, if there are batteries.
fn start_watching() {
    if batteries().next().is_none() {
        return;
    }
    match sched::spawn("battery", watch, 0, Options::new()) {
        Ok(thread) => {
            let _ = WATCH.set(thread);
        }
        Err(err) => error!("Power: could not start the thread that reads the batteries: {err}"),
    }
}

/// Reads the batteries again as often as [`Supplies::next_read_ns`] says,
/// and sleeps while it says none is due: until it is woken, which an
/// adapter's or a battery's notify does once it has read what changed.
fn watch(_: usize) {
    loop {
        let due = SUPPLIES.lock().next_read_ns();
        match due {
            Some(at) if Arch::now_ns() >= at => read_batteries_again(),
            Some(at) => sched::block_until(at, "battery"),
            None => sched::block("battery"),
        }
    }
}

/// Wakes the thread `battery` to work out when it reads next.
fn wake_watch() {
    if let Some(thread) = WATCH.get() {
        sched::wake(thread);
    }
}

/// Whether the machine runs on a battery with at most `percent` left, by
/// what the batteries and adapters last said.
pub fn on_low_battery(percent: u32) -> bool {
    SUPPLIES.lock().low(percent)
}

/// Reads the state of every battery again, though a second has not gone.
pub fn read_batteries_again() {
    for battery in batteries() {
        battery.state_stale.store(true, Ordering::Release);
        let _ = battery.read();
    }
}

fn listen(node: Node, name: NodeName, handler: fn(Node, u64)) {
    if let Err(err) = node.on_notify(handler) {
        warn!("ACPI: {name}'s changes cannot be heard: {err}");
    }
}

/// Hears the power buttons of the namespace: each press calls `pressed`,
/// in the notify thread. Returns their names, as `PWRB`, joined by "and".
pub fn power_buttons(pressed: fn()) -> Option<Line> {
    let _ = PRESSED.set(pressed);
    let mut names = Line::new();
    for button in BUTTONS.iter().map_while(Once::get) {
        if button.on_notify(button_notified).is_ok() {
            let and = if names.as_str().is_empty() { "" } else { " and " };
            let _ = write!(names, "{and}{}", button.name_text());
        }
    }
    (!names.as_str().is_empty()).then_some(names)
}

fn button_notified(_: Node, value: u64) {
    if value == STATUS_CHANGED
        && let Some(pressed) = PRESSED.get()
    {
        pressed();
    }
}

fn battery_notified(node: Node, value: u64) {
    let Some(battery) = batteries().find(|battery| battery.node == node) else { return };
    if value == INFO_CHANGED {
        battery.info_stale.store(true, Ordering::Release);
    }
    if value == STATUS_CHANGED || value == INFO_CHANGED {
        battery.state_stale.store(true, Ordering::Release);
        let _ = battery.read();
        crate::sleep::supplies_were_read();
        wake_watch();
    }
}

/// An adapter's notify says that the mains changed, and much firmware
/// says nothing of the battery then: `_PSR` and every battery are read
/// again, and the thread `battery` finds out whether a battery now
/// charges or discharges.
fn adapter_notified(node: Node, value: u64) {
    let Some(adapter) = adapters().find(|adapter| adapter.node == node) else { return };
    if value != STATUS_CHANGED {
        return;
    }
    if let Some(online) = adapter.read() {
        info!("Power: {} is {}", adapter.name, if online { "plugged in" } else { "unplugged" });
    }
    read_batteries_again();
    crate::sleep::supplies_were_read();
    wake_watch();
}

fn lid_notified(node: Node, value: u64) {
    let Some(lid) = lids().find(|lid| lid.node == node) else { return };
    if value == STATUS_CHANGED
        && let Some(open) = lid.open()
    {
        info!("Lid: {} {}", lid.name, if open { "opened" } else { "closed" });
        lid.report(open);
    }
}

/// The description: `_BIX`, or `_BIF` on firmware older than ACPI 4.0.
fn read_info(node: Node) -> Option<Info> {
    match node.package(c"_BIX", |fields| Info::from_bix(fields)) {
        Ok(Some(info)) => Some(info),
        _ => node.package(c"_BIF", |fields| Info::from_bif(fields)).ok().flatten(),
    }
}

impl Battery {
    /// Its name, as `BAT0`.
    pub fn name(&self) -> &str {
        self.name.as_str()
    }

    /// What it says now: read again if a second old or notified of.
    pub fn read(&self) -> Reading {
        let now = Arch::now_ns();
        let last = *self.last.lock();
        let old = last.read_ns == 0 || now.saturating_sub(last.read_ns) >= STATE_LIFE_NS;
        let state_stale = self.state_stale.swap(false, Ordering::AcqRel);
        let info_stale = self.info_stale.swap(false, Ordering::AcqRel);
        if !old && !state_stale && !info_stale {
            return last;
        }
        // A battery without `_STA` is always there.
        let present =
            !matches!(self.node.integer(c"_STA"), Ok(status) if status & BATTERY_PRESENT == 0);
        let mut fresh = Reading { present, read_ns: now.max(1), ..Reading::default() };
        if present {
            fresh.info =
                if info_stale || last.info.is_none() { read_info(self.node) } else { last.info };
            fresh.state =
                self.node.package(c"_BST", |fields| State::from_bst(fields)).ok().flatten();
        }
        if fresh.info.is_none() && present {
            // Try again at the next look.
            self.info_stale.store(true, Ordering::Release);
        }
        let look = Look::of(present, fresh.info.as_ref(), fresh.state.as_ref());
        // The notify thread, the battery thread and readers of its files
        // read it at once: a read that began before the one kept says an
        // older state, and is not kept or counted. What is kept and what
        // is counted move together, under the one lock.
        let changed = {
            let mut kept = self.last.lock();
            if kept.read_ns > fresh.read_ns {
                return *kept;
            }
            *kept = fresh;
            SUPPLIES.lock().battery_read(self.index, look, now)
        };
        if changed {
            fs::device_changes::SUPPLIES.changed();
        }
        fresh
    }
}

impl Reading {
    /// One line on what it is and does, for the log.
    fn describe(&self, f: &mut dyn Write) -> fmt::Result {
        if !self.present {
            return f.write_str("an empty battery bay");
        }
        let Some(info) = self.info else {
            return f.write_str("a battery that does not say what it is");
        };
        let unit = if info.amperes { "mAh" } else { "mWh" };
        write!(f, "a {} battery", info.technology())?;
        if let Some(full) = info.capacity() {
            write!(f, " of {full} {unit}")?;
            if let Some(design) = info.design_capacity.filter(|&d| d != full) {
                write!(f, " ({design} {unit} new)")?;
            }
        }
        if let Some(state) = self.state {
            if let Some(percent) = state.percent(&info) {
                write!(f, ", {percent} % charged")?;
            }
            let status = match state.status(&info) {
                "Discharging" => "discharging",
                "Charging" => "charging",
                "Full" => "full",
                _ => "not charging",
            };
            write!(f, ", {status}")?;
        }
        Ok(())
    }
}

impl Adapter {
    /// Its name, as `ADP1`.
    pub fn name(&self) -> &str {
        self.name.as_str()
    }

    /// Whether it is plugged in (`_PSR`).
    pub fn online(&self) -> Option<bool> {
        self.node.integer(c"_PSR").ok().map(|online| online != 0)
    }

    /// Reads `_PSR`, which counts a change in `/kernel/supply_changes`.
    fn read(&self) -> Option<bool> {
        let online = self.online();
        if SUPPLIES.lock().adapter_read(self.index, online) {
            fs::device_changes::SUPPLIES.changed();
        }
        online
    }
}

impl Lid {
    /// Its name, as `LID0`.
    pub fn name(&self) -> &str {
        self.name.as_str()
    }

    /// Whether it is open (`_LID`).
    pub fn open(&self) -> Option<bool> {
        self.node.integer(c"_LID").ok().map(|open| open != 0)
    }

    /// Makes the input device `Lid Switch` of this lid, which says it is
    /// closed if `open` says so: a lid that does not say is taken to be
    /// open.
    fn add_input(&self, open: Option<bool>) {
        let mut place = TextBuf::<32>::new();
        let _ = write!(place, "acpi-{}", self.name);
        let mut about = About::new(BUS_HOST, "Lid Switch", place.as_str());
        about.switches = Few::of(&[SW_LID]);
        let Some(number) = input::add(&about) else { return };
        let _ = self.input.set(number);
        if open == Some(false) {
            self.report(false);
        }
    }

    /// Tells the input hub that the lid is `open` now, if that is not
    /// what it said last.
    fn report(&self, open: bool) {
        let Some(&number) = self.input.get() else { return };
        let closed = !open;
        if self.closed.swap(closed, Ordering::AcqRel) == closed {
            return;
        }
        let said = Said { kind: EV_SW, code: SW_LID, value: i32::from(closed) };
        input::frame(number, Arch::now_ns(), &[said]);
    }
}

/// The files of a battery's directory in `/kernel/class/power_supply`,
/// as Linux's ACPI battery has them: energies and powers for a battery
/// that counts in milliwatts, charges and currents for one in
/// milliamperes.
pub fn battery_files(battery: &Battery) -> &'static [(&'static str, BatteryFile)] {
    use BatteryFile::*;
    const WATTS: &[(&str, BatteryFile)] = &[
        ("type", Type),
        ("present", Present),
        ("status", Status),
        ("capacity", Capacity),
        ("capacity_level", CapacityLevel),
        ("technology", Technology),
        ("cycle_count", CycleCount),
        ("voltage_min_design", VoltageMinDesign),
        ("voltage_now", VoltageNow),
        ("energy_full_design", FullDesign),
        ("energy_full", Full),
        ("energy_now", Now),
        ("power_now", Rate),
        ("model_name", Model),
        ("manufacturer", Maker),
        ("serial_number", Serial),
    ];
    const AMPERES: &[(&str, BatteryFile)] = &[
        ("type", Type),
        ("present", Present),
        ("status", Status),
        ("capacity", Capacity),
        ("capacity_level", CapacityLevel),
        ("technology", Technology),
        ("cycle_count", CycleCount),
        ("voltage_min_design", VoltageMinDesign),
        ("voltage_now", VoltageNow),
        ("charge_full_design", FullDesign),
        ("charge_full", Full),
        ("charge_now", Now),
        ("current_now", Rate),
        ("model_name", Model),
        ("manufacturer", Maker),
        ("serial_number", Serial),
    ];
    let amperes = battery.last.lock().info.is_some_and(|info| info.amperes);
    if amperes { AMPERES } else { WATTS }
}

/// One of a battery's files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatteryFile {
    Type,
    Present,
    Status,
    Capacity,
    CapacityLevel,
    Technology,
    CycleCount,
    VoltageMinDesign,
    VoltageNow,
    FullDesign,
    Full,
    Now,
    Rate,
    Model,
    Maker,
    Serial,
}

/// Writes `file` of `battery`, a line, in Linux's units: micro-. A value
/// the battery does not know, or any but `type` and `present` while its
/// bay is empty, is an error, as Linux's ENODEV.
pub fn write_battery_file(
    battery: &Battery,
    file: BatteryFile,
    text: &mut dyn Write,
) -> fmt::Result {
    use BatteryFile::*;
    let reading = battery.read();
    match file {
        Type => return writeln!(text, "Battery"),
        Present => return writeln!(text, "{}", u8::from(reading.present)),
        _ => {}
    }
    let (Some(info), true) = (reading.info, reading.present) else { return Err(fmt::Error) };
    let micro = |value: Option<u32>| value.map(|v| u64::from(v) * 1000).ok_or(fmt::Error);
    let state = reading.state;
    match file {
        Status => writeln!(text, "{}", state.ok_or(fmt::Error)?.status(&info)),
        Capacity => writeln!(text, "{}", state.and_then(|s| s.percent(&info)).ok_or(fmt::Error)?),
        CapacityLevel => writeln!(text, "{}", state.ok_or(fmt::Error)?.level(&info)),
        Technology => writeln!(text, "{}", info.technology()),
        CycleCount => writeln!(text, "{}", info.cycle_count.ok_or(fmt::Error)?),
        VoltageMinDesign => writeln!(text, "{}", micro(info.design_voltage)?),
        VoltageNow => writeln!(text, "{}", micro(state.and_then(|s| s.voltage))?),
        FullDesign => writeln!(text, "{}", micro(info.design_capacity)?),
        Full => writeln!(text, "{}", micro(info.capacity())?),
        Now => writeln!(text, "{}", micro(state.and_then(|s| s.remaining))?),
        Rate => writeln!(text, "{}", micro(state.and_then(|s| s.rate))?),
        Model => writeln!(text, "{}", info.model.as_str()),
        Maker => writeln!(text, "{}", info.maker.as_str()),
        Serial => writeln!(text, "{}", info.serial.as_str()),
        Type | Present => Ok(()),
    }
}

/// A line of text for the log, on the stack.
pub type Line = radix_klog::TextBuf<96>;
