// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A smart card reader (USB CCID 1.1): powering the card in its one slot and
//! carrying commands to it, in whichever of the class's exchange levels the
//! reader works.
//!
//! Only slot 0 is used. A reader that wants each character of a card's
//! protocol from the computer is refused by name.

use std::io;
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use crate::Error;
use crate::apdu::{ANSWER_MAX, Apdu, Card, Response};
use crate::atr::Atr;
use crate::t0;
use crate::t1::{Block, IFS_MAX, T1};

/// A way to pass a reader's messages to it and back.
pub trait Pipe {
    /// Sends one message.
    ///
    /// # Errors
    ///
    /// Why it was not sent.
    fn write(&mut self, message: &[u8]) -> io::Result<()>;
    /// Receives one transfer, waiting no longer than `until`. `into` holds a
    /// multiple of every packet size.
    ///
    /// # Errors
    ///
    /// Why nothing came; `ErrorKind::TimedOut` once `until` has passed.
    fn read(&mut self, into: &mut [u8], until: Instant) -> io::Result<usize>;
}

// The messages, and what answers them.
const SET_PARAMETERS: u8 = 0x61;
const POWER_ON: u8 = 0x62;
const POWER_OFF: u8 = 0x63;
const GET_SLOT_STATUS: u8 = 0x65;
const GET_PARAMETERS: u8 = 0x6c;
const XFR_BLOCK: u8 = 0x6f;
const DATA_BLOCK: u8 = 0x80;
const SLOT_STATUS: u8 = 0x81;
const PARAMETERS: u8 = 0x82;
const NOTIFY_SLOT_CHANGE: u8 = 0x50;

// dwFeatures.
const AUTOMATIC_PARAMETERS: u32 = 0x2;
const AUTOMATIC_VOLTAGE: u32 = 0x8;
const AUTOMATIC_NEGOTIATION: u32 = 0x40 | 0x80;
const AUTOMATIC_IFSD: u32 = 0x400;
const LEVEL_TPDU: u32 = 0x1_0000;
const LEVEL_SHORT_APDU: u32 = 0x2_0000;
const LEVEL_EXTENDED_APDU: u32 = 0x4_0000;

/// The bytes of a message before its data.
const HEADER: usize = 10;
/// The length of the class descriptor, and its type.
const DESCRIPTOR: usize = 54;
const DESCRIPTOR_TYPE: u8 = 0x21;
/// The smallest dwMaxCCIDMessageLength that is taken, for blocks and for
/// whole commands: a short command of the largest size and its header.
const MESSAGE_MIN_TPDU: usize = 64;
const MESSAGE_MIN_APDU: usize = HEADER + 261;
/// The longest message: an extended command or answer and its header.
const MESSAGE_MAX: usize = HEADER + ANSWER_MAX + 10;
/// Every packet size of a bulk pipe divides this.
const PACKET: usize = 1024;
/// The longest a command takes, time extensions and all.
const COMMAND_MAX: Duration = Duration::from_secs(60);
/// The most time extensions of one command, for a reader that sends them
/// faster than any card works.
const EXTENSIONS_MAX: u32 = 4096;
/// The most late answers and empty transfers that are passed over.
const STALE_MAX: u32 = 8;

/// The words for a reader's error code (CCID 1.1 table 6.2-2).
pub(crate) fn reader_words(code: u8) -> &'static str {
    match code {
        0x00 => "The card reader does not know the command. Try another reader.",
        0xe0 => "The card reader is busy. Wait a moment and try again.",
        0xef => "Entering the PIN on the reader was cancelled. Try again.",
        0xf0 => "No PIN was entered on the reader in time. Try again.",
        0xf2 => "The card reader is still busy with the card. Wait a moment and try again.",
        0xf3 => "The card was shut off. Take it out and put it back.",
        0xf4 => "The card answered out of turn. Take it out and put it back.",
        0xf5 => "The reader cannot power this kind of card. Use another reader.",
        0xf6 => "The reader does not speak this card's protocol. Use another reader.",
        0xf7 | 0xf8 => "The card's first answer is broken. Clean its contacts and put it in again.",
        0xfb => "The card reader has a hardware fault. Unplug it, or take out the card.",
        0xfc => "The card sent more than the reader holds. Take it out and try again.",
        0xfd => "The card's answer arrived damaged. Clean its contacts and try again.",
        0xfe => {
            "The card does not answer. Check that it is the right way round and push it all the way in."
        }
        0xff => "The command was cancelled. Try again.",
        // Below 0x80 it is the place of a field the reader would not take.
        0x01..=0x7f => "The card reader would not take a setting. Try another reader.",
        _ => "The card reader failed. Unplug it and plug it in again.",
    }
}

/// How much of a command the reader does itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// It carries the blocks of T=0 or T=1.
    Tpdu,
    /// It takes whole short commands.
    ShortApdu,
    /// It takes whole commands, extended ones too, in one message or several.
    ExtendedApdu,
}

/// What a reader says of itself in its class descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Descriptor {
    /// bVoltageSupport: 5 V, 3 V and 1.8 V in bits 0 to 2.
    pub voltages: u8,
    /// dwProtocols: T=0 in bit 0, T=1 in bit 1.
    pub protocols: u32,
    /// dwFeatures.
    pub features: u32,
    /// dwMaxCCIDMessageLength, cut to the longest message there is.
    pub message_max: usize,
    /// The exchange level its features name.
    pub level: Level,
}

impl Descriptor {
    /// Reads the descriptor from `bytes`.
    ///
    /// # Errors
    ///
    /// [`Error::Protocol`] for bytes that are no CCID descriptor, and
    /// [`Error::Unsupported`] for a reader at character level.
    pub fn parse(bytes: &[u8]) -> Result<Descriptor, Error> {
        let Some(bytes) = bytes.first_chunk::<DESCRIPTOR>() else {
            return Err(Error::Protocol("a reader's description that is cut off"));
        };
        if usize::from(bytes[0]) != DESCRIPTOR || bytes[1] != DESCRIPTOR_TYPE {
            return Err(Error::Protocol("a reader's description of another kind"));
        }
        let long = |at: usize| {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        let features = long(40);
        let level = if features & LEVEL_EXTENDED_APDU != 0 {
            Level::ExtendedApdu
        } else if features & LEVEL_SHORT_APDU != 0 {
            Level::ShortApdu
        } else if features & LEVEL_TPDU != 0 {
            Level::Tpdu
        } else {
            return Err(Error::Unsupported("a card reader that works character by character"));
        };
        let message_max = usize::try_from(long(44)).unwrap_or(usize::MAX).min(MESSAGE_MAX);
        let least = if level == Level::Tpdu { MESSAGE_MIN_TPDU } else { MESSAGE_MIN_APDU };
        if message_max < least {
            return Err(Error::Protocol("a reader whose messages are too short"));
        }
        Ok(Descriptor { voltages: bytes[5], protocols: long(6), features, message_max, level })
    }

    /// bPowerSelect for each way to power a card: the reader's own choice
    /// first, then from the lowest voltage up, which harms no card.
    fn power(&self) -> Vec<u8> {
        let mut selects = Vec::new();
        if self.features & AUTOMATIC_VOLTAGE != 0 {
            selects.push(0);
        }
        for (bit, select) in [(4, 3), (2, 2), (1, 1)] {
            if self.voltages & bit != 0 {
                selects.push(select);
            }
        }
        if selects.is_empty() {
            selects.push(1);
        }
        selects
    }
}

/// What a reader's interrupt pipe says when a card goes in or out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotChange {
    /// A card is in slot 0.
    pub present: bool,
    /// That changed since the last packet.
    pub changed: bool,
}

/// Reads a packet of the interrupt pipe; `None` for one that is not about
/// the slots.
#[must_use]
pub fn slot_change(packet: &[u8]) -> Option<SlotChange> {
    match packet {
        [NOTIFY_SLOT_CHANGE, slots, ..] => {
            Some(SlotChange { present: slots & 1 != 0, changed: slots & 2 != 0 })
        }
        _ => None,
    }
}

/// One answer of the reader's.
struct Reply {
    // bStatus and bError.
    status: u8,
    error: u8,
    // bChainParameter, or the protocol number of Parameters.
    extra: u8,
    data: Zeroizing<Vec<u8>>,
}

impl Reply {
    fn card_is_absent(&self) -> bool {
        self.status & 3 == 2
    }

    /// The reply of a command that succeeded.
    fn ok(self) -> Result<Reply, Error> {
        match self.status >> 6 {
            0 => Ok(self),
            _ if self.card_is_absent() => Err(Error::NoCard),
            _ => Err(Error::Reader(self.error)),
        }
    }
}

/// The protocol spoken with a powered card.
#[derive(Debug)]
enum Protocol {
    /// The reader takes whole commands and sees to the protocol.
    Apdu,
    T0,
    T1(T1),
}

#[derive(Debug)]
struct Powered {
    protocol: Protocol,
    extended: bool,
}

/// A card reader, and the card it has powered.
#[derive(Debug)]
pub struct Reader<P: Pipe> {
    pipe: P,
    descriptor: Descriptor,
    sequence: u8,
    card: Option<Powered>,
}

impl<P: Pipe> Reader<P> {
    /// The reader behind `pipe`, whose class descriptor is `descriptor`.
    ///
    /// # Errors
    ///
    /// What [`Descriptor::parse`] says of it.
    pub fn new(pipe: P, descriptor: &[u8]) -> Result<Reader<P>, Error> {
        let descriptor = Descriptor::parse(descriptor)?;
        Ok(Reader { pipe, descriptor, sequence: 0, card: None })
    }

    /// What the reader says of itself.
    #[must_use]
    pub fn descriptor(&self) -> &Descriptor {
        &self.descriptor
    }

    /// The way to the reader, to poll it and take its events.
    pub fn pipe_mut(&mut self) -> &mut P {
        &mut self.pipe
    }

    /// Whether a card is in the slot.
    ///
    /// # Errors
    ///
    /// Why the reader did not say.
    pub fn is_present(&mut self) -> Result<bool, Error> {
        let reply = self.command(GET_SLOT_STATUS, [0; 3], &[], SLOT_STATUS)?;
        if reply.status & 3 != 0 {
            // It is gone, or it has no power and may be another card.
            self.card = None;
        }
        Ok(!reply.card_is_absent())
    }

    /// Whether the card that [`Reader::power_on`] started still is, as far as
    /// the reader's answers said until here. If not, nothing more is sent to
    /// whatever card is in the slot.
    #[must_use]
    pub fn is_powered(&self) -> bool {
        self.card.is_some()
    }

    /// Powers the card, which starts it afresh, and agrees with it how to
    /// talk.
    ///
    /// # Errors
    ///
    /// [`Error::NoCard`], and why the card or reader cannot be used.
    pub fn power_on(&mut self) -> Result<Atr, Error> {
        self.card = None;
        let atr = Atr::parse(&self.answer_to_reset()?)?;
        let protocol = match self.descriptor.level {
            Level::Tpdu => self.choose_protocol(&atr)?,
            Level::ShortApdu | Level::ExtendedApdu => Protocol::Apdu,
        };
        let extended = atr.extended_length()
            && match protocol {
                Protocol::Apdu => self.descriptor.level == Level::ExtendedApdu,
                Protocol::T0 => false,
                Protocol::T1(_) => true,
            };
        self.card = Some(Powered { protocol, extended });
        Ok(atr)
    }

    /// Takes the card's power away, which forgets that its PIN was given.
    ///
    /// # Errors
    ///
    /// Why the reader did not.
    pub fn power_off(&mut self) -> Result<(), Error> {
        self.card = None;
        let reply = self.command(POWER_OFF, [0; 3], &[], SLOT_STATUS)?;
        if reply.card_is_absent() { Ok(()) } else { reply.ok().map(drop) }
    }

    fn answer_to_reset(&mut self) -> Result<Zeroizing<Vec<u8>>, Error> {
        let mut refusal = Error::NoCard;
        for select in self.descriptor.power() {
            let reply = self.command(POWER_ON, [select, 0, 0], &[], DATA_BLOCK)?;
            match reply.ok() {
                Ok(reply) => return Ok(reply.data),
                Err(Error::NoCard) => return Err(Error::NoCard),
                Err(error) => refusal = error,
            }
            // A card is off before it gets another voltage.
            self.power_off()?;
        }
        Err(refusal)
    }

    /// Settles T=0 or T=1 with a reader that carries blocks.
    fn choose_protocol(&mut self, atr: &Atr) -> Result<Protocol, Error> {
        let features = self.descriptor.features;
        let number = if features & AUTOMATIC_PARAMETERS != 0 {
            let reply = self.command(GET_PARAMETERS, [0; 3], &[], PARAMETERS)?;
            reply.ok()?.extra
        } else {
            self.set_parameters(atr)?
        };
        match number {
            0 => Ok(Protocol::T0),
            1 => {
                let room = self.descriptor.message_max - HEADER;
                let announce = features & AUTOMATIC_IFSD == 0;
                Ok(Protocol::T1(T1::new(atr, room, announce)))
            }
            _ => Err(Error::Unsupported("the card's protocol")),
        }
    }

    fn set_parameters(&mut self, atr: &Atr) -> Result<u8, Error> {
        let negotiates = self.descriptor.features & AUTOMATIC_NEGOTIATION != 0;
        let reader_has = |t: u8| self.descriptor.protocols & (1 << t) != 0;
        let number = match atr.ta2 {
            Some(ta2) => ta2 & 0x0f,
            // Without a PPS exchange only the first protocol offered holds.
            None if negotiates && atr.offers(1) && reader_has(1) => 1,
            None => atr.first,
        };
        if number > 1 || !reader_has(number) {
            return Err(Error::Unsupported("the card's protocol with this reader"));
        }
        // TA1's speed holds in specific mode unless TA2's bit 5 says that it
        // is implicit, and otherwise only after a PPS exchange.
        let faster = atr.ta2.map_or(negotiates, |ta2| ta2 & 0x10 == 0);
        let speed = if faster { atr.ta1 } else { 0x11 };
        let convention = if atr.inverse { 2 } else { 0 };
        let data = if number == 0 {
            vec![speed, convention, atr.guard, atr.wi, 0]
        } else {
            let check = 0x10 | convention | u8::from(atr.crc);
            vec![speed, check, atr.guard, atr.bwi << 4 | atr.cwi, 0, atr.ifsc.min(IFS_MAX), 0]
        };
        let reply = self.command(SET_PARAMETERS, [number, 0, 0], &data, PARAMETERS)?;
        reply.ok()?;
        Ok(number)
    }

    /// Sends a message of type `kind` and waits for its answer of type
    /// `wanted`, through the time extensions the reader asks for.
    fn command(
        &mut self,
        kind: u8,
        specific: [u8; 3],
        data: &[u8],
        wanted: u8,
    ) -> Result<Reply, Error> {
        let result = self.round_trip(kind, specific, data, wanted);
        // After these the card may be another one, or in the middle of a
        // command.
        if matches!(result, Err(Error::Timeout | Error::Unplugged | Error::Io(_))) {
            self.card = None;
        }
        result
    }

    fn round_trip(
        &mut self,
        kind: u8,
        specific: [u8; 3],
        data: &[u8],
        wanted: u8,
    ) -> Result<Reply, Error> {
        if data.len() > self.descriptor.message_max - HEADER {
            return Err(Error::Unsupported("a command this long with this reader"));
        }
        let sequence = self.sequence;
        self.sequence = sequence.wrapping_add(1);
        let mut message = Zeroizing::new(Vec::with_capacity(HEADER + data.len()));
        message.push(kind);
        // It fits: a message holds no more than MESSAGE_MAX.
        message.extend_from_slice(&(data.len() as u32).to_le_bytes());
        message.extend_from_slice(&[0, sequence]);
        message.extend_from_slice(&specific);
        message.extend_from_slice(data);
        // No empty packet follows a message of full packets: readers go by
        // dwLength, and libccid sends none.
        self.pipe.write(&message)?;
        let until = Instant::now() + COMMAND_MAX;
        let (mut stale, mut extensions) = (0, 0);
        loop {
            if Instant::now() >= until || extensions > EXTENSIONS_MAX {
                return Err(Error::Timeout);
            }
            let message = self.message(until)?;
            let [got, _, _, _, _, slot, number, status, error, extra] =
                *message.first_chunk::<HEADER>().ok_or(Error::Protocol("a short answer"))?;
            if number != sequence {
                // The late answer to a command that was given up.
                stale += 1;
                if stale > STALE_MAX {
                    return Err(Error::Protocol("answers to other commands"));
                }
                continue;
            }
            if slot != 0 {
                return Err(Error::Protocol("an answer for another slot"));
            }
            if status >> 6 == 2 {
                extensions += 1;
                continue;
            }
            // A command the reader does not know may be refused by another
            // kind of answer.
            if got != wanted && status >> 6 == 0 {
                return Err(Error::Protocol("an answer of the wrong kind"));
            }
            let data = Zeroizing::new(message[HEADER..].to_vec());
            return Ok(Reply { status, error, extra, data });
        }
    }

    /// Reads one whole message, which dwLength ends.
    fn message(&mut self, until: Instant) -> Result<Zeroizing<Vec<u8>>, Error> {
        let room = self.descriptor.message_max.next_multiple_of(PACKET) + PACKET;
        let mut buffer = Zeroizing::new(vec![0; room]);
        let (mut got, mut empty) = (0, 0);
        loop {
            if got >= HEADER {
                let length = u32::from_le_bytes([buffer[1], buffer[2], buffer[3], buffer[4]]);
                let length = usize::try_from(length).unwrap_or(usize::MAX);
                if length > self.descriptor.message_max - HEADER || got > HEADER + length {
                    return Err(Error::Protocol("an answer of the wrong length"));
                }
                if got == HEADER + length {
                    buffer.truncate(got);
                    return Ok(buffer);
                }
            }
            if Instant::now() >= until {
                return Err(Error::Timeout);
            }
            let count = self.pipe.read(&mut buffer[got..], until)?.min(room - got);
            if count == 0 {
                // The empty packet that ended a message of full ones.
                empty += 1;
                if empty > STALE_MAX {
                    return Err(Error::Protocol("empty answers"));
                }
            }
            got += count;
        }
    }

    fn transfer(&mut self, waiting: u8, chain: u16, data: &[u8]) -> Result<Reply, Error> {
        let [low, high] = chain.to_le_bytes();
        let reply = self.command(XFR_BLOCK, [waiting, low, high], data, DATA_BLOCK)?;
        match reply.status & 3 {
            0 => reply.ok(),
            // In the slot without power: it went out and came back.
            1 => Err(Error::Removed),
            _ => Err(Error::NoCard),
        }
    }

    /// One command to a reader that takes short commands.
    fn short_apdu(&mut self, command: &[u8]) -> Result<Block, Error> {
        let reply = self.transfer(0, 0, command)?;
        if reply.extra != 0 {
            return Err(Error::Protocol("an answer in parts from a reader of short commands"));
        }
        Ok(reply.data)
    }

    /// One command to a reader that takes extended commands, each way in as
    /// many messages as it needs (wLevelParameter and bChainParameter).
    fn extended_apdu(&mut self, command: &[u8]) -> Result<Block, Error> {
        let room = self.descriptor.message_max - HEADER;
        let mut parts = command.chunks(room).peekable();
        let mut first = true;
        let mut reply = loop {
            let part = parts.next().unwrap_or_default();
            let last = parts.peek().is_none();
            // 0 whole, 1 begins, 3 goes on, 2 ends.
            let chain = match (first, last) {
                (true, true) => 0,
                (true, false) => 1,
                (false, false) => 3,
                (false, true) => 2,
            };
            let reply = self.transfer(0, chain, part)?;
            if last {
                break reply;
            }
            if reply.extra != 0x10 {
                return Err(Error::Protocol("the reader did not ask for the rest of a command"));
            }
            first = false;
        };
        let mut answer = Zeroizing::new(Vec::new());
        let mut begun = false;
        loop {
            let more = match reply.extra {
                0 if !begun => false,
                1 if !begun => true,
                2 if begun => false,
                3 if begun => true,
                _ => return Err(Error::Protocol("the parts of an answer out of order")),
            };
            // A part with nothing in it would let the answer go on for good.
            if answer.len() + reply.data.len() > ANSWER_MAX + 2 || (more && reply.data.is_empty()) {
                return Err(Error::Protocol("an answer that does not end"));
            }
            answer.extend_from_slice(&reply.data);
            if !more {
                return Ok(answer);
            }
            begun = true;
            reply = self.transfer(0, 0x10, &[])?;
        }
    }

    /// Carries one encoded command to the powered card.
    fn exchange(&mut self, card: &mut Powered, command: &[u8]) -> Result<Block, Error> {
        match &mut card.protocol {
            Protocol::Apdu if self.descriptor.level == Level::ShortApdu => self.short_apdu(command),
            Protocol::Apdu => self.extended_apdu(command),
            Protocol::T0 => Ok(self.transfer(0, 0, &t0::tpdu(command)?)?.data),
            Protocol::T1(link) => link.exchange(command, |block: &[u8], waiting| {
                Ok(self.transfer(waiting, 0, block)?.data)
            }),
        }
    }
}

impl<P: Pipe> Card for Reader<P> {
    /// # Errors
    ///
    /// [`Error::Removed`] unless [`Reader::power_on`] has started the card
    /// that is in the slot. A failed exchange ends that, so that no PIN goes
    /// to a card in an unknown state or to another card.
    fn transmit(&mut self, apdu: &Apdu) -> Result<Response, Error> {
        let mut card = self.card.take().ok_or(Error::Removed)?;
        let extended = card.extended;
        let response =
            crate::apdu::transmit(apdu, extended, |command| self.exchange(&mut card, command))?;
        self.card = Some(card);
        Ok(response)
    }
}

#[cfg(test)]
mod tests;
