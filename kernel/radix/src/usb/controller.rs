// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A controller's thread.
//!
//! [`run`] takes the controller from the firmware and starts it
//! (`radix_xhci::Xhci::new`), then loops: it reads the controller's
//! events, and for each root port that changed, sets up the device
//! plugged into it or lets go of the one pulled out (and of every device
//! behind it, if it is a hub). Root ports with a device on them when the
//! controller starts raise no event, so each is looked at once first. The
//! thread sleeps until the interrupt wakes it, once it has seen the
//! interrupt come with events (and at most a second); till then, or when
//! there is none or it stops coming, for 10 ms. The controller whose Debug
//! Capability carries the console ([`super::dbc`]) is looked at every
//! 10 ms, since the capability raises no interrupt.
//!
//! Setting up a device, as Linux does it: a USB 2 port is reset, which
//! enables it (a USB 3 port enables itself once its link is up, or after
//! a warm reset), and the device is given 50 ms to recover. A USB 2
//! device then gets a slot at the default address, a packet's worth of
//! its descriptor is read, which gives endpoint 0's packet size, its port
//! is reset again and it gets its address: the order Windows uses, which
//! some devices need. A USB 3 device, and a USB 2 one on its later tries,
//! gets its slot and its address at once, and the first eight bytes of its
//! descriptor give the packet size. Then the whole descriptor, its strings
//! (in the first language it lists) and its first configuration say what
//! it is, which the log says. The controller is given the endpoints of
//! the configuration's interfaces, and the device is put in it. A device
//! is tried four times, each with a port reset, and then left alone until
//! it is plugged in again; a failed try is logged with the step it failed
//! at. Events that come while the thread waits for a command or a
//! transfer are kept, and handled after.
//!
//! A hub is set up the same way, then driven from [`super::hub`]: the
//! ports it reports changed are queued, and the thread looks at each in
//! turn, so that a hub found behind a hub is never set up from inside
//! another's setup. A device's HID interfaces, its keyboards, mice and
//! tablets, are then read from [`super::hid`], and its mass storage
//! interface gets a thread of its own ([`super::storage`]), whose
//! transfers this thread carries for it.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::fmt::{self, Write};
use core::mem::MaybeUninit;

use radix_hal::Devices;
use radix_hw::Dma;
use radix_hw::pci::Address;
use radix_klog::{TextBuf, error, info, warn};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_usb::{
    Configuration, DeviceDescriptor, EndpointDescriptor, Setup, Speed, TransferType, class,
    class_name, descriptor, hub,
};
use radix_xhci::{
    Addressing, BUFFER_SIZE, Device, Event, Handoff, Host, MAX_ENDPOINTS, Place, Xhci, code,
};

use super::STARTS;
use super::audio::{self, Sound};
use super::hid::{self, Hid, HidPlan, MAX_HIDS};
use super::hub::Hub;
use super::hub::removable_behind;
use super::net::{self, Ethernet};
use super::packets::{self, Carried, Pipes};
use super::serial::{self, MAX_SERIALS, Serial};
use super::shown::{self, Interface, MAX_INTERFACES, RootHub, Shown, Tty};
use super::storage::{LinkRef, StoragePlan};
use crate::Arch;
use crate::fs::disk;
use crate::sched;

/// How long the thread sleeps between looks at a controller without an
/// interrupt, and at most with one.
const POLL_NS: u64 = 10_000_000;
const IDLE_NS: u64 = 1_000_000_000;
/// How many times in a row events may be found with no interrupt before
/// the controller is looked at every [`POLL_NS`] instead.
const MISSED_MAX: u32 = 3;
/// How long a port reset may take: USB 2.0 asks 10 to 20 ms of a hub's
/// port (7.1.7.5); Linux allows 500.
pub(super) const RESET_US: u64 = 500_000;
/// How long a device has to recover after its port's reset: TRSTRCY
/// (10 ms, USB 2.0 7.1.7.5) and the 40 ms more Linux gives, which some
/// devices need.
pub(super) const RECOVERY_NS: u64 = 50_000_000;
/// How long a device has after SET_ADDRESS before it is asked anything:
/// USB 2.0 gives it 2 ms (9.2.6.3); Linux waits 10, which some devices
/// need.
const ADDRESS_NS: u64 = 10_000_000;
/// How many times a device is tried before it is left alone, as Linux
/// tries (PORT_INIT_TRIES).
pub(super) const TRIES: usize = 4;
/// The pause before a device is tried again.
pub(super) const RETRY_NS: u64 = 100_000_000;
/// Events kept while the thread waits for another.
const KEPT: usize = 256;
/// Hub ports waiting to be looked at.
const WORK: usize = 256;
/// Root ports: up to 255, a bit each.
const PORT_WORDS: usize = 4;

/// What the driver waits with: the thread's sleep, and the events kept
/// meanwhile.
pub(super) struct KernelHost {
    pub(super) kept: Vec<Event, Kmalloc>,
    /// Events that did not fit.
    lost: u64,
}

impl Host for KernelHost {
    fn wait(&mut self, us: u32) {
        sched::block_until(sched::now_ns().saturating_add(u64::from(us) * 1000), "usb");
    }

    fn now_us(&mut self) -> u64 {
        sched::now_ns() / 1000
    }

    fn other(&mut self, event: Event) {
        if self.kept.push_within_capacity(event).is_err() {
            self.lost += 1;
        }
    }
}

/// DMA memory for the controller at `source`, which reaches it behind
/// an IOMMU.
pub(super) fn alloc(source: Address) -> impl FnMut(usize, bool) -> Option<Dma> {
    move |pages, below_4g| <Arch as Devices>::alloc_dma(source, pages, below_4g)
}

/// Where a device is: the root port it is on, or its hubs are on, and
/// the route string of hub ports below that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Path {
    pub(super) root_port: u8,
    pub(super) route: u32,
}

impl Path {
    /// How many hubs are between it and its root port.
    pub(super) fn depth(self) -> usize {
        hub::depth(self.route)
    }

    /// Where the device on port `port` of the hub here is.
    pub(super) fn child(self, port: u8) -> Option<Path> {
        Some(Path { root_port: self.root_port, route: hub::child_route(self.route, port)? })
    }

    /// Whether it is below the hub at `hub`.
    pub(super) fn is_below(self, hub: Path) -> bool {
        self.root_port == hub.root_port && hub::is_below(self.route, hub.route)
    }
}

/// A device's name in the log, as Linux names it: its bus, its root port
/// and its hub ports, `1-3.2`.
pub(super) struct Name(pub(super) usize, pub(super) Path);

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Name(bus, path) = self;
        write!(f, "{bus}-{}", path.root_port)?;
        for level in 0..path.depth() {
            write!(f, ".{}", (path.route >> (4 * level)) & 0xf)?;
        }
        Ok(())
    }
}

/// How many events are read between the thread's telling the
/// controller how far it read: a quarter of the ring.
const PROGRESS_EVERY: usize = radix_xhci::ring::EVENT_TRBS / 4;

/// A device the thread has set up.
pub(super) struct Attached {
    pub(super) path: Path,
    /// On the heap: its endpoints make it big.
    pub(super) device: Box<Device, Kmalloc>,
    /// What it calls itself, for the log.
    pub(super) name: TextBuf<64>,
    /// What the thread keeps of it if it is a hub.
    pub(super) hub: Option<Hub>,
    /// Its HID interfaces that are read.
    pub(super) hids: Vec<Hid, Kmalloc>,
    /// Its mass storage interface's link with its thread, if it has one.
    pub(super) storage: Option<LinkRef>,
    /// Its serial ports that are carried.
    pub(super) serials: Vec<Serial, Kmalloc>,
    /// Its Ethernet adapter, if it is one that is carried (ADR 0199).
    pub(super) ethernet: Option<Ethernet>,
    /// Its sound output, if it has one that plays (ADR 0323).
    pub(super) audio: Option<Box<Sound, Kmalloc>>,
    /// Its interfaces whose packets programs read and write, one of each
    /// [`packets::Kind`]: a phone's (ADR 1232), a card reader's, a security
    /// key's (ADR 0988).
    pub(super) carried: [Option<Carried>; packets::KINDS],
    /// Whether [`super::unused`] was last asked to suspend it.
    pub(super) suspended: bool,
}

/// A controller, as its thread runs it.
pub(super) struct Controller {
    pub(super) bus: usize,
    /// Where it is on PCI: what an IOMMU knows its DMA by.
    pub(super) source: Address,
    pub(super) xhci: Box<Xhci, Kmalloc>,
    pub(super) host: KernelHost,
    pub(super) devices: Vec<Attached, Kmalloc>,
    /// The root ports whose device could not be set up, left alone until
    /// it is plugged in again.
    failed: [u64; PORT_WORDS],
    /// Where control transfers' data lands.
    pub(super) buffer: Vec<u8, Kmalloc>,
    /// Hub ports to look at: the hub's slot and the port.
    pub(super) work: Vec<(u8, u8), Kmalloc>,
    /// The keyboards' lock lights when the thread last lit them.
    lights: u32,
    /// Whether its Debug Capability carries the console.
    dbc: bool,
    /// When the events being read came ([`super::came_at`]): the time
    /// an input device's reports carry.
    pub(super) came_ns: u64,
}

/// The order a device is given its address and first read in.
#[derive(Clone, Copy)]
pub(super) enum Order {
    /// Its address, then the first eight bytes of its descriptor.
    AddressFirst,
    /// A packet's worth of its descriptor at the default address, the
    /// port it is on reset again, then its address: the order Windows
    /// uses, which Linux begins a USB 2 device with too.
    DescriptorFirst(Port),
}

impl Order {
    /// The order of try `attempt`, from 0, of a device talking at `speed`
    /// on `port`: as Linux, descriptor first for the first half of a
    /// USB 2 device's tries, address first for the rest, and always for
    /// USB 3, which takes no requests at the default address.
    pub(super) fn of_try(attempt: usize, speed: Speed, port: Port) -> Order {
        if !speed.is_super() && attempt < TRIES / 2 {
            Order::DescriptorFirst(port)
        } else {
            Order::AddressFirst
        }
    }
}

/// The port a device being set up is on.
#[derive(Clone, Copy)]
pub(super) enum Port {
    /// A root port.
    Root(u8),
    /// Port `port` of the hub in slot `slot`, a USB 3 hub if `usb3`.
    Hub { slot: u8, port: u8, usb3: bool },
}

/// A step of setting a device up, which a failed try names.
#[derive(Clone, Copy, Default)]
pub(super) enum Step {
    #[default]
    Reset,
    Slot,
    Address,
    First,
    ResetAgain,
    Read,
    Configure,
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Step::Reset => "resetting its port",
            Step::Slot => "giving it a slot",
            Step::Address => "giving it an address",
            Step::First => "reading the start of its descriptor",
            Step::ResetAgain => "resetting its port again",
            Step::Read => "reading what it is",
            Step::Configure => "configuring it",
        })
    }
}

/// What a try at setting a device up came to, for the log.
#[derive(Default)]
pub(super) struct Tried {
    /// Its name, once the log has it, so that a device that fails after
    /// is said to be unplugged if it was.
    pub(super) name: TextBuf<64>,
    /// The speed its port's reset found.
    pub(super) speed: Option<Speed>,
    /// The step it was at.
    pub(super) step: Step,
}

/// Why a device could not be set up.
pub(super) enum Why {
    Driver(radix_xhci::Error),
    /// A USB 2 or USB 1.1 controller's driver's error (ADR 0243).
    Host(radix_usb::host::Error),
    Device(&'static str),
}

impl From<radix_xhci::Error> for Why {
    fn from(err: radix_xhci::Error) -> Why {
        Why::Driver(err)
    }
}

impl From<radix_usb::host::Error> for Why {
    fn from(err: radix_usb::host::Error) -> Why {
        Why::Host(err)
    }
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Why::Driver(err) => write!(f, "{err}"),
            Why::Host(err) => write!(f, "{err}"),
            Why::Device(why) => f.write_str(why),
        }
    }
}

/// What a device's first configuration holds, for setting it up.
pub(super) struct Plan {
    /// bConfigurationValue.
    pub(super) value: u8,
    /// The endpoints of its interfaces' first settings, the first
    /// `count`.
    endpoints: [EndpointDescriptor; MAX_ENDPOINTS],
    count: usize,
    /// A hub's endpoint that reports its changes.
    pub(super) hub: Option<EndpointDescriptor>,
    /// Its HID interfaces, the first `hid_count`.
    hids: [HidPlan; MAX_HIDS],
    hid_count: usize,
    /// Its first mass storage interface.
    pub(super) storage: Option<StoragePlan>,
    /// Its serial ports, the first `serial_count`.
    serials: [radix_usb::serial::Port; MAX_SERIALS],
    serial_count: usize,
    /// Its Ethernet adapter's interfaces (ADR 0199).
    pub(super) net: Option<radix_usb::net::Port>,
    /// Its first sound output (ADR 0323).
    pub(super) audio: Option<radix_usb::audio::Output>,
    /// A phone's or camera's interface (ADR 1232).
    pub(super) image: Option<radix_usb::image::Image>,
    /// A smart card reader's (ADR 0988).
    pub(super) card: Option<radix_usb::ccid::Ccid>,
    /// The USB numbers of the device's maker and of itself.
    numbers: (u16, u16),
}

impl Plan {
    /// Its HID interfaces.
    pub(super) fn hids(&self) -> &[HidPlan] {
        &self.hids[..self.hid_count]
    }

    /// Its serial ports.
    pub(super) fn serials(&self) -> &[radix_usb::serial::Port] {
        &self.serials[..self.serial_count]
    }
}

/// The thread of controller `index`.
pub fn run(index: usize) {
    let Some(start) = STARTS.get(index).and_then(radix_sync::Once::get) else { return };
    let controller = Controller::start(index + 1, start);
    super::dbc::looked();
    let Some(mut controller) = controller else {
        super::looked();
        return;
    };
    disk::set_driver(start.address, start.kind.driver());
    let ports = controller.xhci.info().ports;
    for port in 1..=ports {
        controller.port_changed(port);
    }
    // The devices behind the hubs found too, before boot goes on.
    loop {
        controller.events();
        if !controller.work() {
            break;
        }
    }
    super::looked();
    // The thread trusts the interrupt only once it has seen it come with
    // events: till then it looks every 10 ms. A controller whose
    // interrupt never comes (a register write it does not take, or an
    // interrupt lost behind an IOMMU's remapping) would otherwise leave a
    // key waiting a second for the next look, repeating.
    let interrupt = start.interrupt.is_some() && !controller.dbc;
    let mut sleep = POLL_NS;
    // Events found after a sleep no interrupt ended, in a row.
    let mut missed = 0;
    let mut told = false;
    let mut slept = false;
    let _ = super::interrupted(index);
    loop {
        controller.came_ns = super::came_at(index);
        let found = controller.events();
        if interrupt && found {
            if super::interrupted(index) {
                missed = 0;
                sleep = IDLE_NS;
            } else if slept {
                missed += 1;
                if missed >= MISSED_MAX {
                    sleep = POLL_NS;
                    if !told {
                        told = true;
                        warn!(
                            "USB: bus {}: its interrupt does not come; looking at it every 10 ms",
                            controller.bus
                        );
                    }
                }
            }
        }
        slept = false;
        let busy = found
            | controller.work()
            | controller.lights()
            | controller.storage()
            | controller.serial()
            | controller.net()
            | controller.audio()
            | controller.packets()
            | controller.upses()
            | controller.unused();
        if controller.xhci.failed() {
            if controller.dbc {
                super::dbc::stop();
            }
            for link in controller.devices.iter().filter_map(|d| d.storage.as_ref()) {
                link.gone();
            }
            for device in &mut controller.devices {
                hid::gone(&mut device.hids);
                serial::gone(&mut device.serials);
                net::gone(&mut device.ethernet);
                audio::gone(device.audio.take());
                packets::gone(core::mem::take(&mut device.carried), false);
            }
            for device in &controller.devices {
                shown::remove(controller.bus, device.path);
            }
            error!(
                "USB: bus {}: the controller stopped with an error; its devices are gone",
                controller.bus
            );
            return;
        }
        if controller.dbc {
            super::dbc::poll(controller.bus);
        }
        let touchpads = controller.touchpads();
        if !busy {
            let wake = sched::now_ns().saturating_add(sleep);
            sched::block_until(touchpads.map_or(wake, |due| due.min(wake)), "usb");
            slept = true;
        }
    }
}

/// Logs what the controller is.
#[inline(never)]
fn describe(bus: usize, start: &super::Start, xhci: &Xhci) {
    let info = xhci.info();
    // The protocols' port ranges, in the ports' order.
    let mut protocols = TextBuf::<96>::new();
    let ranges =
        (1..=info.ports).filter_map(|port| xhci.protocols().iter().find(|p| p.first_port == port));
    for (i, protocol) in ranges.enumerate() {
        let last = u16::from(protocol.first_port) + u16::from(protocol.ports).max(1) - 1;
        let _ = write!(
            protocols,
            "{}USB {} on {}",
            if i == 0 { "" } else { ", " },
            protocol.major,
            protocol.first_port
        );
        if last > u16::from(protocol.first_port) {
            let _ = write!(protocols, "-{last}");
        }
    }
    // The version in BCD: 0x0100 is 1.0, 0x0096 is 0.96.
    let low = info.version & 0xff;
    let mut version = TextBuf::<8>::new();
    let _ = if low & 0xf == 0 {
        write!(version, "{:x}.{:x}", info.version >> 8, low >> 4)
    } else {
        write!(version, "{:x}.{:02x}", info.version >> 8, low)
    };
    let mut how = TextBuf::<24>::new();
    let _ = match start.interrupt {
        Some((vector, kind)) => write!(how, "{kind} vector {vector:#x}"),
        None => how.write_str("polled"),
    };
    let handoff = match info.handoff {
        Handoff::Given => ", taken from the firmware",
        Handoff::Taken => ", taken from the firmware, which would not let go",
        Handoff::None | Handoff::Free => "",
    };
    info!(
        "USB: bus {bus} is the xHCI {version} controller at {}: {} ports ({protocols}), {} device slots, {how}{handoff}",
        start.address, info.ports, info.slots
    );
}

impl Controller {
    /// Takes the controller from the firmware and starts it. Kept out of
    /// [`run`]'s frame, which the driver's state would not fit in.
    #[inline(never)]
    fn start(bus: usize, start: &super::Start) -> Option<Box<Controller, Kmalloc>> {
        let heap = HEAP.with(Flags::MAY_SLEEP);
        let mut host = KernelHost { kept: Vec::new_in(heap), lost: 0 };
        let mut buffer = Vec::new_in(heap);
        let mut work = Vec::new_in(heap);
        if host.kept.try_reserve_exact(KEPT).is_err()
            || buffer.try_reserve_exact(BUFFER_SIZE).is_err()
            || work.try_reserve_exact(WORK).is_err()
        {
            error!("USB: out of memory for the controller at {}", start.address);
            disk::set_failure(start.address, start.kind.driver(), &"out of memory");
            return None;
        }
        while buffer.push_within_capacity(0).is_ok() {}
        let regs = start.regs.memory()?.clone();
        let xhci = match Xhci::new(regs, &mut host, &mut alloc(start.address)) {
            Ok(xhci) => xhci,
            Err(err) => {
                warn!("USB: the xHCI controller at {} could not be started: {err}", start.address);
                disk::set_failure(start.address, start.kind.driver(), &err);
                return None;
            }
        };
        describe(bus, start, &xhci);
        let usb3 = xhci.protocols().iter().any(|protocol| protocol.major == 3);
        let ports = xhci.info().ports;
        let (speed, version) = if usb3 { ("5000", " 3.00") } else { ("480", " 2.00") };
        let product = "xHCI Host Controller";
        let root = RootHub { ports, address: start.address, product, speed, version };
        shown::add_root_hub(bus, root);
        let Ok(xhci) = Box::try_new_in(xhci, heap) else {
            error!("USB: out of memory for the controller at {}", start.address);
            disk::set_failure(start.address, start.kind.driver(), &"out of memory");
            return None;
        };
        let dbc = super::dbc::claim(bus, start.address, &xhci);
        let controller = Controller {
            bus,
            source: start.address,
            xhci,
            host,
            devices: Vec::new_in(heap),
            failed: [0; PORT_WORDS],
            buffer,
            work,
            lights: crate::input::lights(),
            dbc,
            came_ns: 0,
        };
        let controller = Box::try_new_in(controller, heap).ok();
        if controller.is_none() && dbc {
            super::dbc::stop();
        }
        controller
    }

    /// Handles the events that came, and those kept meanwhile; says
    /// whether there were any.
    fn events(&mut self) -> bool {
        let mut any = false;
        let mut read = 0;
        loop {
            let event = if self.host.kept.is_empty() {
                match self.xhci.next_event() {
                    Some(event) => event,
                    None => break,
                }
            } else {
                self.host.kept.remove(0)
            };
            any = true;
            // An adapter's transfers, started again as they end, can come
            // faster than a ring's worth is read (ADR 0199).
            read += 1;
            if read % PROGRESS_EVERY == 0 {
                self.xhci.events_progress();
            }
            match event {
                Event::Port { port } => self.port_changed(port),
                Event::Transfer { trb, slot, endpoint, code, residual } => {
                    self.transfer(trb, slot, endpoint, code, residual);
                }
                Event::Controller { code } => {
                    warn!("USB: bus {}: the controller says: {}", self.bus, code::name(code));
                }
                _ => {}
            }
        }
        self.xhci.events_read();
        if self.host.lost > 0 {
            warn!(
                "USB: bus {}: {} events were lost; looking at every port",
                self.bus, self.host.lost
            );
            self.host.lost = 0;
            for port in 1..=self.xhci.info().ports {
                self.port_changed(port);
            }
            for at in 0..self.devices.len() {
                let attached = &self.devices[at];
                if let Some(hub) = &attached.hub {
                    let (slot, ports) = (attached.device.slot(), hub.ports);
                    for port in 1..=ports {
                        self.queue(slot, port);
                    }
                }
            }
        }
        any
    }

    /// Looks at the hub ports queued; says whether there were any.
    fn work(&mut self) -> bool {
        if self.work.is_empty() {
            return false;
        }
        while !self.work.is_empty() {
            let (slot, port) = self.work.remove(0);
            self.hub_port(slot, port);
        }
        true
    }

    /// Lights every keyboard's lock lights as consoled(8) last asked, if
    /// that changed; says whether it did.
    fn lights(&mut self) -> bool {
        let lights = crate::input::lights();
        if lights == self.lights {
            return false;
        }
        self.lights = lights;
        for at in 0..self.devices.len() {
            self.hid_lights(at);
        }
        true
    }

    /// Queues port `port` of the hub in slot `slot` to be looked at.
    pub(super) fn queue(&mut self, slot: u8, port: u8) {
        if !self.work.contains(&(slot, port))
            && self.work.push_within_capacity((slot, port)).is_err()
        {
            warn!("USB: bus {}: too many hub ports to look at; one is skipped", self.bus);
        }
    }

    /// Where the device in slot `slot` is in [`Controller::devices`].
    pub(super) fn find(&self, slot: u8) -> Option<usize> {
        self.devices.iter().position(|d| d.device.slot() == slot)
    }

    /// The transfer at `trb` on an endpoint other than 0 finished.
    fn transfer(&mut self, trb: u64, slot: u8, endpoint: u8, code: u8, residual: u32) {
        let Some(at) = self.find(slot) else { return };
        let attached = &self.devices[at];
        if attached.hub.as_ref().is_some_and(|hub| hub.status == endpoint && hub.pending == trb) {
            self.hub_status(at, code, residual);
        } else if let Some(index) =
            attached.hids.iter().position(|h| h.endpoint == endpoint && h.pending == trb)
        {
            self.hid_report(at, index, code, residual);
        } else if !self.serial_transfer(at, trb, endpoint, code, residual)
            && !self.net_transfer(at, trb, endpoint, code, residual)
            && !self.audio_transfer(at, trb, endpoint, code, residual)
            && !self.packets_transfer(at, trb, endpoint, code, residual)
        {
            self.storage_transfer(at, trb, endpoint, code, residual);
        }
    }

    fn failed(&self, port: u8) -> bool {
        self.failed[usize::from(port) / 64] & (1 << (port % 64)) != 0
    }

    fn set_failed(&mut self, port: u8, failed: bool) {
        let (word, bit) = (usize::from(port) / 64, 1u64 << (port % 64));
        if failed {
            self.failed[word] |= bit;
        } else {
            self.failed[word] &= !bit;
        }
    }

    /// Lets go of the device at `path` and of every device below it, as
    /// they were unplugged: the hub first, as Linux says it.
    pub(super) fn detach(&mut self, path: Path) {
        let bus = self.bus;
        while let Some(at) =
            self.devices.iter().position(|d| d.path == path || d.path.is_below(path))
        {
            let mut gone = self.devices.remove(at);
            // Said before its drivers hear: a stick's thread tells of its
            // disks going at once, from another CPU.
            info!("USB: {}: {} was unplugged", Name(bus, gone.path), gone.name);
            shown::remove(bus, gone.path);
            hid::gone(&mut gone.hids);
            serial::gone(&mut gone.serials);
            net::gone(&mut gone.ethernet);
            if let Some(link) = gone.storage.take() {
                link.gone();
            }
            let (sound, carried) = (gone.audio.take(), core::mem::take(&mut gone.carried));
            let slot = gone.device.slot();
            let given_back = self.give_back(gone.device, gone.path);
            // Once the controller is done with their memory.
            audio::gone(sound);
            packets::gone(carried, given_back);
            // A hub's queued ports are not looked at: its slot may be
            // given to another device.
            self.work.retain(|&(hub, _)| hub != slot);
        }
    }

    /// Gives the slot of the device at `path` back; says whether the
    /// controller took it, and so is done with the device's memory. Kept out
    /// of its callers' frames, which would hold the device.
    #[inline(never)]
    fn give_back(&mut self, device: Box<Device, Kmalloc>, path: Path) -> bool {
        let result = (*device).disable(&mut self.xhci, &mut self.host);
        if let Err(err) = &result {
            warn!("USB: {}: its slot could not be given back: {err}", Name(self.bus, path));
        }
        result.is_ok()
    }

    /// Root port `port` may have changed: lets go of a device that left,
    /// and sets up one that came.
    #[inline(never)]
    fn port_changed(&mut self, port: u8) {
        let status = self.xhci.port_status(port);
        self.xhci.acknowledge_port(port, status);
        let path = Path { root_port: port, route: 0 };
        if status.connect_changed() || !status.connected() {
            self.set_failed(port, false);
            self.detach(path);
        }
        if status.changes() & radix_xhci::portsc::OVER_CURRENT_CHANGE != 0 && status.over_current()
        {
            warn!("USB: {}: the port draws too much current", Name(self.bus, path));
        }
        if status.connected() && !self.failed(port) && !self.devices.iter().any(|d| d.path == path)
        {
            self.attach(port);
        }
    }

    /// Sets up the device on root port `port`, in up to [`TRIES`] tries.
    fn attach(&mut self, port: u8) {
        let path = Path { root_port: port, route: 0 };
        for attempt in 0..TRIES {
            if attempt > 0 {
                sched::sleep_ns(RETRY_NS);
            }
            let mut tried = Tried::default();
            let Err(why) = self.try_attach(port, attempt, &mut tried) else { return };
            if !self.xhci.port_status(port).connected() {
                self.pulled_out(path, &tried.name);
                return;
            }
            if self.failed_try(path, attempt, &tried, &why) {
                self.set_failed(port, true);
                return;
            }
        }
    }

    /// Logs try `attempt`, from 0, at setting up the device at `path`,
    /// which came to `tried` and failed with `why`: at info, or, for the
    /// last, as a warning that says it is left alone. Returns whether it
    /// was the last. The warning names the speed the port's reset found,
    /// once it found one: a low- or full-speed device behind a high-speed
    /// hub is reached through that hub's Transaction Translator, and a
    /// high-speed one is not.
    pub(super) fn failed_try(&self, path: Path, attempt: usize, tried: &Tried, why: &Why) -> bool {
        let device = Name(self.bus, path);
        let step = tried.step;
        if attempt + 1 < TRIES {
            info!("USB: {device}: try {} of {TRIES} failed while {step}: {why}", attempt + 1);
            return false;
        }
        match tried.speed {
            Some(speed) => warn!(
                "USB: {device}: the device could not be set up at {speed}: the last of \
                 {TRIES} tries failed while {step}: {why}"
            ),
            None => warn!(
                "USB: {device}: the device could not be set up: the last of {TRIES} tries \
                 failed while {step}: {why}"
            ),
        }
        true
    }

    /// The device at `path` was pulled out while it was set up: says so,
    /// as [`Self::detach`] would, if the log had named it.
    pub(super) fn pulled_out(&self, path: Path, name: &TextBuf<64>) {
        if !name.is_empty() {
            info!("USB: {}: {name} was unplugged", Name(self.bus, path));
        }
    }

    /// Resets root port `port` (warm for a USB 3 one) and waits for it.
    pub(super) fn reset_port(&mut self, port: u8, warm: bool) -> Result<(), Why> {
        self.xhci.reset_port(port, warm);
        let deadline = self.host.now_us() + RESET_US;
        loop {
            let status = self.xhci.port_status(port);
            if status.reset_changed() && !status.resetting() {
                self.xhci.acknowledge_port(port, status);
                return Ok(());
            }
            if !status.connected() {
                return Err(Why::Device("it was unplugged"));
            }
            if self.host.now_us() >= deadline {
                return Err(Why::Device("its port did not finish its reset"));
            }
            self.host.wait(1_000);
        }
    }

    /// Try `attempt`, from 0, of [`Controller::attach`].
    fn try_attach(&mut self, port: u8, attempt: usize, tried: &mut Tried) -> Result<(), Why> {
        let usb3 = self.xhci.port_protocol(port).is_some_and(|p| p.major == 3);
        if attempt > 0 || !self.xhci.port_status(port).enabled() {
            self.reset_port(port, usb3)?;
            sched::sleep_ns(RECOVERY_NS);
        }
        let status = self.xhci.port_status(port);
        if !status.enabled() {
            return Err(Why::Device("its port would not enable"));
        }
        let speed = self
            .xhci
            .port_speed(port, status)
            .ok_or(Why::Device("its port says a speed it does not name"))?;
        tried.speed = Some(speed);
        let order = Order::of_try(attempt, speed, Port::Root(port));
        self.set_up(Place::root(port, speed, status.speed_id()), order, tried)
    }

    /// Resets `port` again, as [`Order::DescriptorFirst`] does, and gives
    /// the device time to recover; it must come back at `speed`.
    fn reset_again(&mut self, port: Port, speed: Speed) -> Result<(), Why> {
        let now = match port {
            Port::Root(port) => {
                self.reset_port(port, false)?;
                let status = self.xhci.port_status(port);
                if !status.enabled() {
                    return Err(Why::Device("its port would not enable"));
                }
                self.xhci.port_speed(port, status)
            }
            Port::Hub { slot, port, usb3 } => Some(self.hub_reset(slot, port, usb3)?.speed()),
        };
        sched::sleep_ns(RECOVERY_NS);
        if now != Some(speed) {
            return Err(Why::Device("its speed changed when its port was reset"));
        }
        Ok(())
    }

    /// Gives the device at `place`, its port reset, a slot and an
    /// address, in `order`, reads what it is, and configures it; a hub is
    /// then started. What the try came to goes in `tried`.
    #[inline(never)]
    pub(super) fn set_up(
        &mut self,
        place: Place,
        order: Order,
        tried: &mut Tried,
    ) -> Result<(), Why> {
        let path = Path { root_port: place.root_port, route: place.route };
        // The memory first, so that a device given a slot always has a
        // home, and a place in the list.
        let heap = HEAP.with(Flags::MAY_SLEEP);
        let (Ok(home), Ok(())) = (Box::try_new_uninit_in(heap), self.devices.try_reserve(1)) else {
            return Err(Why::Device("out of memory"));
        };
        let addressing = match order {
            Order::AddressFirst => {
                tried.step = Step::Address;
                Addressing::Now
            }
            Order::DescriptorFirst(_) => {
                tried.step = Step::Slot;
                Addressing::Later
            }
        };
        let mut device = self.address(home, place, addressing)?;
        let mut shown = None;
        let result = self
            .identify(&mut device, path, order, tried, &mut shown)
            .inspect_err(|_| tried.name.clear());
        let result = result.and_then(|plan| {
            tried.step = Step::Configure;
            let endpoints = &plan.endpoints[..plan.count];
            let mut alloc = alloc(self.source);
            device.configure(&mut self.xhci, &mut self.host, &mut alloc, plan.value, endpoints)?;
            Ok(plan)
        });
        let plan = match result {
            Ok(plan) => plan,
            Err(why) => {
                self.give_back(device, path);
                return Err(why);
            }
        };
        let slot = device.slot();
        self.keep(path, device, &tried.name);
        if let Some(shown) = &mut shown {
            shown.removable = self.removable(path);
            if !shown::add(shown) {
                warn!("USB: {}: too many devices to show in /kernel/bus/usb", Name(self.bus, path));
            }
        }
        self.start_drivers(slot, path, &plan, shown.as_ref());
        Ok(())
    }

    /// Puts the configured `device` at `path`, which calls itself `name`, in
    /// the list, where room was made for it. Kept out of
    /// [`Controller::set_up`]'s frame, as the drivers' start is.
    #[inline(never)]
    fn keep(&mut self, path: Path, device: Box<Device, Kmalloc>, name: &TextBuf<64>) {
        let attached = Attached {
            path,
            device,
            name: name.clone(),
            hub: None,
            hids: hid::none(),
            storage: None,
            serials: serial::none(),
            ethernet: None,
            audio: None,
            carried: Default::default(),
            suspended: false,
        };
        let _ = self.devices.push_within_capacity(attached);
    }

    /// Whether the device at `path` can be removed: its root port says, or
    /// the hub it is on.
    fn removable(&self, path: Path) -> Option<bool> {
        if path.route == 0 {
            return Some(self.xhci.port_status(path.root_port).removable());
        }
        self.devices
            .iter()
            .find_map(|d| removable_behind(&d.hub.as_ref()?.descriptor, d.path, path))
    }

    /// Starts the drivers of the device just configured in slot `slot`,
    /// at `path`, for what `plan` found in it, which `shown` shows. Kept
    /// out of [`Controller::set_up`]'s frame, as the adapter's start is.
    #[inline(never)]
    fn start_drivers(&mut self, slot: u8, path: Path, plan: &Plan, shown: Option<&Shown>) {
        if let Some(status) = plan.hub {
            match self.start_hub(slot, status) {
                Ok(()) => {
                    let hub = shown.into_iter().flat_map(Shown::interfaces);
                    for i in hub.filter(|i| i.descriptor.class == class::HUB) {
                        shown::set_driver(self.bus, path, i.descriptor.number, "hub");
                    }
                }
                Err(why) => {
                    warn!("USB: {}: the hub could not be started: {why}", Name(self.bus, path));
                }
            }
        }
        for &interface in plan.hids() {
            match self.start_hid(slot, interface, plan.numbers) {
                Ok(driver) => shown::set_driver(self.bus, path, interface.interface, driver),
                Err(why) => warn!(
                    "USB: {}: interface {} could not be read: {why}",
                    Name(self.bus, path),
                    interface.interface
                ),
            }
        }
        for &port in plan.serials() {
            match self.start_serial(slot, port) {
                Ok(number) => {
                    shown::set_driver(self.bus, path, port.data, port.driver());
                    shown::set_tty(self.bus, path, port.data, number);
                    if let radix_usb::serial::Protocol::Acm { control } = port.protocol {
                        shown::set_driver(self.bus, path, control, port.driver());
                    }
                }
                Err(why) => warn!(
                    "USB: {}: interface {}: its serial port cannot be used: {why}",
                    Name(self.bus, path),
                    port.data
                ),
            }
        }
        if let Some(port) = plan.net {
            match self.start_net(slot, port) {
                Ok(()) => {
                    shown::set_driver(self.bus, path, port.control, port.protocol.driver());
                    shown::set_driver(self.bus, path, port.data, port.protocol.driver());
                }
                Err(why) => warn!(
                    "USB: {}: interface {}: its network adapter cannot be used: {why}",
                    Name(self.bus, path),
                    port.control
                ),
            }
        }
        if let Some(output) = plan.audio {
            match self.start_audio(slot, output) {
                Ok(()) => {
                    shown::set_driver(self.bus, path, output.control, "snd-usb-audio");
                    shown::set_driver(self.bus, path, output.streaming, "snd-usb-audio");
                }
                Err(why) => warn!(
                    "USB: {}: interface {}: its sound output cannot be used: {why}",
                    Name(self.bus, path),
                    output.streaming
                ),
            }
        }
        let (image, card) = (plan.image.as_ref().map(Pipes::from), plan.card.as_ref());
        for pipes in image.into_iter().chain(card.map(Pipes::from)) {
            match self.start_packets(slot, &pipes, plan.numbers) {
                Ok(()) => {
                    shown::set_driver(self.bus, path, pipes.interface, pipes.kind.driver());
                }
                Err(why) => warn!(
                    "USB: {}: interface {}: {} that cannot be used: {why}",
                    Name(self.bus, path),
                    pipes.interface,
                    pipes.kind.what()
                ),
            }
        }
        if let Some(storage) = plan.storage
            && let Err(why) = self.start_storage(slot, storage)
        {
            warn!(
                "USB: {}: interface {}: its disks cannot be used: {why}",
                Name(self.bus, path),
                storage.interface
            );
        }
    }

    /// Gives the device at `place` a slot, and its address when
    /// `addressing` says, in `home`. Kept out of [`Controller::set_up`]'s
    /// frame, which the device would not fit in with the rest.
    #[inline(never)]
    fn address(
        &mut self,
        home: Box<MaybeUninit<Device>, Kmalloc>,
        place: Place,
        addressing: Addressing,
    ) -> Result<Box<Device, Kmalloc>, Why> {
        let mut alloc = alloc(self.source);
        let device =
            Device::address(&mut self.xhci, &mut self.host, &mut alloc, place, addressing)?;
        Ok(Box::write(home, device))
    }

    /// Gives the device, which has its slot, its address if `order` left
    /// it for later, reads what it is, gives the controller its packet
    /// size, and logs it; its name and the step it is at go in `tried`,
    /// and what the sysfs shows of it in `shown`. Returns what its first
    /// configuration holds.
    #[inline(never)]
    fn identify(
        &mut self,
        device: &mut Device,
        path: Path,
        order: Order,
        tried: &mut Tried,
        shown: &mut Option<Shown>,
    ) -> Result<Plan, Why> {
        let speed = device.place().speed;
        let max = match order {
            Order::AddressFirst => {
                sched::sleep_ns(ADDRESS_NS);
                tried.step = Step::First;
                self.max_packet0(device, 8)?
            }
            Order::DescriptorFirst(port) => {
                tried.step = Step::First;
                // As Windows asks: 64 bytes at high speed.
                let max = self.max_packet0(device, speed.default_max_packet())?;
                tried.step = Step::ResetAgain;
                self.reset_again(port, speed)?;
                tried.step = Step::Address;
                device.give_address(&mut self.xhci, &mut self.host)?;
                sched::sleep_ns(ADDRESS_NS);
                max
            }
        };
        tried.step = Step::Read;
        let Controller { xhci, host, buffer, bus, .. } = self;
        device.set_max_packet(xhci, host, max)?;
        let mut control = |setup, out: &mut [u8]| Ok(device.control_in(xhci, host, setup, out)?);
        read_device(&mut control, buffer, (*bus, path, speed), &mut tried.name, shown)
    }

    /// Reads the start of the device's descriptor, `length` bytes at most
    /// (64 at most), and returns endpoint 0's packet size from it.
    fn max_packet0(&mut self, device: &mut Device, length: u16) -> Result<u16, Why> {
        let speed = device.place().speed;
        let mut bytes = [0u8; 64];
        let length = length.min(64);
        let out = &mut bytes[..usize::from(length)];
        let first = Setup::get_descriptor(descriptor::DEVICE, 0, 0, length);
        let came = device.control_in(&mut self.xhci, &mut self.host, first, out)?;
        DeviceDescriptor::parse(&out[..came])
            .and_then(|d| d.max_packet0(speed))
            .ok_or(Why::Device("it says a packet size its speed does not allow"))
    }
}

/// Reads what the device at `path` on bus `bus`, talking at `speed`, is,
/// its packet size known, through `control` (a control transfer in on its
/// default pipe), with `buffer` to read into, and logs it; its name goes
/// in `name`, and what the sysfs shows of it in `shown`. Returns what its
/// first configuration holds. Every controller's thread sets its devices
/// up with it.
/// A control transfer in on a device's default pipe: what it read.
pub(super) type ControlIn<'a> = dyn FnMut(Setup, &mut [u8]) -> Result<usize, Why> + 'a;

#[inline(never)]
pub(super) fn read_device(
    control: &mut ControlIn<'_>,
    buffer: &mut [u8],
    (bus, path, speed): (usize, Path, Speed),
    name: &mut TextBuf<64>,
    shown: &mut Option<Shown>,
) -> Result<Plan, Why> {
    let mut bytes = [0u8; radix_usb::DEVICE_DESCRIPTOR_SIZE];
    let whole = Setup::get_descriptor(descriptor::DEVICE, 0, 0, bytes.len() as u16);
    let came = control(whole, &mut bytes)?;
    let found = DeviceDescriptor::parse(&bytes[..came])
        .ok_or(Why::Device("it sent no device descriptor"))?;
    // Strings, if it has them; a device may refuse them.
    let language = {
        let setup = Setup::get_descriptor(descriptor::STRING, 0, 0, 255);
        match control(setup, &mut buffer[..255]) {
            Ok(came) => radix_usb::first_language(&buffer[..came]),
            Err(_) => 0x0409,
        }
    };
    let mut string = |index: u8, out: &mut dyn Write| {
        if index == 0 {
            return;
        }
        let setup = Setup::get_descriptor(descriptor::STRING, index, language, 255);
        if let Ok(came) = control(setup, &mut buffer[..255]) {
            let _ = radix_usb::string(&buffer[..came], out);
        }
    };
    let mut product = TextBuf::<64>::new();
    string(found.product_string, &mut product);
    let mut maker = TextBuf::<64>::new();
    string(found.manufacturer_string, &mut maker);
    let mut serial = TextBuf::<64>::new();
    string(found.serial_string, &mut serial);
    let _ = name.write_str(product.as_str());
    if name.is_empty() {
        let _ = name.write_str("a USB device");
    }
    // Its configuration: what its interfaces are, and their endpoints.
    let came = choose_configuration(control, buffer, found.configurations)?;
    let config =
        Configuration::parse(&buffer[..came]).ok_or(Why::Device("its configuration is broken"))?;
    let mut plan = Plan {
        value: config.value,
        endpoints: [EndpointDescriptor::default(); MAX_ENDPOINTS],
        count: 0,
        hub: None,
        hids: [HidPlan::default(); MAX_HIDS],
        hid_count: 0,
        storage: None,
        serials: [radix_usb::serial::Port {
            protocol: radix_usb::serial::Protocol::Acm { control: 0 },
            data: 0,
            bulk_in: EndpointDescriptor::default(),
            bulk_out: EndpointDescriptor::default(),
        }; MAX_SERIALS],
        serial_count: 0,
        net: radix_usb::net::port(&config).or_else(|| {
            let model = radix_usb::net::asix::identify(found.vendor, found.product, found.release)?;
            radix_usb::net::asix::port(&config, model)
        }),
        audio: radix_usb::audio::find(&config),
        image: None,
        card: radix_usb::ccid::find(&config),
        numbers: (found.vendor, found.product),
    };
    let mut named: [&str; 4] = [""; 4];
    let mut count = 0;
    let mut endpoints = 0;
    let mut listed = [Interface::NONE; MAX_INTERFACES];
    let mut listed_count = 0;
    for interface in config.interfaces().filter(|i| i.descriptor.alternate == 0) {
        let d = interface.descriptor;
        if let Some(slot) = listed.get_mut(listed_count) {
            *slot = Interface { descriptor: d, driver: None, tty: Tty::NONE };
            listed_count += 1;
        }
        let this = class_name(d.class, d.subclass, d.protocol);
        if count < named.len() && !named[..count].contains(&this) {
            named[count] = this;
            count += 1;
        }
        if d.class == class::MASS_STORAGE && plan.storage.is_none() {
            // Its other settings too: one may be UAS's.
            let others = config
                .interfaces()
                .filter(|i| i.descriptor.number == d.number && i.descriptor.alternate != 0);
            let settings = core::iter::once(interface.clone()).chain(others);
            let strings = (found.serial_string, language);
            plan.storage = StoragePlan::of(settings, config.value, strings);
        }
        if d.class == class::HID && plan.hid_count < MAX_HIDS {
            let descriptor = interface
                .descriptors()
                .find(|&(kind, _)| kind == descriptor::HID)
                .map(|(_, bytes)| bytes);
            let endpoint = |into: bool| {
                interface
                    .endpoints()
                    .find(|e| e.is_in() == into && e.transfer_type() == TransferType::Interrupt)
            };
            if let Some(hid) = HidPlan::of(d, descriptor, endpoint(true), endpoint(false)) {
                plan.hids[plan.hid_count] = hid;
                plan.hid_count += 1;
            }
        }
        for endpoint in interface.endpoints() {
            if found.class == class::HUB
                && d.class == class::HUB
                && endpoint.is_in()
                && plan.hub.is_none()
            {
                plan.hub = Some(endpoint);
            }
            if let Some(slot) = plan.endpoints.get_mut(plan.count) {
                *slot = endpoint;
                plan.count += 1;
            }
            endpoints += 1;
        }
    }
    plan.serial_count =
        radix_usb::serial::ports(&found, &config, &mut plan.serials).min(MAX_SERIALS);
    say_device((bus, path, speed), &found, (name, &maker), &named[..count]);
    if endpoints > plan.count {
        warn!(
            "USB: {}: only {} of its {endpoints} endpoints are used",
            Name(bus, path),
            plan.count
        );
    }
    // bMaxPower counts 8 mA at a time at USB 3's speeds, else 2.
    let unit = if speed.is_super() { 8 } else { 2 };
    *shown = Some(Shown {
        bus: bus as u8,
        number: 0,
        path,
        speed,
        device: found,
        configuration: config.value,
        interface_count: config.interfaces,
        attributes: config.attributes,
        max_power_ma: u16::from(config.max_power) * unit,
        interfaces: listed,
        listed: listed_count as u8,
        hub_ports: 0,
        suspended: false,
        removable: None,
        manufacturer: maker,
        product,
        serial,
    });
    plan.image = image_of(control, buffer, came, language);
    Ok(plan)
}

/// Logs the device `found` with its name, its maker, and `kinds`, what its
/// interfaces are. Kept out of [`read_device`]'s frame.
#[inline(never)]
fn say_device(
    (bus, path, speed): (usize, Path, Speed),
    found: &DeviceDescriptor,
    (name, maker): (&TextBuf<64>, &TextBuf<64>),
    kinds: &[&str],
) {
    let mut kind = TextBuf::<64>::new();
    if found.class != class::PER_INTERFACE {
        let _ = kind.write_str(class_name(found.class, found.subclass, found.protocol));
    } else {
        for (i, this) in kinds.iter().enumerate() {
            let _ = write!(kind, "{}{this}", if i == 0 { "" } else { " and " });
        }
        if kinds.is_empty() {
            let _ = kind.write_str("composite");
        }
    }
    let mut from = TextBuf::<72>::new();
    if !maker.is_empty() {
        let _ = write!(from, ", {maker}");
    }
    info!(
        "USB: {}: {name} ({:04x}:{:04x}{from}), {kind}, {speed}",
        Name(bus, path),
        found.vendor,
        found.product
    );
}

/// The still-image interface of the configuration that the first `length`
/// bytes of `buffer` hold, which are written over: one of a vendor's class
/// that may be a phone's is one if its name, in `language`, says so. Kept out
/// of [`read_device`]'s frame.
#[inline(never)]
fn image_of(
    control: &mut ControlIn<'_>,
    buffer: &mut [u8],
    length: usize,
    language: u16,
) -> Option<radix_usb::image::Image> {
    let images = radix_usb::image::find(&Configuration::parse(&buffer[..length])?);
    images.into_iter().flatten().find(|image| {
        let Some(index) = image.named else { return true };
        let setup = Setup::get_descriptor(descriptor::STRING, index, language, 255);
        let mut name = TextBuf::<8>::new();
        if let Ok(came) = control(setup, &mut buffer[..255]) {
            let _ = radix_usb::string(&buffer[..came], &mut name);
        }
        name.as_str() == radix_usb::image::NAME
    })
}

/// Reads the configuration of index `index` whole into `buffer`; says how
/// long it is.
fn read_configuration(
    control: &mut ControlIn<'_>,
    buffer: &mut [u8],
    index: u8,
) -> Result<usize, Why> {
    let header = Setup::get_descriptor(descriptor::CONFIGURATION, index, 0, 9);
    let total = control(header, &mut buffer[..9])
        .ok()
        .and_then(|came| Configuration::parse(&buffer[..came]))
        .map_or(0, |config| usize::from(config.total_length).min(buffer.len()));
    if total < 9 {
        return Err(Why::Device("it has no configuration"));
    }
    let all = Setup::get_descriptor(descriptor::CONFIGURATION, index, 0, total as u16);
    control(all, &mut buffer[..total])
}

/// The most configurations of a device looked at for an Ethernet adapter.
const MAX_CONFIGURATIONS: u8 = 4;

/// Reads the configuration to set up into `buffer`, of the device's
/// `configurations`, and says how long it is: its first, unless that one
/// is its maker's own or Microsoft's (`radix_usb::net::passed_over`) and
/// another is an Ethernet adapter's, which is chosen then (ADR 0199).
fn choose_configuration(
    control: &mut ControlIn<'_>,
    buffer: &mut [u8],
    configurations: u8,
) -> Result<usize, Why> {
    let came = read_configuration(control, buffer, 0)?;
    let passed_over = Configuration::parse(&buffer[..came]).is_some_and(|config| {
        radix_usb::net::port(&config).is_none()
            && config
                .interfaces()
                .next()
                .is_some_and(|i| radix_usb::net::passed_over(&i.descriptor))
    });
    if !passed_over {
        return Ok(came);
    }
    for index in 1..configurations.min(MAX_CONFIGURATIONS) {
        let Ok(came) = read_configuration(control, buffer, index) else { continue };
        let adapter = Configuration::parse(&buffer[..came])
            .is_some_and(|config| radix_usb::net::port(&config).is_some());
        if adapter {
            return Ok(came);
        }
    }
    read_configuration(control, buffer, 0)
}

/// The speeds below high speed, which a high-speed hub's Transaction
/// Translator carries.
pub(super) fn translated(speed: Speed) -> bool {
    matches!(speed, Speed::Low | Speed::Full)
}
