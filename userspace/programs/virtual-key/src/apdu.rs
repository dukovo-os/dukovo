// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Command and response APDUs (ISO 7816-4): the four cases in both lengths,
//! command chaining, and GET RESPONSE for what does not fit. Over T=0 a
//! command carries data one way only, so a response to data is fetched.

use zeroize::Zeroizing;

use crate::piv::Piv;

/// The most data a chain of commands gathers.
const CHAIN_MAX: usize = 3072;

const GET_RESPONSE: u8 = 0xc0;
const GENERAL_AUTHENTICATE: u8 = 0x87;

/// Status words.
pub mod sw {
    pub const OK: u16 = 0x9000;
    pub const WRONG_LENGTH: u16 = 0x6700;
    pub const NOT_SATISFIED: u16 = 0x6982;
    pub const BLOCKED: u16 = 0x6983;
    pub const NOT_NOW: u16 = 0x6985;
    pub const CHAIN_BROKEN: u16 = 0x6883;
    pub const WRONG_DATA: u16 = 0x6a80;
    pub const NOT_FOUND: u16 = 0x6a82;
    pub const NO_SPACE: u16 = 0x6a84;
    pub const WRONG_PARAMETERS: u16 = 0x6a86;
    pub const NO_REFERENCE: u16 = 0x6a88;
    pub const NO_INSTRUCTION: u16 = 0x6d00;
    pub const NO_CLASS: u16 = 0x6e00;
}

/// A command APDU.
struct Command<'a> {
    class: u8,
    instruction: u8,
    p1: u8,
    p2: u8,
    data: &'a [u8],
    /// The most data the response may have, when the command says.
    le: Option<usize>,
}

/// Whether an APDU writes its lengths in the extended form.
pub fn is_extended(apdu: &[u8]) -> bool {
    apdu.len() > 5 && apdu[4] == 0
}

/// Whether the card takes long enough over a command to ask for more time.
pub fn is_slow(apdu: &[u8]) -> bool {
    apdu.get(1) == Some(&GENERAL_AUTHENTICATE)
}

/// Le: 0 stands for the most the form can ask.
fn le(bytes: &[u8]) -> usize {
    let value = bytes.iter().fold(0, |value, &byte| value << 8 | usize::from(byte));
    if value == 0 { 1 << (8 * bytes.len()) } else { value }
}

fn parse(apdu: &[u8]) -> Option<Command<'_>> {
    let (&[class, instruction, p1, p2], body) = apdu.split_first_chunk()?;
    let (data, le) = match body {
        [] => (&[][..], None),
        [short] => (&[][..], Some(le(&[*short]))),
        [0, high, low] => (&[][..], Some(le(&[*high, *low]))),
        [0, high, low, rest @ ..] => {
            let length = usize::from(u16::from_be_bytes([*high, *low]));
            let (data, tail) = rest.split_at_checked(length)?;
            match tail {
                [] if length > 0 => (data, None),
                [high, low] if length > 0 => (data, Some(le(&[*high, *low]))),
                _ => return None,
            }
        }
        [length, rest @ ..] => {
            let (data, tail) = rest.split_at_checked(usize::from(*length))?;
            match tail {
                [] if *length > 0 => (data, None),
                [short] if *length > 0 => (data, Some(le(&[*short]))),
                _ => return None,
            }
        }
    };
    Some(Command { class, instruction, p1, p2, data, le })
}

/// The card: its one application, and what is under way between commands.
pub struct Card {
    piv: Piv,
    /// The head and data of a chain of commands so far.
    chain: Option<([u8; 3], Zeroizing<Vec<u8>>)>,
    /// What of a response is still to be fetched.
    pending: Vec<u8>,
}

impl Card {
    pub fn new(pin: &str) -> Card {
        Card { piv: Piv::new(pin), chain: None, pending: Vec::new() }
    }

    pub fn add_signature_key(&mut self) {
        self.piv.add_signature_key();
    }

    pub fn reset(&mut self) {
        self.piv.reset();
        self.chain = None;
        self.pending.clear();
    }

    /// The response to a command APDU, its status word last. `t0` says that
    /// it came as a T=0 TPDU, which has short lengths and no Le after data.
    pub fn process(&mut self, apdu: &[u8], t0: bool) -> Vec<u8> {
        let command = parse(apdu).filter(|command| {
            !t0 || (!is_extended(apdu) && (command.data.is_empty() || command.le.is_none()))
        });
        let Some(command) = command else { return status(sw::WRONG_LENGTH) };
        if command.class & !0x10 != 0 {
            return status(sw::NO_CLASS);
        }
        if command.instruction == GET_RESPONSE {
            return self.get_response(&command, t0);
        }
        self.pending.clear();
        let data = match self.chained(&command) {
            Ok(Some(data)) => data,
            Ok(None) => return status(sw::OK),
            Err(word) => return status(word),
        };
        let (response, word) = self.piv.command(command.instruction, command.p1, command.p2, &data);
        if response.is_empty() || word != sw::OK {
            return status(word);
        }
        self.pending = response;
        if !t0 {
            // Without an Le the card answers as if asked for all that the
            // form holds.
            let most = if is_extended(apdu) { 65_536 } else { 256 };
            return self.part(command.le.unwrap_or(most));
        }
        match command.le {
            // The response to data waits for GET RESPONSE.
            None => status(more(self.pending.len())),
            Some(le) if le > self.pending.len() => {
                let length = self.pending.len();
                self.pending.clear();
                status(0x6c00 | (length & 0xff) as u16)
            }
            Some(le) => self.part(le),
        }
    }

    /// The whole data of a command, or `None` while its chain goes on.
    fn chained(&mut self, command: &Command<'_>) -> Result<Option<Zeroizing<Vec<u8>>>, u16> {
        let head = [command.instruction, command.p1, command.p2];
        let mut data = match self.chain.take() {
            Some((begun, data)) if begun == head => data,
            Some(_) => return Err(sw::CHAIN_BROKEN),
            None => Zeroizing::default(),
        };
        if data.len() + command.data.len() > CHAIN_MAX && command.class & 0x10 != 0 {
            return Err(sw::NO_SPACE);
        }
        data.extend_from_slice(command.data);
        if command.class & 0x10 == 0 {
            return Ok(Some(data));
        }
        self.chain = Some((head, data));
        Ok(None)
    }

    fn get_response(&mut self, command: &Command<'_>, t0: bool) -> Vec<u8> {
        if command.p1 != 0 || command.p2 != 0 {
            return status(sw::WRONG_PARAMETERS);
        }
        let (Some(le), true) = (command.le, command.data.is_empty()) else {
            return status(sw::WRONG_LENGTH);
        };
        if self.pending.is_empty() {
            return status(sw::NOT_NOW);
        }
        if t0 && le > self.pending.len() {
            return status(0x6c00 | (self.pending.len() & 0xff) as u16);
        }
        self.part(le)
    }

    /// The next `most` bytes of the pending response, and how much is left.
    fn part(&mut self, most: usize) -> Vec<u8> {
        let length = self.pending.len().min(most);
        let mut response: Vec<u8> = self.pending.drain(..length).collect();
        let word = if self.pending.is_empty() { sw::OK } else { more(self.pending.len()) };
        response.extend(word.to_be_bytes());
        response
    }
}

/// 61xx: `left` bytes wait, 00 for 256 and more.
fn more(left: usize) -> u16 {
    0x6100 | u16::try_from(left).ok().filter(|&left| left < 256).unwrap_or(0)
}

fn status(word: u16) -> Vec<u8> {
    word.to_be_bytes().to_vec()
}
