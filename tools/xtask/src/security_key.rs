// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A USB security key and smart card for tests: the virtual-key crate's
//! device, plugged into a machine through QEMU's `usb-redir`. QEMU listens
//! on a Unix socket, this side connects to it and speaks the usbredir
//! protocol ([`crate::usbredir`]), and a thread owns the key: it hands it
//! what the machine sends, sends back what it answers, and tells it how
//! much time passed.
//!
//! A boot test plugs one in with [`SecurityKey::plug_in`] and is the
//! person who holds it: it pulls it out, puts the same key back, and
//! touches it when it blinks, by hand or on its own
//! ([`SecurityKey::touch_when_it_blinks`]). The `security-keys` and
//! `encrypted-key` cases use it; when the machine sees no key, the first
//! thing to look at is QEMU's `usb-redir` lines in the case's log.

mod usb;

#[cfg(test)]
mod tests;

use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use virtual_key::{Options, VirtualKey};

use crate::usbredir::{self, Packet, Setup, Wire, status};

/// How often the key is told that time passed, and looked at for what it
/// has to say.
const TICK: Duration = Duration::from_millis(10);
/// How long a key blinks before [`SecurityKey::touch_when_it_blinks`]
/// touches it: long enough for the machine to have said that it waits.
const TOUCH_AFTER: Duration = Duration::from_millis(500);

/// What the test asks of the person's hand.
enum Ask {
    Unplug,
    PlugIn,
    Touch,
    TouchWhenItBlinks(bool),
    Blinks(Sender<bool>),
    Quit,
}

/// What the key's thread hears: a packet from QEMU, or an ask.
enum Heard {
    Packet(Packet),
    Ask(Ask),
    /// QEMU closed the connection, or it failed.
    Closed,
}

/// The key, and the thread that speaks to QEMU for it. Dropping it pulls
/// the key out for good.
pub struct SecurityKey {
    asks: Sender<Heard>,
    thread: Option<JoinHandle<io::Result<()>>>,
}

impl SecurityKey {
    /// Connects to QEMU's `usb-redir` character device at `socket` and
    /// plugs a new key in, of the kind `options` says.
    pub fn plug_in(socket: &Path, options: Options) -> io::Result<SecurityKey> {
        let (wire, packets) = usbredir::open(socket, "dukovo test security key")?;
        let (asks, heard) = mpsc::channel();
        usbredir::forward(packets, asks.clone(), |packet| {
            packet.map_or(Heard::Closed, Heard::Packet)
        });
        let redirected = Redirected::new(wire, VirtualKey::new(options));
        let thread = thread::spawn(move || redirected.serve(&heard));
        Ok(SecurityKey { asks, thread: Some(thread) })
    }

    /// Pulls the key out. It keeps what a real one stores: its PINs, their
    /// tries and what was registered on it.
    pub fn unplug(&self) {
        self.ask(Ask::Unplug);
    }

    /// Puts the same key back in.
    pub fn plug_in_again(&self) {
        self.ask(Ask::PlugIn);
    }

    /// Touches the key, which counts only while it blinks.
    pub fn touch(&self) {
        self.ask(Ask::Touch);
    }

    /// Whether the key is touched by itself each time it blinks, a moment
    /// after it starts.
    pub fn touch_when_it_blinks(&self, touched: bool) {
        self.ask(Ask::TouchWhenItBlinks(touched));
    }

    /// Waits until the key blinks for a touch.
    ///
    /// # Errors
    ///
    /// If it does not within `limit`, or the connection to QEMU is gone.
    pub fn wait_for_touch(&self, limit: Duration) -> Result<(), String> {
        let deadline = Instant::now() + limit;
        loop {
            let (tell, told) = mpsc::channel();
            self.ask(Ask::Blinks(tell));
            match told.recv_timeout(Duration::from_secs(5)) {
                Ok(true) => return Ok(()),
                Ok(false) if Instant::now() < deadline => thread::sleep(TICK),
                Ok(false) => {
                    return Err(format!("the security key did not blink within {limit:?}"));
                }
                Err(_) => return Err("the security key's connection to QEMU is gone".into()),
            }
        }
    }

    fn ask(&self, ask: Ask) {
        // A thread that ended lost QEMU, which the script finds at its
        // next wait for the machine.
        let _ = self.asks.send(Heard::Ask(ask));
    }
}

impl Drop for SecurityKey {
    fn drop(&mut self) {
        self.ask(Ask::Quit);
        if let Some(thread) = self.thread.take() {
            // Its error is QEMU having gone first, which ends a case anyway.
            let _ = thread.join();
        }
    }
}

/// The key behind QEMU's `usb-redir`, as its thread holds it.
struct Redirected<S> {
    wire: Wire<S>,
    key: VirtualKey,
    device: usb::Device,
    plugged: bool,
    /// The interrupt endpoints in whose packets the machine asked for.
    receiving: Vec<u8>,
    /// Bulk transfers in that wait for a message: their ids and lengths.
    waiting: Vec<(u64, u32)>,
    /// The ids of the interrupt packets sent.
    sent: u64,
    touch_when_it_blinks: bool,
    blinking_since: Option<Instant>,
    /// Up to when the key was told of time passing.
    ticked: Instant,
}

impl<S: Read + Write> Redirected<S> {
    fn new(wire: Wire<S>, key: VirtualKey) -> Redirected<S> {
        let device = usb::Device::of(&key);
        Redirected {
            wire,
            key,
            device,
            plugged: false,
            receiving: Vec::new(),
            waiting: Vec::new(),
            sent: 0,
            touch_when_it_blinks: false,
            blinking_since: None,
            ticked: Instant::now(),
        }
    }

    /// Runs the key for QEMU until the connection closes or the test drops
    /// the key.
    fn serve(mut self, heard: &Receiver<Heard>) -> io::Result<()> {
        self.plug_in()?;
        loop {
            match heard.recv_timeout(TICK) {
                Ok(Heard::Closed) => return Ok(()),
                Ok(Heard::Ask(Ask::Quit)) | Err(RecvTimeoutError::Disconnected) => {
                    return self.unplug();
                }
                Ok(Heard::Ask(ask)) => self.asked(ask)?,
                // Whatever QEMU still says of a key that is out is void.
                Ok(Heard::Packet(packet)) if self.plugged => self.packet(packet)?,
                Ok(Heard::Packet(_)) | Err(RecvTimeoutError::Timeout) => {}
            }
            self.pass_time();
            self.send_what_there_is()?;
        }
    }

    fn asked(&mut self, ask: Ask) -> io::Result<()> {
        match ask {
            Ask::Unplug => return self.unplug(),
            Ask::PlugIn => return self.plug_in(),
            Ask::Touch => self.key.touch(),
            Ask::TouchWhenItBlinks(touched) => self.touch_when_it_blinks = touched,
            // A test that gave up hears no answer.
            Ask::Blinks(tell) => drop(tell.send(self.key.wants_touch())),
            // `serve` ends on it.
            Ask::Quit => {}
        }
        Ok(())
    }

    fn plug_in(&mut self) -> io::Result<()> {
        if self.plugged {
            return Ok(());
        }
        self.plugged = true;
        let usb::Device { endpoints, interfaces, ids } = &self.device;
        self.wire.connect(endpoints, interfaces, *ids)
    }

    fn unplug(&mut self) -> io::Result<()> {
        if !self.plugged {
            return Ok(());
        }
        self.plugged = false;
        self.lose_power();
        self.wire.disconnect()
    }

    /// What a key forgets when its port loses power or is reset.
    fn lose_power(&mut self) {
        self.key.replug();
        self.receiving.clear();
        self.waiting.clear();
        self.blinking_since = None;
    }

    fn pass_time(&mut self) {
        let passed = u64::try_from(self.ticked.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.ticked += Duration::from_millis(passed);
        self.key.tick(passed);
        if !self.key.wants_touch() {
            self.blinking_since = None;
            return;
        }
        let since = *self.blinking_since.get_or_insert_with(Instant::now);
        if self.touch_when_it_blinks && since.elapsed() >= TOUCH_AFTER {
            self.blinking_since = None;
            self.key.touch();
        }
    }

    /// Sends what the key has for the endpoints the machine reads. The rest
    /// stays in the key until the machine asks.
    fn send_what_there_is(&mut self) -> io::Result<()> {
        if self.receiving.contains(&usb::REPORTS_IN) {
            while let Some(report) = self.key.report_to_host() {
                self.sent += 1;
                self.wire.interrupt_in(self.sent, usb::REPORTS_IN, &report)?;
            }
        }
        if self.receiving.contains(&usb::CARD_EVENTS)
            && let Some(event) = self.key.card_event()
        {
            self.sent += 1;
            self.wire.interrupt_in(self.sent, usb::CARD_EVENTS, &event)?;
        }
        while let Some(&(id, length)) = self.waiting.first() {
            let Some(message) = self.key.card_to_host() else { break };
            self.waiting.remove(0);
            let (status, data) = if message.len() <= length as usize {
                (status::SUCCESS, &message[..])
            } else {
                (status::BABBLE, &[][..])
            };
            let moved = data.len() as u32;
            self.wire.bulk_reply(id, usb::CARD_IN, status, moved, data)?;
        }
        Ok(())
    }

    /// Answers a packet from QEMU.
    fn packet(&mut self, packet: Packet) -> io::Result<()> {
        match packet {
            Packet::Reset => {
                self.lose_power();
                Ok(())
            }
            Packet::SetConfiguration { id, configuration } => {
                self.set_configuration(id, configuration)
            }
            Packet::GetConfiguration { id } => {
                let configuration = self.configuration();
                self.wire.configuration_status(id, status::SUCCESS, configuration)
            }
            Packet::SetAltSetting { id, interface, alt } => {
                self.set_alt_setting(id, interface, alt)
            }
            Packet::GetAltSetting { id, interface } => {
                let there = self.request([0x81, 10, 0, 0, interface, 0, 1, 0]).is_some();
                let status = if there { status::SUCCESS } else { status::INVAL };
                self.wire.alt_setting_status(id, status, interface, 0)
            }
            Packet::Control { id, setup, data } => self.control(id, setup, &data),
            Packet::StartInterrupt { id, endpoint } => self.start_interrupt(id, endpoint),
            Packet::StopInterrupt { id, endpoint } => {
                self.receiving.retain(|&receives| receives != endpoint);
                self.wire.interrupt_receiving_status(id, status::SUCCESS, endpoint)
            }
            Packet::Interrupt { id, endpoint, data } => self.interrupt_out(id, endpoint, &data),
            Packet::Bulk { id, endpoint, length, data } => self.bulk(id, endpoint, length, &data),
            Packet::Cancel { id } => self.cancel(id),
            Packet::Other(_) => Ok(()),
        }
    }

    fn set_configuration(&mut self, id: u64, configuration: u8) -> io::Result<()> {
        let done = self.request([0x00, 9, configuration, 0, 0, 0, 0, 0]).is_some();
        self.describe_again()?;
        let configuration = self.configuration();
        self.wire.configuration_status(id, succeeded(done), configuration)
    }

    fn set_alt_setting(&mut self, id: u64, interface: u8, alt: u8) -> io::Result<()> {
        let done = self.request([0x01, 11, alt, 0, interface, 0, 0, 0]).is_some();
        self.describe_again()?;
        self.wire.alt_setting_status(id, succeeded(done), interface, 0)
    }

    fn control(&mut self, id: u64, setup: Setup, data: &[u8]) -> io::Result<()> {
        let [value0, value1] = setup.value.to_le_bytes();
        let [index0, index1] = setup.index.to_le_bytes();
        let [length0, length1] = setup.length.to_le_bytes();
        let (kind, request) = (setup.request_type, setup.request);
        let bytes = [kind, request, value0, value1, index0, index1, length0, length1];
        let answer = self.key.control(bytes, data);
        let status = succeeded(answer.is_some());
        self.wire.control_reply(id, setup, status, &answer.unwrap_or_default())
    }

    fn start_interrupt(&mut self, id: u64, endpoint: u8) -> io::Result<()> {
        let there = self.device.reads_interrupts(endpoint);
        if there && !self.receiving.contains(&endpoint) {
            self.receiving.push(endpoint);
        }
        let status = if there { status::SUCCESS } else { status::INVAL };
        self.wire.interrupt_receiving_status(id, status, endpoint)
    }

    /// Only a bulk transfer in can still wait; one answered already is
    /// QEMU's to drop.
    fn cancel(&mut self, id: u64) -> io::Result<()> {
        if let Some(at) = self.waiting.iter().position(|&(waits, _)| waits == id) {
            self.waiting.remove(at);
            self.wire.bulk_reply(id, usb::CARD_IN, status::CANCELLED, 0, &[])?;
        }
        Ok(())
    }

    fn interrupt_out(&mut self, id: u64, endpoint: u8, report: &[u8]) -> io::Result<()> {
        if endpoint != usb::REPORTS_OUT || !self.device.has(endpoint) {
            return self.wire.interrupt_reply(id, endpoint, status::INVAL, 0);
        }
        self.key.report_from_host(report);
        let moved = u16::try_from(report.len()).unwrap_or(u16::MAX);
        self.wire.interrupt_reply(id, endpoint, status::SUCCESS, moved)
    }

    fn bulk(&mut self, id: u64, endpoint: u8, length: u32, data: &[u8]) -> io::Result<()> {
        match endpoint {
            usb::CARD_OUT if self.device.has(endpoint) => {
                self.key.card_from_host(data);
                let moved = data.len() as u32;
                self.wire.bulk_reply(id, endpoint, status::SUCCESS, moved, &[])
            }
            usb::CARD_IN if self.device.has(endpoint) => {
                self.waiting.push((id, length));
                Ok(())
            }
            _ => self.wire.bulk_reply(id, endpoint, status::INVAL, 0, &[]),
        }
    }

    /// A standard request that `usb-redir` carries as a packet of its own.
    fn request(&mut self, setup: [u8; 8]) -> Option<Vec<u8>> {
        self.key.control(setup, &[])
    }

    fn configuration(&mut self) -> u8 {
        let answer = self.request([0x80, 8, 0, 0, 0, 0, 1, 0]);
        answer.and_then(|bytes| bytes.first().copied()).unwrap_or(0)
    }

    /// The protocol has the endpoints and interfaces said again before the
    /// status of a new configuration or setting.
    fn describe_again(&mut self) -> io::Result<()> {
        self.wire.endpoints(&self.device.endpoints)?;
        self.wire.interfaces(&self.device.interfaces)
    }
}

/// The status of a request the key took or stalled.
fn succeeded(done: bool) -> u8 {
    if done { status::SUCCESS } else { status::STALL }
}
