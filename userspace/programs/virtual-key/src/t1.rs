// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The card's side of T=1 (ISO 7816-3, 11): blocks of a node address, a
//! control byte, a length, that many bytes and a checksum, which is the XOR
//! of all before it.

use crate::apdu::{Card, is_slow};

/// The card's field size: the most a block to it holds.
const IFSC: usize = 254;
/// The longest APDU it gathers from chained blocks.
const APDU_MAX: usize = 4 + 3 + 65_535 + 2;

/// The errors an R-block reports.
const BAD_BLOCK: u8 = 1;
const BAD_ORDER: u8 = 2;

const RESYNCH: u8 = 0xc0;
const IFS: u8 = 0xc1;
const ABORT: u8 = 0xc2;
const WTX_REQUEST: u8 = 0xc3;
const WTX_RESPONSE: u8 = 0xe3;
const RESPONSE: u8 = 0x20;

pub struct T1 {
    /// The most the reader takes in a block, 32 until it says otherwise.
    ifsd: usize,
    /// The sequence bit the reader's next I-block has, and the card's.
    theirs: u8,
    ours: u8,
    command: Vec<u8>,
    response: Vec<u8>,
    /// Whether the card asked for more time and waits for the answer.
    extending: bool,
    /// The last I-block sent, to send again.
    last: Vec<u8>,
}

impl Default for T1 {
    fn default() -> T1 {
        T1 {
            ifsd: 32,
            theirs: 0,
            ours: 0,
            command: Vec::new(),
            response: Vec::new(),
            extending: false,
            last: Vec::new(),
        }
    }
}

/// A block with node address 0, which is the only one used.
fn block(control: u8, data: &[u8]) -> Vec<u8> {
    let mut block = vec![0, control, data.len() as u8];
    block.extend(data);
    let check = block.iter().fold(0, |check, byte| check ^ byte);
    block.push(check);
    block
}

impl T1 {
    /// The card's block in answer to the reader's.
    pub fn block(&mut self, received: &[u8], card: &mut Card) -> Vec<u8> {
        let [address, control, length, rest @ ..] = received else {
            return self.receive_ready(BAD_BLOCK);
        };
        let check = received.iter().fold(0, |check, byte| check ^ byte);
        if rest.len() != usize::from(*length) + 1 || rest.len() > IFSC + 1 || check != 0 {
            return self.receive_ready(BAD_BLOCK);
        }
        if *address != 0 {
            return self.receive_ready(BAD_ORDER);
        }
        let data = &rest[..rest.len() - 1];
        match control >> 6 {
            0 | 1 => self.information(*control, data, card),
            2 => self.acknowledged(*control, data),
            _ => self.supervisory(*control, data),
        }
    }

    /// An I-block: N(S) in bit 7, M, more to follow, in bit 6.
    fn information(&mut self, control: u8, data: &[u8], card: &mut Card) -> Vec<u8> {
        let busy = self.extending || !self.response.is_empty();
        let too_long = self.command.len() + data.len() > APDU_MAX;
        if busy || too_long || control & 0x1f != 0 || control >> 6 & 1 != self.theirs {
            return self.receive_ready(BAD_ORDER);
        }
        self.theirs ^= 1;
        self.command.extend(data);
        if control & 0x20 != 0 {
            return self.receive_ready(0);
        }
        let command = core::mem::take(&mut self.command);
        self.response = card.process(&command, false);
        if is_slow(&command) {
            self.extending = true;
            return block(WTX_REQUEST, &[1]);
        }
        self.next_information()
    }

    /// An R-block: N(R) names the I-block the reader wants now.
    fn acknowledged(&mut self, control: u8, data: &[u8]) -> Vec<u8> {
        if !data.is_empty() || control & 0x2c != 0 {
            return self.receive_ready(BAD_ORDER);
        }
        let wanted = control >> 4 & 1;
        if wanted == self.ours && !self.response.is_empty() {
            self.next_information()
        } else if wanted != self.ours && !self.last.is_empty() {
            self.last.clone()
        } else {
            self.receive_ready(BAD_ORDER)
        }
    }

    fn supervisory(&mut self, control: u8, data: &[u8]) -> Vec<u8> {
        match (control, data) {
            (RESYNCH, []) => {
                *self = T1 { ifsd: self.ifsd, ..T1::default() };
            }
            (IFS, &[size @ 1..=254]) => self.ifsd = usize::from(size),
            (ABORT, []) => {
                self.command.clear();
                self.response.clear();
                self.extending = false;
            }
            (WTX_RESPONSE, [1]) if self.extending => {
                self.extending = false;
                return self.next_information();
            }
            _ => return self.receive_ready(BAD_ORDER),
        }
        block(control | RESPONSE, data)
    }

    fn next_information(&mut self) -> Vec<u8> {
        let length = self.response.len().min(self.ifsd);
        let part: Vec<u8> = self.response.drain(..length).collect();
        let more = u8::from(!self.response.is_empty());
        self.last = block(self.ours << 6 | more << 5, &part);
        self.ours ^= 1;
        self.last.clone()
    }

    fn receive_ready(&self, error: u8) -> Vec<u8> {
        block(0x80 | self.theirs << 4 | error, &[])
    }
}
