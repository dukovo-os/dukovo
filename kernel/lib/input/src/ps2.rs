// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! PS/2 mice on the i8042 controller's second port (ADR 1133): the parts
//! of the driver that touch no hardware.
//!
//! The kernel's driver (`radix::input::ps2mouse`) owns the port, the
//! interrupt and the clock, and gives each byte the mouse sends to a
//! [`Mouse`] with the time it came at. Everything else is decided here,
//! on times the caller gives, so that the host tests run it with a
//! clock they move by hand:
//!
//! - [`aux_wanted`] decides whether the second port and its interrupt
//!   are turned on at all: when ACPI names a present PS/2 mouse
//!   ([`MOUSE_IDS`]) or the `i8042.aux` flag says so.
//! - [`Command`] sends one byte and waits for what the device answers:
//!   an acknowledgment within [`ACK_NS`] and the reply bytes within
//!   [`REPLY_NS`] (a reset: [`RESET_ACK_NS`] and [`RESET_REPLY_NS`]).
//!   RESEND repeats the byte at most [`RESENDS_MAX`] times, and ERROR
//!   ends the command.
//! - [`Probe`] runs the commands that find out what the mouse is, in
//!   [`Stage`]s: the reset, the IntelliMouse knock, the Explorer knock,
//!   the resolution, the rate, and the command that turns reporting on.
//! - [`Decoder`] turns the stream of a mouse that reports into
//!   [`Packet`]s of three or four bytes, drops what is out of step and
//!   notices a device that reset itself.
//! - [`Mouse`] joins them: while a command is in flight every byte is its
//!   reply, and only after the probe ends do bytes reach the decoder, so
//!   a reply is never read as motion.
//!
//! When a mouse is silent or wrong, the log lines of the driver (`Mouse:`
//! in the serial log) say which command failed and the `input-ps2` boot
//! test covers the path through QEMU's mouse.

use core::ffi::CStr;

use radix_abi::input::{
    BTN_EXTRA, BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, BTN_SIDE, BUS_I8042, REL_WHEEL_HI_RES, REL_X, REL_Y,
};

use crate::device::{About, NOTCH};
use crate::event::Said;

/// A command's acknowledgment.
pub const ACK: u8 = 0xfa;
/// The device asks for the last byte again.
pub const RESEND: u8 = 0xfe;
/// The device refuses the command.
pub const ERROR: u8 = 0xfc;
/// What a device sends when it has passed its self-test, after a reset
/// or a power-up.
pub const SELF_TEST_PASSED: u8 = 0xaa;
/// What a mouse sends after [`SELF_TEST_PASSED`]: its ID.
pub const MOUSE_ID: u8 = 0x00;

/// Reset and self-test.
pub const RESET: u8 = 0xff;
/// Sets the sample rate; the next byte is the rate.
pub const SET_RATE: u8 = 0xf3;
/// Asks for the device's ID.
pub const GET_ID: u8 = 0xf2;
/// Sets the resolution; the next byte is its code.
pub const SET_RESOLUTION: u8 = 0xe8;
/// Turns reporting on.
pub const ENABLE: u8 = 0xf4;

/// How long a device has to acknowledge a byte.
pub const ACK_NS: u64 = 200_000_000;
/// How long a device has, after the acknowledgment, to send its reply.
pub const REPLY_NS: u64 = 500_000_000;
/// How long a device has to acknowledge a reset: some touchpads take
/// this long to start their self-test.
pub const RESET_ACK_NS: u64 = 1_000_000_000;
/// How long a device has, after it acknowledged a reset, to say that it
/// passed its self-test and what it is.
pub const RESET_REPLY_NS: u64 = 4_000_000_000;
/// How often a byte is sent again at the device's request.
pub const RESENDS_MAX: u8 = 2;

/// The longest the bytes of one packet are apart: a packet that waits
/// longer for its next byte is dropped.
pub const PACKET_GAP_NS: u64 = 500_000_000;
/// How many dropped packets within [`DROPS_WITHIN_NS`] have the mouse
/// probed again.
pub const DROPS_MAX: usize = 10;
/// The time in which [`DROPS_MAX`] dropped packets have the mouse probed
/// again.
pub const DROPS_WITHIN_NS: u64 = 1_000_000_000;

/// The sample rate the mouse is left at, a second.
const RATE: u8 = 100;
/// The resolution code for 8 counts a millimeter.
const COUNTS_8_A_MM: u8 = 0x03;
/// The sample rates that make an IntelliMouse show itself.
const WHEEL_KNOCK: [u8; 3] = [200, 100, 80];
/// The sample rates that make an Explorer mouse show itself.
const EXPLORER_KNOCK: [u8; 3] = [200, 200, 80];
/// The ID of a mouse with a wheel.
const WHEEL_ID: u8 = 3;
/// The ID of a mouse with a wheel and five buttons.
const EXPLORER_ID: u8 = 4;

/// The `_HID` or `_CID` of each PS/2-style mouse that the aux port is
/// turned on for, as Linux's list of them has it: PNP0F03, PNP0F0B,
/// PNP0F0E, PNP0F12, PNP0F13 (the PS/2 port for PS/2-style mice, which
/// firmware names for a touchpad's legacy path too), PNP0F19 and PNP0F1C
/// from the registry of ACPI IDs, and the makers' IDs of a few laptops'
/// pads that name no PNP0F ID beside their own.
pub const MOUSE_IDS: [&CStr; 11] = [
    c"PNP0F03", c"PNP0F0B", c"PNP0F0E", c"PNP0F12", c"PNP0F13", c"PNP0F19", c"PNP0F1C", c"AUI0200",
    c"FJC6000", c"FJC6001", c"SYN0801",
];

/// What the boot setting `i8042.aux` says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    /// Not given: ACPI decides.
    Auto,
    /// `on`: the second port is used whatever ACPI says.
    On,
    /// `off`: it is not.
    Off,
}

impl Setting {
    /// The setting a flag's value names: `on` and `off`; anything else,
    /// and no value, leaves it to ACPI.
    pub fn from_flag(value: Option<&str>) -> Setting {
        match value {
            Some("on") => Setting::On,
            Some("off") => Setting::Off,
            _ => Setting::Auto,
        }
    }
}

/// Whether the second port and IRQ 12 are turned on: the setting says so,
/// or it leaves it to ACPI and ACPI names a present PS/2 mouse. Firmware
/// of laptops whose touchpad is on I2C hides the pad's legacy PS/2 path
/// by naming no mouse, and probing it anyway can give a phantom pointer.
pub fn aux_wanted(setting: Setting, acpi_names_mouse: bool) -> bool {
    match setting {
        Setting::On => true,
        Setting::Off => false,
        Setting::Auto => acpi_names_mouse,
    }
}

/// What a mouse is, as far as the probe found out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// Packets of three bytes, with three buttons.
    Plain,
    /// Packets of four bytes, the fourth the wheel (the IntelliMouse's).
    Wheel,
    /// Packets of four bytes, the fourth the wheel and two more buttons
    /// (the IntelliMouse Explorer's).
    Explorer,
}

impl Protocol {
    /// How many bytes a packet has.
    pub const fn packet_len(self) -> usize {
        match self {
            Protocol::Plain => 3,
            Protocol::Wheel | Protocol::Explorer => 4,
        }
    }

    /// What the hub is told of a mouse of this kind.
    pub fn about(self, place: &str) -> About {
        let mut about = About::new(BUS_I8042, "PS/2 mouse", place);
        for button in [BTN_LEFT, BTN_RIGHT, BTN_MIDDLE] {
            about.keys.set(button, true);
        }
        if self == Protocol::Explorer {
            about.keys.set(BTN_SIDE, true);
            about.keys.set(BTN_EXTRA, true);
        }
        about.moves.set(REL_X, true);
        about.moves.set(REL_Y, true);
        if self != Protocol::Plain {
            about.moves.set(REL_WHEEL_HI_RES, true);
        }
        about
    }
}

/// One packet's worth of what the mouse did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Packet {
    /// The buttons down, bit 0 the left, then right, middle, side and
    /// extra.
    pub buttons: u8,
    /// How far it moved right.
    pub dx: i32,
    /// How far it moved down: the hub's direction, which the mouse's
    /// (up) is turned over to.
    pub dy: i32,
    /// REL_WHEEL_HI_RES: a notch is 120, away from the person positive.
    pub wheel: i32,
}

/// The most [`Said`]s one packet makes: three axes and five buttons.
pub const SAID_MAX: usize = 8;

/// The buttons of [`Packet::buttons`], as the codes the hub knows.
const BUTTONS: [u16; 5] = [BTN_LEFT, BTN_RIGHT, BTN_MIDDLE, BTN_SIDE, BTN_EXTRA];

impl Packet {
    /// Writes into `out` what the packet says after the buttons `before`
    /// (as [`Packet::buttons`]) were down: the motion that is not zero,
    /// then each button that changed. Returns how many it wrote.
    pub fn said(&self, before: u8, out: &mut [Said; SAID_MAX]) -> usize {
        let mut count = 0;
        let mut put = |said: Said| {
            out[count] = said;
            count += 1;
        };
        for (code, by) in [(REL_X, self.dx), (REL_Y, self.dy), (REL_WHEEL_HI_RES, self.wheel)] {
            if by != 0 {
                put(Said::moved(code, by));
            }
        }
        for (bit, code) in BUTTONS.into_iter().enumerate() {
            let (was, is) = ((before >> bit) & 1 != 0, (self.buttons >> bit) & 1 != 0);
            if was != is {
                put(Said::key(code, is));
            }
        }
        count
    }
}

/// What the decoder made of a byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feed {
    /// The byte is part of a packet that is not whole yet.
    More,
    /// The byte ended a packet.
    Packet(Packet),
    /// The byte, or the packet it ended, is out of step and was dropped;
    /// the next byte starts a packet.
    Dropped,
    /// The device sent 0xAA and 0x00: it reset itself.
    Reset,
    /// [`DROPS_MAX`] packets were dropped within [`DROPS_WITHIN_NS`]: the
    /// stream cannot be followed.
    Garbled,
}

/// When the last [`DROPS_MAX`] packets were dropped, which tells a stream
/// that lost a byte from one that cannot be followed.
#[derive(Clone, Debug)]
pub struct Drops {
    /// The times, as a ring: `next` is where the oldest is.
    at: [u64; DROPS_MAX],
    next: usize,
    count: usize,
}

impl Drops {
    /// No drops yet.
    pub const fn new() -> Drops {
        Drops { at: [0; DROPS_MAX], next: 0, count: 0 }
    }

    /// Notes a drop at `now_ns`. Returns true when it is the
    /// [`DROPS_MAX`]th within [`DROPS_WITHIN_NS`], and starts counting
    /// again.
    pub fn note(&mut self, now_ns: u64) -> bool {
        self.at[self.next] = now_ns;
        self.next = (self.next + 1) % DROPS_MAX;
        self.count = (self.count + 1).min(DROPS_MAX);
        let oldest = self.at[self.next];
        if self.count == DROPS_MAX && now_ns.saturating_sub(oldest) <= DROPS_WITHIN_NS {
            self.count = 0;
            return true;
        }
        false
    }

    /// Forgets the drops: the device started over.
    pub fn clear(&mut self) {
        self.count = 0;
    }
}

impl Default for Drops {
    fn default() -> Drops {
        Drops::new()
    }
}

/// Turns what a mouse that reports sends into [`Packet`]s.
///
/// A packet's first byte always has bit 3 set, which is how a reader
/// that lost a byte finds the next packet; the bytes of one packet are
/// never [`PACKET_GAP_NS`] apart. A byte that cannot start a packet and
/// comes where one starts is dropped, and so is a packet that waited too
/// long, and the next byte starts afresh.
#[derive(Clone, Debug)]
pub struct Decoder {
    protocol: Protocol,
    bytes: [u8; 4],
    have: usize,
    /// When the last byte came.
    last_ns: u64,
    /// The byte before this one.
    previous: u8,
    drops: Drops,
}

impl Decoder {
    /// A decoder for a mouse of `protocol`, at the start of a packet.
    pub const fn new(protocol: Protocol) -> Decoder {
        Decoder { protocol, bytes: [0; 4], have: 0, last_ns: 0, previous: 0, drops: Drops::new() }
    }

    /// The mouse sent `byte` at `now_ns`.
    pub fn feed(&mut self, byte: u8, now_ns: u64) -> Feed {
        let previous = core::mem::replace(&mut self.previous, byte);
        let late = self.have > 0 && now_ns.saturating_sub(self.last_ns) > PACKET_GAP_NS;
        self.last_ns = now_ns;
        // A packet that waited too long is lost, and this byte may start
        // the next.
        if late {
            self.have = 0;
            if self.drop_one(now_ns) == Feed::Garbled {
                return Feed::Garbled;
            }
        }
        // A first byte has bit 3 set, and 0x00 never is one: after the
        // 0xAA that ends a packet or a stretch of garbage, it is a device's
        // ID after its self-test.
        if self.have == 0 && byte == MOUSE_ID && previous == SELF_TEST_PASSED {
            return self.reset();
        }
        if self.have == 0 && byte & 0x08 == 0 {
            return self.drop_one(now_ns);
        }
        self.bytes[self.have] = byte;
        self.have += 1;
        if self.bytes[..self.have] == [SELF_TEST_PASSED, MOUSE_ID] {
            return self.reset();
        }
        if self.have < self.protocol.packet_len() {
            return if late { Feed::Dropped } else { Feed::More };
        }
        self.have = 0;
        Feed::Packet(self.decode())
    }

    /// The device reset itself: the stream starts over.
    fn reset(&mut self) -> Feed {
        self.have = 0;
        self.drops.clear();
        Feed::Reset
    }

    /// Notes a drop at `now_ns`.
    fn drop_one(&mut self, now_ns: u64) -> Feed {
        if self.drops.note(now_ns) {
            self.have = 0;
            return Feed::Garbled;
        }
        Feed::Dropped
    }

    /// The packet in `bytes`.
    fn decode(&self) -> Packet {
        let [first, x, y, extra] = self.bytes;
        let axis = |count: u8, negative: bool, overflow: bool| {
            match (overflow, negative) {
                (true, true) => -255,
                (true, false) => 255,
                // The sign bit is the ninth bit of a two's complement count.
                (false, true) => i32::from(count) - 256,
                (false, false) => i32::from(count),
            }
        };
        let dx = axis(x, first & 0x10 != 0, first & 0x40 != 0);
        let up = axis(y, first & 0x20 != 0, first & 0x80 != 0);
        let mut buttons = first & 0x07;
        let toward_person = match self.protocol {
            Protocol::Plain => 0,
            Protocol::Wheel => i32::from(extra as i8),
            Protocol::Explorer => {
                buttons |= ((extra >> 4) & 0x03) << 3;
                // Four bits, two's complement.
                i32::from((extra << 4) as i8 >> 4)
            }
        };
        Packet { buttons, dx, dy: -up, wheel: -toward_person * NOTCH }
    }
}

/// What a command failed with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The device did not acknowledge in time.
    Silent,
    /// It acknowledged, and sent no reply in time.
    NoReply,
    /// It asked for the byte again more than [`RESENDS_MAX`] times.
    Resends,
    /// It answered ERROR.
    Error,
}

/// The reply bytes of a command.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reply {
    bytes: [u8; 3],
    len: usize,
}

impl Reply {
    /// The bytes the device sent, in order.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

/// What a command wants done next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Send this byte to the device.
    Send(u8),
    /// Wait for the device, or [`Command::deadline_ns`].
    Wait,
    /// The device acknowledged, and sent all the reply there is.
    Done(Reply),
    /// The command failed.
    Failed(Failure),
}

/// Whether a command waits for the acknowledgment or for the reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Waiting {
    Ack,
    Reply,
}

/// One byte sent to the device, and what comes back.
#[derive(Clone, Copy, Debug)]
pub struct Command {
    byte: u8,
    /// How many bytes follow the acknowledgment.
    replies: usize,
    ack_ns: u64,
    reply_ns: u64,
    waiting: Waiting,
    resends: u8,
    deadline_ns: u64,
    reply: Reply,
}

impl Command {
    const fn with(byte: u8, replies: usize, ack_ns: u64, reply_ns: u64) -> Command {
        Command {
            byte,
            replies,
            ack_ns,
            reply_ns,
            waiting: Waiting::Ack,
            resends: 0,
            deadline_ns: 0,
            reply: Reply { bytes: [0; 3], len: 0 },
        }
    }

    /// A byte the device only acknowledges.
    pub const fn send(byte: u8) -> Command {
        Command::with(byte, 0, ACK_NS, REPLY_NS)
    }

    /// A byte the device acknowledges and then answers with `replies` (at
    /// most three) bytes: a status request's three are the most.
    pub const fn ask(byte: u8, replies: usize) -> Command {
        Command::with(byte, replies, ACK_NS, REPLY_NS)
    }

    /// A reset: its acknowledgment, 0xAA and the ID take longer.
    pub const fn reset() -> Command {
        Command::with(RESET, 2, RESET_ACK_NS, RESET_REPLY_NS)
    }

    /// Starts the command at `now_ns`: the byte to send.
    pub fn start(&mut self, now_ns: u64) -> Step {
        self.waiting = Waiting::Ack;
        self.resends = 0;
        self.reply = Reply::default();
        self.deadline_ns = now_ns.saturating_add(self.ack_ns);
        Step::Send(self.byte)
    }

    /// When the command gives up on what it waits for, in nanoseconds of
    /// the clock `now_ns` is read from.
    pub fn deadline_ns(&self) -> u64 {
        self.deadline_ns
    }

    /// The device sent `byte`, at `now_ns`. Until it acknowledges, a byte
    /// that is no answer is a stale one of a stream and is dropped.
    pub fn feed(&mut self, byte: u8, now_ns: u64) -> Step {
        match (self.waiting, byte) {
            (Waiting::Ack, ACK) if self.replies == 0 => Step::Done(self.reply),
            (Waiting::Ack, ACK) => {
                self.waiting = Waiting::Reply;
                self.deadline_ns = now_ns.saturating_add(self.reply_ns);
                Step::Wait
            }
            (Waiting::Ack, RESEND) if self.resends < RESENDS_MAX => {
                self.resends += 1;
                self.deadline_ns = now_ns.saturating_add(self.ack_ns);
                Step::Send(self.byte)
            }
            (Waiting::Ack, RESEND) => Step::Failed(Failure::Resends),
            (Waiting::Ack, ERROR) => Step::Failed(Failure::Error),
            (Waiting::Ack, _) => Step::Wait,
            (Waiting::Reply, byte) => {
                self.reply.bytes[self.reply.len] = byte;
                self.reply.len += 1;
                if self.reply.len == self.replies { Step::Done(self.reply) } else { Step::Wait }
            }
        }
    }

    /// Time is `now_ns`: fails the command if it waited too long.
    pub fn expire(&self, now_ns: u64) -> Step {
        if now_ns < self.deadline_ns {
            return Step::Wait;
        }
        Step::Failed(match self.waiting {
            Waiting::Ack => Failure::Silent,
            Waiting::Reply => Failure::NoReply,
        })
    }
}

/// The steps of the probe, in order. Each is a run of commands whose
/// last answer, if it has one, is what the next step looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Reset: 0xAA and the ID 0 mean a mouse.
    Reset,
    /// Sample rates 200, 100, 80, then the ID: 3 means a wheel.
    Wheel,
    /// Sample rates 200, 200, 80, then the ID: 4 means five buttons.
    Explorer,
    /// 8 counts a millimeter.
    Resolution,
    /// 100 reports a second.
    Rate,
    /// Reporting on.
    Enable,
}

/// The commands of the reset.
const RESET_COMMANDS: [Command; 1] = [Command::reset()];
/// The commands of a knock: three sample rates, each set by two bytes,
/// then the ID.
const fn knock(rates: [u8; 3]) -> [Command; 7] {
    [
        Command::send(SET_RATE),
        Command::send(rates[0]),
        Command::send(SET_RATE),
        Command::send(rates[1]),
        Command::send(SET_RATE),
        Command::send(rates[2]),
        Command::ask(GET_ID, 1),
    ]
}
const WHEEL_COMMANDS: [Command; 7] = knock(WHEEL_KNOCK);
const EXPLORER_COMMANDS: [Command; 7] = knock(EXPLORER_KNOCK);
const RESOLUTION_COMMANDS: [Command; 2] =
    [Command::send(SET_RESOLUTION), Command::send(COUNTS_8_A_MM)];
const RATE_COMMANDS: [Command; 2] = [Command::send(SET_RATE), Command::send(RATE)];
const ENABLE_COMMANDS: [Command; 1] = [Command::send(ENABLE)];

impl Stage {
    /// The commands of the stage, in the order they are sent. Each stage
    /// has at least one.
    fn commands(self) -> &'static [Command] {
        match self {
            Stage::Reset => &RESET_COMMANDS,
            Stage::Wheel => &WHEEL_COMMANDS,
            Stage::Explorer => &EXPLORER_COMMANDS,
            Stage::Resolution => &RESOLUTION_COMMANDS,
            Stage::Rate => &RATE_COMMANDS,
            Stage::Enable => &ENABLE_COMMANDS,
        }
    }
}

/// Why the probe ended without a mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failed {
    /// A command of the stage failed.
    Command(Stage, Failure),
    /// The reset's answer was not 0xAA and the ID of a mouse.
    NotAMouse([u8; 2]),
}

/// What the probe wants done next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Send this byte to the device.
    Send(u8),
    /// Wait for the device, or [`Probe::deadline_ns`].
    Wait,
    /// The mouse is of this kind and reports.
    Ready(Protocol),
    /// There is no mouse to use.
    Failed(Failed),
}

/// Finds out what the device on the port is, a command at a time.
#[derive(Clone, Debug)]
pub struct Probe {
    stage: Stage,
    index: usize,
    command: Command,
    protocol: Protocol,
}

impl Probe {
    /// A probe that has sent nothing yet.
    pub const fn new() -> Probe {
        Probe {
            stage: Stage::Reset,
            index: 0,
            command: Command::reset(),
            protocol: Protocol::Plain,
        }
    }

    /// Starts at `now_ns`, from the reset.
    pub fn start(&mut self, now_ns: u64) -> Action {
        *self = Probe::new();
        self.send(now_ns)
    }

    /// When the command in flight gives up.
    pub fn deadline_ns(&self) -> u64 {
        self.command.deadline_ns()
    }

    fn send(&mut self, now_ns: u64) -> Action {
        match self.command.start(now_ns) {
            Step::Send(byte) => Action::Send(byte),
            _ => Action::Wait,
        }
    }

    /// The device sent `byte` at `now_ns`.
    pub fn feed(&mut self, byte: u8, now_ns: u64) -> Action {
        let step = self.command.feed(byte, now_ns);
        self.after(step, now_ns)
    }

    /// Time is `now_ns`: gives up on a command that waited too long.
    pub fn expire(&mut self, now_ns: u64) -> Action {
        let step = self.command.expire(now_ns);
        self.after(step, now_ns)
    }

    fn after(&mut self, step: Step, now_ns: u64) -> Action {
        match step {
            Step::Send(byte) => Action::Send(byte),
            Step::Wait => Action::Wait,
            // A mouse that does not take a knock is a mouse without what
            // the knock asks of it, as Linux takes one.
            Step::Failed(_) if matches!(self.stage, Stage::Wheel | Stage::Explorer) => {
                self.begin(Stage::Resolution, now_ns)
            }
            Step::Failed(failure) => Action::Failed(Failed::Command(self.stage, failure)),
            Step::Done(reply) => self.next(reply, now_ns),
        }
    }

    /// Starts `stage` at `now_ns`, from its first command.
    fn begin(&mut self, stage: Stage, now_ns: u64) -> Action {
        self.stage = stage;
        self.index = 0;
        self.command = stage.commands()[0];
        self.send(now_ns)
    }

    /// The command finished with `reply`: the next of the stage, or the
    /// stage after it.
    fn next(&mut self, reply: Reply, now_ns: u64) -> Action {
        self.index += 1;
        if let Some(&command) = self.stage.commands().get(self.index) {
            self.command = command;
            return self.send(now_ns);
        }
        let after = match (self.stage, reply.bytes()) {
            (Stage::Reset, &[SELF_TEST_PASSED, MOUSE_ID]) => Stage::Wheel,
            (Stage::Reset, _) => {
                let [passed, id, _] = reply.bytes;
                return Action::Failed(Failed::NotAMouse([passed, id]));
            }
            (Stage::Wheel, &[WHEEL_ID]) => {
                self.protocol = Protocol::Wheel;
                Stage::Explorer
            }
            (Stage::Explorer, &[EXPLORER_ID]) => {
                self.protocol = Protocol::Explorer;
                Stage::Resolution
            }
            (Stage::Wheel | Stage::Explorer, _) => Stage::Resolution,
            (Stage::Resolution, _) => Stage::Rate,
            (Stage::Rate, _) => Stage::Enable,
            (Stage::Enable, _) => return Action::Ready(self.protocol),
        };
        self.begin(after, now_ns)
    }
}

impl Default for Probe {
    fn default() -> Probe {
        Probe::new()
    }
}

/// What a mouse's state machine wants done after a byte or a look at the
/// clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// Nothing.
    Quiet,
    /// Send this byte to the device.
    Send(u8),
    /// The probe ended: the mouse reports, packets follow.
    Ready(Protocol),
    /// A packet came.
    Packet(Packet),
    /// The probe ended without a mouse.
    NoMouse(Failed),
    /// The mouse reset itself or sent what cannot be followed: it is no
    /// longer reporting, and [`Mouse::start`] probes it again.
    Lost(Feed),
}

/// Where the mouse is.
#[derive(Clone, Debug)]
enum State {
    /// Nothing is asked of it, and what it sends is dropped.
    Idle,
    Probing(Probe),
    Reporting(Decoder),
}

/// The state machine of the device on the second port.
#[derive(Clone, Debug)]
pub struct Mouse {
    state: State,
}

impl Mouse {
    /// A mouse that is not probed yet.
    pub const fn new() -> Mouse {
        Mouse { state: State::Idle }
    }

    /// Probes it from the reset, at `now_ns`: as at boot, and again after
    /// [`Event::Lost`].
    pub fn start(&mut self, now_ns: u64) -> Event {
        let mut probe = Probe::new();
        let action = probe.start(now_ns);
        self.state = State::Probing(probe);
        self.probed(action)
    }

    /// The device sent `byte` at `now_ns`.
    pub fn feed(&mut self, byte: u8, now_ns: u64) -> Event {
        match &mut self.state {
            State::Idle => Event::Quiet,
            State::Probing(probe) => {
                let action = probe.feed(byte, now_ns);
                self.probed(action)
            }
            State::Reporting(decoder) => match decoder.feed(byte, now_ns) {
                Feed::More | Feed::Dropped => Event::Quiet,
                Feed::Packet(packet) => Event::Packet(packet),
                lost @ (Feed::Reset | Feed::Garbled) => {
                    self.state = State::Idle;
                    Event::Lost(lost)
                }
            },
        }
    }

    /// Time is `now_ns`.
    pub fn expire(&mut self, now_ns: u64) -> Event {
        let State::Probing(probe) = &mut self.state else { return Event::Quiet };
        let action = probe.expire(now_ns);
        self.probed(action)
    }

    /// When [`Mouse::expire`] next has something to do, if it will.
    pub fn deadline_ns(&self) -> Option<u64> {
        match &self.state {
            State::Probing(probe) => Some(probe.deadline_ns()),
            State::Idle | State::Reporting(_) => None,
        }
    }

    fn probed(&mut self, action: Action) -> Event {
        match action {
            Action::Send(byte) => Event::Send(byte),
            Action::Wait => Event::Quiet,
            Action::Ready(protocol) => {
                self.state = State::Reporting(Decoder::new(protocol));
                Event::Ready(protocol)
            }
            Action::Failed(failed) => {
                self.state = State::Idle;
                Event::NoMouse(failed)
            }
        }
    }
}

impl Default for Mouse {
    fn default() -> Mouse {
        Mouse::new()
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    const MS: u64 = 1_000_000;

    /// Feeds `bytes` one millisecond apart from `start_ns` and returns
    /// what each made.
    fn feed_all(decoder: &mut Decoder, bytes: &[u8], start_ns: u64) -> Vec<Feed> {
        let times = (0..).map(|step| start_ns + step * MS);
        bytes.iter().zip(times).map(|(&byte, at)| decoder.feed(byte, at)).collect()
    }

    fn packet(buttons: u8, dx: i32, dy: i32, wheel: i32) -> Feed {
        Feed::Packet(Packet { buttons, dx, dy, wheel })
    }

    #[test]
    fn a_three_byte_packet_is_motion_and_buttons() {
        let mut decoder = Decoder::new(Protocol::Plain);
        let feeds = feed_all(&mut decoder, &[0x0b, 5, 3], 0);
        // The left and right buttons; the mouse counts up, the hub down.
        assert_eq!(feeds, [Feed::More, Feed::More, packet(0b011, 5, -3, 0)]);
    }

    #[test]
    fn a_count_below_zero_has_its_sign_in_the_first_byte() {
        let mut decoder = Decoder::new(Protocol::Plain);
        // X sign (bit 4) with 0xfb is -5, Y sign (bit 5) with 0xfd is -3.
        let feeds = feed_all(&mut decoder, &[0x08 | 0x10 | 0x20 | 0x04, 0xfb, 0xfd], 0);
        assert_eq!(feeds[2], packet(0b100, -5, 3, 0));
    }

    #[test]
    fn an_overflow_is_the_most_the_count_holds() {
        let mut decoder = Decoder::new(Protocol::Plain);
        let feeds = feed_all(&mut decoder, &[0x08 | 0x40 | 0x80 | 0x20, 0x07, 0x09], 0);
        assert_eq!(feeds[2], packet(0, 255, 255, 0));
    }

    #[test]
    fn a_wheel_packet_has_four_bytes_and_z_counts_toward_the_person() {
        let mut decoder = Decoder::new(Protocol::Wheel);
        let feeds = feed_all(&mut decoder, &[0x08, 0, 0, 0x01, 0x08, 0, 0, 0xff], 0);
        // Toward the person scrolls down: negative.
        assert_eq!(feeds[3], packet(0, 0, 0, -120));
        assert_eq!(feeds[7], packet(0, 0, 0, 120));
    }

    #[test]
    fn a_wheel_mouse_has_no_more_than_three_buttons() {
        let mut decoder = Decoder::new(Protocol::Wheel);
        let feeds = feed_all(&mut decoder, &[0x08, 0, 0, 0x30], 0);
        // The byte is all wheel: 0x30 is a count of 48 notches.
        assert_eq!(feeds[3], packet(0, 0, 0, -48 * 120));
    }

    #[test]
    fn an_explorer_packet_has_five_buttons_and_four_bits_of_wheel() {
        let mut decoder = Decoder::new(Protocol::Explorer);
        let feeds = feed_all(&mut decoder, &[0x08, 0, 0, 0x30, 0x09, 0, 0, 0x08], 0);
        assert_eq!(feeds[3], packet(0b11000, 0, 0, 0));
        // 0x8 is -8: eight notches away from the person.
        assert_eq!(feeds[7], packet(0b00001, 0, 0, 8 * 120));
        let feeds = feed_all(&mut decoder, &[0x08, 0, 0, 0x07], 10);
        assert_eq!(feeds[3], packet(0, 0, 0, -7 * 120));
    }

    #[test]
    fn a_first_byte_without_bit_3_is_dropped_and_the_next_byte_starts_a_packet() {
        let mut decoder = Decoder::new(Protocol::Plain);
        let feeds = feed_all(&mut decoder, &[0x01, 0x02, 0x09, 4, 2], 0);
        assert_eq!(
            feeds,
            [Feed::Dropped, Feed::Dropped, Feed::More, Feed::More, packet(1, 4, -2, 0)]
        );
    }

    #[test]
    fn a_lost_byte_is_found_again_by_the_bytes_that_cannot_start_a_packet() {
        let mut decoder = Decoder::new(Protocol::Plain);
        // The second packet lost its x: it ends with the next packet's
        // first byte, and the bytes after are dropped until one with bit 3.
        let stream = [0x09, 1, 1, 0x09, 3, 0x0a, 1, 1, 0x09, 4, 2];
        let feeds = feed_all(&mut decoder, &stream, 0);
        assert_eq!(feeds[2], packet(1, 1, -1, 0));
        assert!(matches!(feeds[5], Feed::Packet(_)));
        assert_eq!(&feeds[6..8], [Feed::Dropped, Feed::Dropped]);
        assert_eq!(feeds[10], packet(1, 4, -2, 0));
    }

    #[test]
    fn a_packet_that_waits_half_a_second_for_its_next_byte_is_dropped() {
        let mut decoder = Decoder::new(Protocol::Plain);
        assert_eq!(decoder.feed(0x09, 0), Feed::More);
        assert_eq!(decoder.feed(5, MS), Feed::More);
        // The y never came. The next packet is read on its own.
        let at = MS + PACKET_GAP_NS + 1;
        assert_eq!(decoder.feed(0x0a, at), Feed::Dropped);
        assert_eq!(decoder.feed(7, at + MS), Feed::More);
        assert_eq!(decoder.feed(2, at + 2 * MS), packet(0b010, 7, -2, 0));
    }

    #[test]
    fn a_gap_of_exactly_half_a_second_is_kept() {
        let mut decoder = Decoder::new(Protocol::Plain);
        assert_eq!(decoder.feed(0x09, 0), Feed::More);
        assert_eq!(decoder.feed(5, PACKET_GAP_NS), Feed::More);
        assert_eq!(decoder.feed(2, 2 * PACKET_GAP_NS), packet(1, 5, -2, 0));
    }

    #[test]
    fn a_late_byte_that_cannot_start_a_packet_is_dropped_too() {
        let mut decoder = Decoder::new(Protocol::Plain);
        assert_eq!(decoder.feed(0x09, 0), Feed::More);
        assert_eq!(decoder.feed(0x01, PACKET_GAP_NS + 1), Feed::Dropped);
        assert_eq!(decoder.feed(0x09, PACKET_GAP_NS + 2), Feed::More);
    }

    #[test]
    fn ten_packets_dropped_within_a_second_are_a_stream_to_probe_again() {
        let mut decoder = Decoder::new(Protocol::Plain);
        for step in 0..9 {
            assert_eq!(decoder.feed(0x01, step * 100 * MS), Feed::Dropped);
        }
        assert_eq!(decoder.feed(0x01, 900 * MS), Feed::Garbled);
        // The count starts over.
        assert_eq!(decoder.feed(0x01, 901 * MS), Feed::Dropped);
    }

    #[test]
    fn ten_drops_spread_over_more_than_a_second_are_not() {
        let mut decoder = Decoder::new(Protocol::Plain);
        for step in 0..30 {
            assert_eq!(decoder.feed(0x01, step * 150 * MS), Feed::Dropped);
        }
    }

    #[test]
    fn a_self_test_byte_and_a_zero_between_packets_is_a_device_that_reset_itself() {
        let mut decoder = Decoder::new(Protocol::Plain);
        let feeds = feed_all(&mut decoder, &[0x09, 1, 1, 0xaa, 0x00], 0);
        assert_eq!(feeds[3], Feed::More);
        assert_eq!(feeds[4], Feed::Reset);
        // What follows is read as the stream of a device that does not
        // report yet: the mouse is probed again before packets.
        assert_eq!(decoder.feed(0x09, 10 * MS), Feed::More);
    }

    #[test]
    fn a_self_test_byte_and_a_zero_in_the_middle_of_a_packet_is_a_reset_too() {
        let mut decoder = Decoder::new(Protocol::Plain);
        let feeds = feed_all(&mut decoder, &[0x09, 1, 0xaa, 0x00], 0);
        assert!(matches!(feeds[2], Feed::Packet(_)));
        assert_eq!(feeds[3], Feed::Reset);
    }

    #[test]
    fn a_count_of_0xaa_and_a_zero_after_it_is_motion_not_a_reset() {
        let mut decoder = Decoder::new(Protocol::Plain);
        let feeds = feed_all(&mut decoder, &[0x09, 0xaa, 0x00], 0);
        assert_eq!(feeds[2], packet(1, 170, 0, 0));
    }

    #[test]
    fn a_packet_says_the_motion_that_is_not_zero_and_the_buttons_that_changed() {
        let packet = Packet { buttons: 0b01011, dx: 3, dy: -4, wheel: 0 };
        let mut said = [Said::key(0, false); SAID_MAX];
        let count = packet.said(0b00001, &mut said);
        assert_eq!(
            &said[..count],
            [
                Said::moved(REL_X, 3),
                Said::moved(REL_Y, -4),
                Said::key(BTN_RIGHT, true),
                Said::key(BTN_SIDE, true)
            ]
        );
        let count = Packet { buttons: 0, dx: 0, dy: 0, wheel: 120 }.said(0b00101, &mut said);
        assert_eq!(
            &said[..count],
            [
                Said::moved(REL_WHEEL_HI_RES, 120),
                Said::key(BTN_LEFT, false),
                Said::key(BTN_MIDDLE, false)
            ]
        );
    }

    #[test]
    fn what_the_hub_is_told_of_a_mouse_follows_its_protocol() {
        let plain = Protocol::Plain.about("ps2-aux");
        assert!(plain.keys.has(BTN_MIDDLE) && !plain.keys.has(BTN_SIDE));
        assert!(plain.moves.has(REL_Y) && !plain.moves.has(REL_WHEEL_HI_RES));
        let wheel = Protocol::Wheel.about("ps2-aux");
        assert!(wheel.moves.has(REL_WHEEL_HI_RES) && !wheel.keys.has(BTN_EXTRA));
        let explorer = Protocol::Explorer.about("ps2-aux");
        assert!(explorer.keys.has(BTN_SIDE) && explorer.keys.has(BTN_EXTRA));
        assert_eq!(explorer.bus, BUS_I8042);
        assert_eq!(crate::device::text(&explorer.name), "PS/2 mouse");
        assert_eq!(crate::device::text(&explorer.place), "ps2-aux");
    }

    #[test]
    fn a_command_waits_200_ms_for_its_acknowledgment() {
        let mut command = Command::send(ENABLE);
        assert_eq!(command.start(1_000), Step::Send(ENABLE));
        assert_eq!(command.expire(1_000 + ACK_NS - 1), Step::Wait);
        assert_eq!(command.expire(1_000 + ACK_NS), Step::Failed(Failure::Silent));
        assert_eq!(command.feed(ACK, 1_000 + 5 * MS), Step::Done(Reply::default()));
    }

    #[test]
    fn a_command_with_a_reply_waits_500_ms_for_it_after_the_acknowledgment() {
        let mut command = Command::ask(GET_ID, 1);
        command.start(0);
        assert_eq!(command.feed(ACK, 100 * MS), Step::Wait);
        assert_eq!(command.deadline_ns(), 100 * MS + REPLY_NS);
        assert_eq!(command.expire(100 * MS + REPLY_NS - 1), Step::Wait);
        assert_eq!(command.expire(100 * MS + REPLY_NS), Step::Failed(Failure::NoReply));
        let Step::Done(reply) = command.feed(3, 150 * MS) else { panic!("no reply") };
        assert_eq!(reply.bytes(), [3]);
    }

    #[test]
    fn a_reset_waits_a_second_for_its_acknowledgment_and_4_seconds_for_the_rest() {
        let mut command = Command::reset();
        assert_eq!(command.start(0), Step::Send(RESET));
        assert_eq!(command.expire(999 * MS), Step::Wait);
        assert_eq!(command.expire(1_000 * MS), Step::Failed(Failure::Silent));
        assert_eq!(command.feed(ACK, 900 * MS), Step::Wait);
        assert_eq!(command.expire(900 * MS + 3_999 * MS), Step::Wait);
        assert_eq!(command.feed(SELF_TEST_PASSED, 3_000 * MS), Step::Wait);
        assert_eq!(command.expire(900 * MS + 4_000 * MS), Step::Failed(Failure::NoReply));
        let Step::Done(reply) = command.feed(MOUSE_ID, 3_100 * MS) else { panic!("no reply") };
        assert_eq!(reply.bytes(), [SELF_TEST_PASSED, MOUSE_ID]);
    }

    #[test]
    fn resend_repeats_the_byte_at_most_twice() {
        let mut command = Command::send(SET_RATE);
        command.start(0);
        assert_eq!(command.feed(RESEND, MS), Step::Send(SET_RATE));
        // Each repeat has the whole wait for its acknowledgment.
        assert_eq!(command.deadline_ns(), MS + ACK_NS);
        assert_eq!(command.feed(RESEND, 2 * MS), Step::Send(SET_RATE));
        assert_eq!(command.feed(RESEND, 3 * MS), Step::Failed(Failure::Resends));
    }

    #[test]
    fn a_command_goes_on_after_a_resend_that_is_then_acknowledged() {
        let mut command = Command::send(SET_RATE);
        command.start(0);
        assert_eq!(command.feed(RESEND, MS), Step::Send(SET_RATE));
        assert_eq!(command.feed(ACK, 2 * MS), Step::Done(Reply::default()));
    }

    #[test]
    fn error_ends_the_command() {
        let mut command = Command::send(SET_RATE);
        command.start(0);
        assert_eq!(command.feed(ERROR, MS), Step::Failed(Failure::Error));
    }

    #[test]
    fn a_byte_that_is_no_answer_before_the_acknowledgment_is_dropped() {
        let mut command = Command::ask(GET_ID, 1);
        command.start(0);
        assert_eq!(command.feed(0x09, MS), Step::Wait);
        assert_eq!(command.feed(ACK, 2 * MS), Step::Wait);
        // Once it acknowledged, even a byte that looks like RESEND is a reply.
        let Step::Done(reply) = command.feed(RESEND, 3 * MS) else { panic!("no reply") };
        assert_eq!(reply.bytes(), [RESEND]);
    }

    /// A mouse that answers as one does, and keeps what it was sent.
    struct Sim {
        /// The ID it has now: 0, or 3 and 4 after their knocks.
        id: u8,
        has_wheel: bool,
        has_explorer: bool,
        /// Every byte it was sent, in order.
        log: Vec<u8>,
        /// The sample rates it was set, since its reset.
        rates: Vec<u8>,
        /// The byte that is an argument, which the command before asked for.
        wants_argument: Option<u8>,
        /// A byte it answers with RESEND the first time.
        resend: Option<u8>,
        reports: bool,
    }

    impl Sim {
        fn new(has_wheel: bool, has_explorer: bool) -> Sim {
            Sim {
                id: 0,
                has_wheel,
                has_explorer,
                log: Vec::new(),
                rates: Vec::new(),
                wants_argument: None,
                resend: None,
                reports: false,
            }
        }

        fn answer(&mut self, byte: u8) -> Vec<u8> {
            if self.resend == Some(byte) {
                self.resend = None;
                return alloc::vec![RESEND];
            }
            self.log.push(byte);
            if let Some(command) = self.wants_argument.take() {
                if command == SET_RATE {
                    self.knocked(byte);
                }
                return alloc::vec![ACK];
            }
            match byte {
                RESET => {
                    *self = Sim {
                        log: core::mem::take(&mut self.log),
                        resend: self.resend,
                        ..Sim::new(self.has_wheel, self.has_explorer)
                    };
                    alloc::vec![ACK, SELF_TEST_PASSED, MOUSE_ID]
                }
                SET_RATE | SET_RESOLUTION => {
                    self.wants_argument = Some(byte);
                    alloc::vec![ACK]
                }
                GET_ID => alloc::vec![ACK, self.id],
                ENABLE => {
                    self.reports = true;
                    alloc::vec![ACK]
                }
                _ => alloc::vec![ERROR],
            }
        }

        fn knocked(&mut self, rate: u8) {
            self.rates.push(rate);
            let last = &self.rates[self.rates.len().saturating_sub(3)..];
            if self.has_wheel && last == WHEEL_KNOCK {
                self.id = WHEEL_ID;
            } else if self.has_explorer && self.id == WHEEL_ID && last == EXPLORER_KNOCK {
                self.id = EXPLORER_ID;
            }
        }
    }

    /// Runs `mouse`'s probe against `sim` with a millisecond between a
    /// byte and its answer; returns every event of it, the last of which
    /// ends it.
    fn run_probe(mouse: &mut Mouse, sim: &mut Sim, now_ns: &mut u64) -> Vec<Event> {
        let mut events = Vec::new();
        let mut event = mouse.start(*now_ns);
        while let Event::Send(byte) = event {
            event = Event::Quiet;
            for answer in sim.answer(byte) {
                *now_ns += MS;
                match mouse.feed(answer, *now_ns) {
                    Event::Quiet => {}
                    other => {
                        events.push(other);
                        event = other;
                    }
                }
            }
        }
        events
    }

    fn probe(mouse: &mut Mouse, sim: &mut Sim, now_ns: &mut u64) -> Event {
        run_probe(mouse, sim, now_ns).pop().unwrap_or(Event::Quiet)
    }

    const WHEEL_KNOCK_BYTES: [u8; 7] = [SET_RATE, 200, SET_RATE, 100, SET_RATE, 80, GET_ID];
    const EXPLORER_KNOCK_BYTES: [u8; 7] = [SET_RATE, 200, SET_RATE, 200, SET_RATE, 80, GET_ID];
    const SETTINGS: [u8; 5] = [SET_RESOLUTION, 3, SET_RATE, 100, ENABLE];

    #[test]
    fn a_mouse_without_a_wheel_gets_the_wheel_knock_and_the_settings() {
        let (mut mouse, mut sim, mut now) = (Mouse::new(), Sim::new(false, false), 0);
        assert_eq!(probe(&mut mouse, &mut sim, &mut now), Event::Ready(Protocol::Plain));
        let mut expected = alloc::vec![RESET];
        expected.extend(WHEEL_KNOCK_BYTES);
        expected.extend(SETTINGS);
        assert_eq!(sim.log, expected);
        assert!(sim.reports);
    }

    #[test]
    fn a_wheel_mouse_is_asked_the_explorer_knock_too() {
        let (mut mouse, mut sim, mut now) = (Mouse::new(), Sim::new(true, false), 0);
        assert_eq!(probe(&mut mouse, &mut sim, &mut now), Event::Ready(Protocol::Wheel));
        let mut expected = alloc::vec![RESET];
        expected.extend(WHEEL_KNOCK_BYTES);
        expected.extend(EXPLORER_KNOCK_BYTES);
        expected.extend(SETTINGS);
        assert_eq!(sim.log, expected);
    }

    #[test]
    fn an_explorer_mouse_has_five_buttons() {
        let (mut mouse, mut sim, mut now) = (Mouse::new(), Sim::new(true, true), 0);
        assert_eq!(probe(&mut mouse, &mut sim, &mut now), Event::Ready(Protocol::Explorer));
    }

    #[test]
    fn a_resend_in_the_middle_of_the_knock_costs_nothing_but_the_byte() {
        let (mut mouse, mut sim, mut now) = (Mouse::new(), Sim::new(true, false), 0);
        sim.resend = Some(200);
        assert_eq!(probe(&mut mouse, &mut sim, &mut now), Event::Ready(Protocol::Wheel));
    }

    #[test]
    fn a_silent_port_ends_the_probe_at_the_resets_second() {
        let mut mouse = Mouse::new();
        assert_eq!(mouse.start(0), Event::Send(RESET));
        assert_eq!(mouse.deadline_ns(), Some(RESET_ACK_NS));
        assert_eq!(mouse.expire(RESET_ACK_NS - 1), Event::Quiet);
        assert_eq!(
            mouse.expire(RESET_ACK_NS),
            Event::NoMouse(Failed::Command(Stage::Reset, Failure::Silent))
        );
        assert_eq!(mouse.deadline_ns(), None);
    }

    #[test]
    fn a_device_that_answers_the_reset_as_a_keyboard_is_no_mouse() {
        let mut mouse = Mouse::new();
        mouse.start(0);
        mouse.feed(ACK, MS);
        mouse.feed(SELF_TEST_PASSED, 2 * MS);
        assert_eq!(
            mouse.feed(0xab, 3 * MS),
            Event::NoMouse(Failed::NotAMouse([SELF_TEST_PASSED, 0xab]))
        );
    }

    #[test]
    fn a_reply_is_never_read_as_motion() {
        let mut mouse = Mouse::new();
        mouse.start(0);
        // Bytes that would be packets if the decoder had them: every one is
        // a command's answer or dropped before the first is acknowledged.
        let bytes = [ACK, SELF_TEST_PASSED, MOUSE_ID, 0x09, 5, 3, ACK, 0x09, 5, 3];
        for (step, byte) in bytes.into_iter().enumerate() {
            let event = mouse.feed(byte, step as u64 * MS);
            assert!(!matches!(event, Event::Packet(_)), "byte {step} was read as motion");
        }
    }

    #[test]
    fn the_ids_of_the_knocks_are_never_packets_whatever_they_look_like() {
        let (mut mouse, mut sim, mut now) = (Mouse::new(), Sim::new(true, true), 0);
        let events = run_probe(&mut mouse, &mut sim, &mut now);
        assert!(events.iter().all(|event| !matches!(event, Event::Packet(_))));
        assert_eq!(events.last(), Some(&Event::Ready(Protocol::Explorer)));
    }

    #[test]
    fn packets_reach_the_decoder_only_after_the_enable_is_acknowledged() {
        let (mut mouse, mut sim, mut now) = (Mouse::new(), Sim::new(false, false), 0);
        probe(&mut mouse, &mut sim, &mut now);
        let events: Vec<Event> =
            [0x09, 5, 3].into_iter().map(|byte| mouse.feed(byte, now + MS)).collect();
        assert_eq!(events[2], Event::Packet(Packet { buttons: 1, dx: 5, dy: -3, wheel: 0 }));
    }

    #[test]
    fn a_mouse_that_resets_in_its_packets_is_probed_again_and_comes_back_the_same() {
        let (mut mouse, mut sim, mut now) = (Mouse::new(), Sim::new(true, false), 0);
        assert_eq!(probe(&mut mouse, &mut sim, &mut now), Event::Ready(Protocol::Wheel));
        for byte in [0x09, 1, 1, 0] {
            now += MS;
            mouse.feed(byte, now);
        }
        now += MS;
        mouse.feed(SELF_TEST_PASSED, now);
        now += MS;
        assert_eq!(mouse.feed(MOUSE_ID, now), Event::Lost(Feed::Reset));
        // Nothing more is read as motion until it is probed again.
        now += MS;
        assert_eq!(mouse.feed(0x09, now), Event::Quiet);
        assert_eq!(probe(&mut mouse, &mut sim, &mut now), Event::Ready(Protocol::Wheel));
    }

    #[test]
    fn a_mouse_that_refuses_a_knock_is_a_plain_mouse() {
        let mut probe = Probe::new();
        assert_eq!(probe.start(0), Action::Send(RESET));
        let mut last = Action::Wait;
        for byte in [ACK, SELF_TEST_PASSED, MOUSE_ID] {
            last = probe.feed(byte, MS);
        }
        assert_eq!(last, Action::Send(SET_RATE));
        // ERROR to the knock's first byte: on to the resolution.
        assert_eq!(probe.feed(ERROR, 2 * MS), Action::Send(SET_RESOLUTION));
        let acks: Vec<Action> = (0..5).map(|at| probe.feed(ACK, (3 + at) * MS)).collect();
        assert_eq!(acks.last(), Some(&Action::Ready(Protocol::Plain)));
    }

    #[test]
    fn a_stream_that_cannot_be_followed_is_probed_again() {
        let (mut mouse, mut sim, mut now) = (Mouse::new(), Sim::new(false, false), 0);
        probe(&mut mouse, &mut sim, &mut now);
        let mut last = Event::Quiet;
        for _ in 0..DROPS_MAX {
            now += 10 * MS;
            last = mouse.feed(0x01, now);
        }
        assert_eq!(last, Event::Lost(Feed::Garbled));
    }

    #[test]
    fn aux_is_probed_only_when_acpi_names_a_ps2_mouse() {
        assert!(aux_wanted(Setting::Auto, true));
        assert!(!aux_wanted(Setting::Auto, false));
    }

    #[test]
    fn the_flag_overrides_what_acpi_says() {
        assert!(aux_wanted(Setting::On, false));
        assert!(!aux_wanted(Setting::Off, true));
    }

    #[test]
    fn the_flags_value_names_the_setting() {
        assert_eq!(Setting::from_flag(Some("on")), Setting::On);
        assert_eq!(Setting::from_flag(Some("off")), Setting::Off);
        assert_eq!(Setting::from_flag(None), Setting::Auto);
        assert_eq!(Setting::from_flag(Some("maybe")), Setting::Auto);
    }

    #[test]
    fn the_ids_acpi_names_a_ps2_mouse_by_are_the_ps2_ones() {
        assert!(MOUSE_IDS.contains(&c"PNP0F03") && MOUSE_IDS.contains(&c"PNP0F13"));
        for id in MOUSE_IDS {
            // An ID of three letters of a maker and four hex digits, as
            // uACPI gives `_HID` and `_CID`.
            let id = id.to_str().unwrap_or("");
            let (maker, number) = id.split_at(3.min(id.len()));
            assert!(maker.bytes().all(|b| b.is_ascii_uppercase()), "{id}");
            assert!(number.len() == 4 && number.bytes().all(|b| b.is_ascii_hexdigit()), "{id}");
            assert!(!number.bytes().any(|b| b.is_ascii_lowercase()), "{id}");
        }
    }
}
