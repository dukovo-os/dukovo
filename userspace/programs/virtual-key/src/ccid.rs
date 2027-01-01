// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The smart card reader (CCID 1.1): one slot, whose card is always in it.
//! Messages come on the bulk pipes; that the card is there is said on the
//! interrupt pipe.

use std::collections::VecDeque;

use crate::Level;
use crate::apdu::{Card, is_extended, is_slow};
use crate::t1::T1;

/// The header of every message: type, length, slot, sequence, three bytes.
const HEADER: usize = 10;
/// The longest message: a header and a short APDU. It is the least that a
/// reader of extended APDUs may have too, and this one has it, so that a
/// certificate already goes in parts.
pub const MESSAGE_MAX: usize = HEADER + 261;
/// The longest extended APDU: a header, 3 bytes of Lc, the data and 2 of Le.
const APDU_MAX: usize = 4 + 3 + 65_535 + 2;

const POWER_ON: u8 = 0x62;
const POWER_OFF: u8 = 0x63;
const SLOT_STATUS: u8 = 0x65;
const TRANSFER: u8 = 0x6f;
const GET_PARAMETERS: u8 = 0x6c;
const RESET_PARAMETERS: u8 = 0x6d;
const SET_PARAMETERS: u8 = 0x61;
const ABORT: u8 = 0x72;

const DATA_BLOCK: u8 = 0x80;
const STATUS: u8 = 0x81;
const PARAMETERS: u8 = 0x82;

/// bStatus: the card's state in the low bits, the command's in the high.
const ACTIVE: u8 = 0;
const INACTIVE: u8 = 1;
const ABSENT: u8 = 2;
const FAILED: u8 = 0x40;
const TIME_EXTENSION: u8 = 0x80;

/// bError: 0 is a command the reader lacks, a small number the place of the
/// field that is wrong.
const NOT_SUPPORTED: u8 = 0;
const BAD_LENGTH: u8 = 1;
const BAD_SLOT: u8 = 5;
const BAD_POWER: u8 = 7;
const BAD_PROTOCOL: u8 = 7;
const BAD_LEVEL: u8 = 8;
const CARD_MUTE: u8 = 0xfe;

/// Fi/Di, checksum, guard time, waiting time and clock stop; T=1 adds the
/// card's field size and the node address.
const T0_PARAMETERS: &[u8] = &[0x11, 0x00, 0x00, 0x0a, 0x00];
const T1_PARAMETERS: &[u8] = &[0x11, 0x10, 0x00, 0x45, 0x00, 0xfe, 0x00];

/// The message an answer answers: its slot and sequence number.
#[derive(Clone, Copy)]
struct Asked {
    slot: u8,
    sequence: u8,
}

pub struct Reader {
    level: Level,
    powered: bool,
    card: Card,
    t1: T1,
    parameters: Vec<u8>,
    /// An APDU that comes in parts.
    command: Option<Vec<u8>>,
    /// What is left of a response that goes in parts.
    response: Vec<u8>,
    outgoing: VecDeque<Vec<u8>>,
    /// Whether the host is still to be told of the card.
    news: bool,
}

impl Reader {
    pub fn new(level: Level, pin: &str) -> Reader {
        Reader {
            level,
            powered: false,
            card: Card::new(pin),
            t1: T1::default(),
            parameters: default_parameters(level),
            command: None,
            response: Vec::new(),
            outgoing: VecDeque::new(),
            news: true,
        }
    }

    pub fn add_signature_key(&mut self) {
        self.card.add_signature_key();
    }

    pub fn power_lost(&mut self) {
        self.power_off();
        self.parameters = default_parameters(self.level);
        self.outgoing.clear();
        self.news = true;
    }

    fn power_off(&mut self) {
        self.powered = false;
        self.card.reset();
        self.t1 = T1::default();
        self.command = None;
        self.response.clear();
    }

    pub fn next(&mut self) -> Option<Vec<u8>> {
        self.outgoing.pop_front()
    }

    /// RDR_to_PC_NotifySlotChange: slot 0 has a card, which is new.
    pub fn event(&mut self) -> Option<Vec<u8>> {
        core::mem::take(&mut self.news).then(|| vec![0x50, 0x03])
    }

    /// Takes one message. One shorter than a header has nothing an answer
    /// could name, and is dropped.
    pub fn message(&mut self, message: &[u8]) {
        let Some((header, data)) = message.split_first_chunk::<HEADER>() else { return };
        let [kind, l0, l1, l2, l3, slot, sequence, first, second, third] = *header;
        let asked = Asked { slot, sequence };
        let answer = match kind {
            POWER_ON | TRANSFER => DATA_BLOCK,
            GET_PARAMETERS | RESET_PARAMETERS | SET_PARAMETERS => PARAMETERS,
            _ => STATUS,
        };
        if slot != 0 {
            return self.fail(asked, answer, ABSENT, BAD_SLOT);
        }
        let length = u32::from_le_bytes([l0, l1, l2, l3]);
        if usize::try_from(length) != Ok(data.len()) || message.len() > MESSAGE_MAX {
            return self.fail(asked, answer, self.state(), BAD_LENGTH);
        }
        match kind {
            POWER_ON if first <= 3 => {
                self.power_off();
                self.powered = true;
                let atr = atr(self.level);
                self.reply(asked, DATA_BLOCK, ACTIVE, 0, 0, &atr);
            }
            POWER_ON => self.fail(asked, answer, self.state(), BAD_POWER),
            POWER_OFF => {
                self.power_off();
                self.reply(asked, STATUS, INACTIVE, 0, 0, &[]);
            }
            SLOT_STATUS => self.reply(asked, STATUS, self.state(), 0, 0, &[]),
            ABORT => {
                self.command = None;
                self.response.clear();
                self.reply(asked, STATUS, self.state(), 0, 0, &[]);
            }
            TRANSFER => self.transfer(asked, u16::from_le_bytes([second, third]), data),
            GET_PARAMETERS => self.report_parameters(asked),
            RESET_PARAMETERS => {
                self.parameters = default_parameters(self.level);
                self.report_parameters(asked);
            }
            SET_PARAMETERS => self.set_parameters(asked, first, data),
            _ => self.fail(asked, answer, self.state(), NOT_SUPPORTED),
        }
    }

    fn state(&self) -> u8 {
        if self.powered { ACTIVE } else { INACTIVE }
    }

    /// PC_to_RDR_XfrBlock.
    fn transfer(&mut self, asked: Asked, level: u16, data: &[u8]) {
        if !self.powered {
            return self.fail(asked, DATA_BLOCK, INACTIVE, CARD_MUTE);
        }
        // Only a reader of extended APDUs takes one in parts.
        if level != 0 && self.level != Level::ExtendedApdu {
            return self.fail(asked, DATA_BLOCK, ACTIVE, BAD_LEVEL);
        }
        match self.level {
            Level::ShortApdu if is_extended(data) => {
                self.fail(asked, DATA_BLOCK, ACTIVE, BAD_LENGTH);
            }
            Level::ShortApdu => self.exchange(asked, data),
            Level::ExtendedApdu => self.part(asked, level, data),
            Level::TpduT0 => {
                let response = self.card.process(data, true);
                self.respond(asked, response);
            }
            Level::TpduT1 => {
                let block = self.t1.block(data, &mut self.card);
                self.reply(asked, DATA_BLOCK, ACTIVE, 0, 0, &block);
            }
        }
    }

    /// A part of an extended APDU, or the asking for the next part of its
    /// response: `level` is wLevelParameter.
    fn part(&mut self, asked: Asked, level: u16, data: &[u8]) {
        match (level, &mut self.command) {
            // The whole APDU, or its first part.
            (0, None) => self.exchange(asked, data),
            (1, None) => {
                self.command = Some(data.to_vec());
                self.reply(asked, DATA_BLOCK, ACTIVE, 0, 0x10, &[]);
            }
            // The last part, or one with more to come.
            (2 | 3, Some(command)) if command.len() + data.len() <= APDU_MAX => {
                command.extend(data);
                if level == 3 {
                    return self.reply(asked, DATA_BLOCK, ACTIVE, 0, 0x10, &[]);
                }
                let command = self.command.take().unwrap_or_default();
                self.exchange(asked, &command);
            }
            (0x10, None) if data.is_empty() && !self.response.is_empty() => {
                self.next_part(asked, false);
            }
            _ => {
                self.command = None;
                self.fail(asked, DATA_BLOCK, ACTIVE, BAD_LEVEL);
            }
        }
    }

    fn exchange(&mut self, asked: Asked, apdu: &[u8]) {
        if is_slow(apdu) {
            // One more of the card's waiting times.
            self.reply(asked, DATA_BLOCK, TIME_EXTENSION, 1, 0, &[]);
        }
        let response = self.card.process(apdu, false);
        self.respond(asked, response);
    }

    /// Sends a response, in parts if it is longer than a message holds.
    fn respond(&mut self, asked: Asked, response: Vec<u8>) {
        self.response = response;
        self.next_part(asked, true);
    }

    fn next_part(&mut self, asked: Asked, first: bool) {
        let length = self.response.len().min(MESSAGE_MAX - HEADER);
        let part: Vec<u8> = self.response.drain(..length).collect();
        // bChainParameter: whole, begins, ends, or goes on.
        let chain = match (first, self.response.is_empty()) {
            (true, true) => 0,
            (true, false) => 1,
            (false, true) => 2,
            (false, false) => 3,
        };
        self.reply(asked, DATA_BLOCK, ACTIVE, 0, chain, &part);
    }

    fn report_parameters(&mut self, asked: Asked) {
        let protocol = u8::from(self.level != Level::TpduT0);
        let parameters = self.parameters.clone();
        self.reply(asked, PARAMETERS, self.state(), 0, protocol, &parameters);
    }

    fn set_parameters(&mut self, asked: Asked, protocol: u8, data: &[u8]) {
        if protocol != u8::from(self.level != Level::TpduT0) {
            return self.fail(asked, PARAMETERS, self.state(), BAD_PROTOCOL);
        }
        if data.len() != default_parameters(self.level).len() {
            return self.fail(asked, PARAMETERS, self.state(), BAD_LENGTH);
        }
        self.parameters = data.to_vec();
        self.report_parameters(asked);
    }

    fn fail(&mut self, asked: Asked, kind: u8, state: u8, error: u8) {
        self.reply(asked, kind, state | FAILED, error, 0, &[]);
    }

    fn reply(&mut self, asked: Asked, kind: u8, status: u8, error: u8, last: u8, data: &[u8]) {
        let mut message = vec![kind];
        message.extend((data.len() as u32).to_le_bytes());
        message.extend([asked.slot, asked.sequence, status, error, last]);
        message.extend(data);
        self.outgoing.push_back(message);
    }
}

fn default_parameters(level: Level) -> Vec<u8> {
    match level {
        Level::TpduT0 => T0_PARAMETERS.to_vec(),
        _ => T1_PARAMETERS.to_vec(),
    }
}

/// The card's answer to reset (ISO 7816-3, 8). Its historical bytes say what
/// it takes: command chaining, and extended lengths where the reader can
/// carry them.
fn atr(level: Level) -> Vec<u8> {
    let extended = matches!(level, Level::ExtendedApdu | Level::TpduT1);
    let capabilities = if extended { 0xc0 } else { 0x80 };
    let historical = [0x80, 0x73, 0xc0, 0x21, capabilities, b'D', b'K', b'V'];
    let count = historical.len() as u8;
    if level == Level::TpduT0 {
        // No TD1: T=0 alone, and then no check byte.
        return [&[0x3b, count][..], &historical].concat();
    }
    // TD1 and TD2 say T=1; TA3 is the card's field size of 254, TB3 its
    // waiting times.
    let mut atr = vec![0x3b, 0x80 | count, 0x81, 0x31, 0xfe, 0x45];
    atr.extend(historical);
    let check = atr[1..].iter().fold(0, |check, byte| check ^ byte);
    atr.push(check);
    atr
}
