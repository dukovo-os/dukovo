// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Commands to a card and its answers (ISO 7816-4): their short and extended
//! encodings, command chaining for a card or reader that takes no extended
//! length, and GET RESPONSE for an answer that comes in parts.

use std::fmt;

use zeroize::Zeroizing;

use crate::Error;

/// The most bytes of an answer that are taken: the most an extended length
/// can ask for.
pub const ANSWER_MAX: usize = 65536;

/// More GET RESPONSE rounds than an answer of [`ANSWER_MAX`] bytes needs at
/// 256 bytes a round, so that a card that gives a byte at a time ends too.
const ROUNDS_MAX: usize = 300;

/// The CLA bit of every command of a chain but the last.
const CHAINING: u8 = 0x10;

/// One command.
#[derive(Clone)]
pub struct Apdu {
    /// Class.
    pub cla: u8,
    /// Instruction.
    pub ins: u8,
    /// First parameter.
    pub p1: u8,
    /// Second parameter.
    pub p2: u8,
    // It may be a PIN or a secret to decrypt.
    data: Zeroizing<Vec<u8>>,
    // The most bytes expected back, 0 for none.
    expected: usize,
}

// The data of a command may be a PIN.
impl fmt::Debug for Apdu {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Apdu")
            .field("header", &format_args!("{:02x?}", [self.cla, self.ins, self.p1, self.p2]))
            .field("data_len", &self.data.len())
            .field("expected", &self.expected)
            .finish_non_exhaustive()
    }
}

impl Apdu {
    /// A command with no data that expects none back.
    #[must_use]
    pub fn new(cla: u8, ins: u8, p1: u8, p2: u8) -> Apdu {
        Apdu { cla, ins, p1, p2, data: Zeroizing::new(Vec::new()), expected: 0 }
    }

    /// The command with `data`.
    #[must_use]
    pub fn data(mut self, data: &[u8]) -> Apdu {
        self.data = Zeroizing::new(data.to_vec());
        self
    }

    /// The command expecting up to `count` bytes back, at most
    /// [`ANSWER_MAX`].
    #[must_use]
    pub fn expect(mut self, count: usize) -> Apdu {
        self.expected = count.min(ANSWER_MAX);
        self
    }

    /// The bytes on the wire: short where both lengths allow it, extended
    /// otherwise.
    ///
    /// # Errors
    ///
    /// [`Error::Input`] for more data than any length can say.
    pub fn encode(&self) -> Result<Zeroizing<Vec<u8>>, Error> {
        let length = self.data.len();
        if length > 0xffff {
            return Err(Error::Input("a command of more than 65535 bytes"));
        }
        let extended = length > 255 || self.expected > 256;
        let mut bytes = Zeroizing::new(Vec::with_capacity(length + 9));
        bytes.extend_from_slice(&[self.cla, self.ins, self.p1, self.p2]);
        if length > 0 {
            if extended {
                bytes.push(0);
                // It fits: checked above.
                bytes.extend_from_slice(&(length as u16).to_be_bytes());
            } else {
                bytes.push(length as u8);
            }
            bytes.extend_from_slice(&self.data);
        }
        if self.expected > 0 {
            // The largest length of each form is written as zero.
            if extended {
                if length == 0 {
                    bytes.push(0);
                }
                bytes.extend_from_slice(&((self.expected % ANSWER_MAX) as u16).to_be_bytes());
            } else {
                bytes.push((self.expected % 256) as u8);
            }
        }
        Ok(bytes)
    }
}

/// A card's answer.
pub struct Response {
    /// The bytes before the status word.
    pub data: Zeroizing<Vec<u8>>,
    /// The status word, SW1 then SW2.
    pub sw: u16,
}

// An answer may be a decrypted secret.
impl fmt::Debug for Response {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Response")
            .field("data_len", &self.data.len())
            .field("sw", &format_args!("{:04x}", self.sw))
            .finish()
    }
}

impl Response {
    fn parse(mut bytes: Zeroizing<Vec<u8>>) -> Result<Response, Error> {
        let Some(at) = bytes.len().checked_sub(2) else {
            return Err(Error::Protocol("an answer without a status word"));
        };
        let sw = u16::from_be_bytes([bytes[at], bytes[at + 1]]);
        bytes.truncate(at);
        Ok(Response { data: bytes, sw })
    }

    /// The data of a command that succeeded.
    ///
    /// # Errors
    ///
    /// What the status word says otherwise.
    pub fn ok(self) -> Result<Zeroizing<Vec<u8>>, Error> {
        match self.sw {
            0x9000 => Ok(self.data),
            0x6982 => Err(Error::PinNeeded),
            0x6983 => Err(Error::PinBlocked),
            0x6a82 => Err(Error::NotFound),
            sw => Err(Error::Card(sw)),
        }
    }
}

/// A card that takes commands.
pub trait Card {
    /// Sends `apdu` and gives the card's whole answer.
    ///
    /// # Errors
    ///
    /// Why no answer came. A status word that says the command failed is an
    /// answer.
    fn transmit(&mut self, apdu: &Apdu) -> Result<Response, Error>;
}

/// Sends `apdu` over `exchange`, which carries one encoded command to the
/// card and brings back its data and status word. `extended` says that the
/// card and the way to it take extended lengths; without it a long command
/// goes as a chain.
///
/// # Errors
///
/// What `exchange` fails with, and [`Error::Protocol`] for an answer that does
/// not end.
pub fn transmit(
    apdu: &Apdu,
    extended: bool,
    mut exchange: impl FnMut(&[u8]) -> Result<Zeroizing<Vec<u8>>, Error>,
) -> Result<Response, Error> {
    let mut send = |apdu: &Apdu| Response::parse(exchange(&apdu.encode()?)?);
    let mut last = apdu.clone();
    if !extended {
        last.expected = last.expected.min(256);
        if last.data.len() > 255 {
            let mut parts = apdu.data.chunks(255);
            let end = parts.next_back().unwrap_or_default();
            for part in parts {
                let link = Apdu::new(apdu.cla | CHAINING, apdu.ins, apdu.p1, apdu.p2).data(part);
                let response = send(&link)?;
                if response.sw != 0x9000 {
                    return Ok(response);
                }
            }
            last = Apdu { data: Zeroizing::new(end.to_vec()), ..last };
        }
    }
    let mut response = resend(&last, send(&last)?, &mut send)?;
    let mut rounds = 0;
    if response.sw >> 8 == 0x61 {
        // Room at once, so that a secret is not left behind by a buffer that
        // grows.
        response.data.reserve(1024);
    }
    // 61xx: xx more bytes wait, 00 for 256 or more.
    while response.sw >> 8 == 0x61 {
        rounds += 1;
        if rounds > ROUNDS_MAX {
            return Err(Error::Protocol("an answer that does not end"));
        }
        let more = Apdu::new(0, 0xc0, 0, 0).expect(short_length(response.sw));
        let part = resend(&more, send(&more)?, &mut send)?;
        if response.data.len() + part.data.len() > ANSWER_MAX {
            return Err(Error::Protocol("an answer that is too long"));
        }
        response.data.extend_from_slice(&part.data);
        response.sw = part.sw;
    }
    Ok(response)
}

fn short_length(sw: u16) -> usize {
    match sw & 0xff {
        0 => 256,
        count => usize::from(count),
    }
}

/// 6Cxx: a command that only reads asked for the wrong length, and goes once
/// more with the card's. One with data is never repeated: the card may have
/// acted on it.
fn resend(
    apdu: &Apdu,
    response: Response,
    send: &mut impl FnMut(&Apdu) -> Result<Response, Error>,
) -> Result<Response, Error> {
    if response.sw >> 8 != 0x6c || !apdu.data.is_empty() || apdu.expected == 0 {
        return Ok(response);
    }
    send(&apdu.clone().expect(short_length(response.sw)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sends `apdu` to a card that answers with `answers` in turn, and gives
    /// what it was sent.
    fn run(apdu: &Apdu, extended: bool, answers: &[&[u8]]) -> (Response, Vec<Vec<u8>>) {
        let mut sent = Vec::new();
        let mut answers = answers.iter();
        let response = transmit(apdu, extended, |command| {
            sent.push(command.to_vec());
            Ok(Zeroizing::new(answers.next().expect("no more commands").to_vec()))
        })
        .expect("an answer");
        (response, sent)
    }

    #[test]
    fn the_four_cases_encode_short_and_extended() {
        let apdu = Apdu::new(0, 1, 2, 3);
        assert_eq!(*apdu.encode().unwrap(), [0, 1, 2, 3]);
        assert_eq!(*apdu.clone().expect(256).encode().unwrap(), [0, 1, 2, 3, 0]);
        assert_eq!(*apdu.clone().data(&[9]).encode().unwrap(), [0, 1, 2, 3, 1, 9]);
        assert_eq!(*apdu.clone().data(&[9]).expect(5).encode().unwrap(), [0, 1, 2, 3, 1, 9, 5]);
        assert_eq!(*apdu.clone().expect(65536).encode().unwrap(), [0, 1, 2, 3, 0, 0, 0]);
        let long = apdu.data(&[7; 256]).expect(256).encode().unwrap();
        assert_eq!(long[..7], [0, 1, 2, 3, 0, 1, 0]);
        assert_eq!(long[263..], [1, 0]);
    }

    #[test]
    fn a_long_command_is_chained_where_no_extended_length_goes() {
        let apdu = Apdu::new(0, 0x87, 7, 0x9a).data(&[5; 300]).expect(65536);
        let (response, sent) = run(&apdu, false, &[&[0x90, 0], &[1, 0x90, 0]]);
        assert_eq!((response.sw, &response.data[..]), (0x9000, &[1][..]));
        assert_eq!(sent[0][..5], [0x10, 0x87, 7, 0x9a, 255]);
        assert_eq!(sent[0].len(), 260);
        assert_eq!(sent[1][..5], [0, 0x87, 7, 0x9a, 45]);
        assert_eq!(sent[1].len(), 5 + 45 + 1);
        assert_eq!(run(&apdu, true, &[&[0x90, 0]]).1.len(), 1);
    }

    #[test]
    fn a_chain_stops_at_the_first_refusal() {
        let apdu = Apdu::new(0, 0xdb, 0, 0).data(&[5; 600]);
        let (response, sent) = run(&apdu, false, &[&[0x69, 0x82]]);
        assert_eq!((response.sw, sent.len()), (0x6982, 1));
    }

    #[test]
    fn an_answer_in_parts_is_fetched_and_a_wrong_length_asked_again() {
        let apdu = Apdu::new(0, 0xcb, 0x3f, 0xff).expect(256);
        let answers: [&[u8]; 4] = [&[0x6c, 2], &[1, 2, 0x61, 0], &[0x6c, 1], &[3, 0x90, 0]];
        let (response, sent) = run(&apdu, false, &answers);
        assert_eq!(&response.data[..], [1, 2, 3]);
        assert_eq!(sent[1], [0, 0xcb, 0x3f, 0xff, 2]);
        assert_eq!(sent[2], [0, 0xc0, 0, 0, 0]);
        assert_eq!(sent[3], [0, 0xc0, 0, 0, 1]);
    }

    #[test]
    fn a_command_with_data_is_never_sent_twice() {
        let apdu = Apdu::new(0, 0x20, 0, 0x80).data(b"123456\xff\xff").expect(256);
        assert_eq!(run(&apdu, false, &[&[0x6c, 8]]).1.len(), 1);
        assert!(!format!("{apdu:?}").contains("31"));
    }

    #[test]
    fn an_endless_answer_ends() {
        let mut count = 0;
        let error = transmit(&Apdu::new(0, 1, 0, 0).expect(256), false, |_| {
            count += 1;
            Ok(Zeroizing::new(vec![0x61, 0]))
        });
        assert!(matches!(error, Err(Error::Protocol(_))));
        assert_eq!(count, ROUNDS_MAX + 1);
        let short = transmit(&Apdu::new(0, 1, 0, 0), false, |_| Ok(Zeroizing::new(vec![0x90])));
        assert!(matches!(short, Err(Error::Protocol(_))));
    }
}
