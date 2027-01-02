// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A card reader and a card that answer what the input of the target
//! `smart-card` says.
//!
//! The input is a byte that picks the reader's kind, then answers one after
//! another: a byte of flags, a byte of length and so many bytes. The reader
//! gives each the type, slot and number of the message it answers, and a card
//! behind a reader of blocks gives each its frame, unless the flags say to
//! send the bytes as they are. The same answers then go to the PIV
//! application without a reader in between.

use std::io;
use std::time::Instant;

use smart_card::apdu::transmit;
use smart_card::atr::Atr;
use smart_card::ccid::{Descriptor, Pipe, Reader, slot_change};
use smart_card::piv::{Piv, Slot};
use smart_card::{Apdu, Card, Error, Response};
use zeroize::Zeroizing;

/// The flags: send the bytes as the whole message, or as the whole block.
const RAW_MESSAGE: u8 = 1;
const RAW_BLOCK: u8 = 2;
/// A time extension.
const WAIT: u8 = 4;
/// A refusal, whose error code is the first byte.
const REFUSE: u8 = 8;
/// An answer in parts.
const PART: u8 = 16;

struct Answers<'a>(&'a [u8]);

impl<'a> Answers<'a> {
    fn next(&mut self) -> Option<(u8, &'a [u8])> {
        let [flags, length, rest @ ..] = self.0 else { return None };
        let (bytes, rest) = rest.split_at(rest.len().min(usize::from(*length)));
        self.0 = rest;
        Some((*flags, bytes))
    }
}

struct Script<'a> {
    answers: Answers<'a>,
    blocks: bool,
    // The type and number of the last message, and whether it was a block.
    asked: (u8, u8, bool),
}

impl Pipe for Script<'_> {
    fn write(&mut self, message: &[u8]) -> io::Result<()> {
        self.asked = (message[0], message[6], message[0] == 0x6f);
        Ok(())
    }

    fn read(&mut self, into: &mut [u8], _: Instant) -> io::Result<usize> {
        let (flags, bytes) = self.answers.next().ok_or(io::ErrorKind::TimedOut)?;
        let (kind, sequence, transfer) = self.asked;
        let mut message = bytes.to_vec();
        if flags & RAW_MESSAGE == 0 {
            let mut data = bytes.to_vec();
            if self.blocks && transfer && flags & RAW_BLOCK == 0 {
                // NAD, PCB, LEN, the field and its LRC.
                let (pcb, field) = data.split_first().map_or((0, &[][..]), |(&p, f)| (p, f));
                let field = &field[..field.len().min(254)];
                data = [&[0, pcb, field.len() as u8][..], field].concat();
                let sum = data.iter().fold(0, |sum, byte| sum ^ byte);
                data.push(sum);
            }
            let reply = match kind {
                0x62 | 0x6f => 0x80,
                0x61 | 0x6c => 0x82,
                _ => 0x81,
            };
            let (status, error) = match flags {
                _ if flags & WAIT != 0 => (0x80, 1),
                _ if flags & REFUSE != 0 => (0x40, bytes.first().copied().unwrap_or(0)),
                _ => (0, 0),
            };
            let extra = if flags & PART != 0 { bytes.first().copied().unwrap_or(0) } else { 0 };
            message = vec![reply];
            message.extend_from_slice(&(data.len() as u32).to_le_bytes());
            message.extend_from_slice(&[0, sequence, status, error, extra]);
            message.extend_from_slice(&data);
        }
        let count = message.len().min(into.len());
        into[..count].copy_from_slice(&message[..count]);
        Ok(count)
    }
}

/// A card that answers with the input's bytes, status word and all.
struct Answering<'a>(Answers<'a>);

impl Card for Answering<'_> {
    fn transmit(&mut self, apdu: &Apdu) -> Result<Response, Error> {
        transmit(apdu, false, |_| {
            let (_, bytes) = self.0.next().ok_or(Error::Timeout)?;
            Ok(Zeroizing::new(bytes.to_vec()))
        })
    }
}

/// Everything keysd does with a card.
fn use_card(card: impl Card) {
    let Ok(mut piv) = Piv::open(card) else { return };
    let keys = piv.keys().unwrap_or_default();
    let _ = piv.tries();
    let _ = piv.verify(b"123456", false);
    let _ = piv.change_pin(b"123456", b"654321", false);
    for key in keys.iter().take(4) {
        let _ = piv.sign(key.slot, key.algorithm, &[1; 32]);
        let _ = piv.decrypt(key.slot, key.algorithm, &[4; 65]);
    }
    let _ = piv.key(Slot::CARD_AUTHENTICATION);
}

/// A class descriptor of a reader at the level `kind` picks.
fn descriptor(kind: u8) -> [u8; 54] {
    let mut bytes = [0; 54];
    (bytes[0], bytes[1], bytes[5], bytes[6]) = (54, 0x21, 7, 3);
    let level: u32 = [0x1_0000, 0x2_0000, 0x4_0000, 0x1_0000][usize::from(kind & 3)];
    // Automatic parameters, negotiation and IFSD, as the bits of `kind` say.
    let automatic = [(4, 0x2), (8, 0x40), (16, 0x400)]
        .iter()
        .filter(|(bit, _)| kind & bit != 0)
        .fold(0, |features, (_, feature)| features | feature);
    bytes[40..44].copy_from_slice(&(level | automatic).to_le_bytes());
    bytes[44..48].copy_from_slice(&271_u32.to_le_bytes());
    bytes
}

/// Runs one input.
pub fn run(data: &[u8]) {
    let _ = Atr::parse(data);
    let _ = Descriptor::parse(data);
    let _ = slot_change(data);
    let Some((&kind, rest)) = data.split_first() else { return };
    let script = Script { answers: Answers(rest), blocks: kind & 3 == 0, asked: (0, 0, false) };
    if let Ok(mut reader) = Reader::new(script, &descriptor(kind)) {
        let _ = reader.is_present();
        if reader.power_on().is_ok() {
            use_card(reader);
        }
    }
    use_card(Answering(Answers(rest)));
}

/// Inputs that reach signing, one for each kind of reader.
#[must_use]
pub fn seeds() -> Vec<(&'static str, Vec<u8>)> {
    let answer = |bytes: &mut Vec<u8>, flags: u8, data: &[u8]| {
        // Every answer here is short enough for the byte that says its length.
        bytes.extend_from_slice(&[flags, data.len() as u8]);
        bytes.extend_from_slice(data);
    };
    // A P-256 key that a YubiKey describes, in a slot without a certificate.
    let mut metadata = vec![0x01, 1, 0x11, 0x04, 67, 0x86, 65, 0x04];
    metadata.extend_from_slice(&[7; 64]);
    metadata.extend_from_slice(&[0x90, 0]);
    let mut card = vec![1];
    // Select, version, discovery and certificate of the first slot.
    for data in [&[0x90, 0][..], &[5, 7, 1, 0x90, 0], &[0x6a, 0x82], &[0x6a, 0x82]] {
        answer(&mut card, 0, data);
    }
    answer(&mut card, 0, &metadata);
    // The other 23 slots are empty.
    for _ in 0..23 {
        answer(&mut card, 0, &[0x6a, 0x82]);
        answer(&mut card, 0, &[0x6a, 0x88]);
    }
    for data in [&[0x63, 0xc3][..], &[0x63, 0xc3], &[0x90, 0], &[0x63, 0xc3], &[0x90, 0]] {
        answer(&mut card, 0, data);
    }
    answer(&mut card, 0, &[0x7c, 4, 0x82, 2, 0x30, 0, 0x90, 0]);

    // A short-APDU reader: slot status, the ATR, then the application.
    let mut reader = vec![1 | 4 | 8];
    answer(&mut reader, 0, &[]);
    answer(&mut reader, 0, b"\x3b\x80\x80\x01\x01");
    answer(&mut reader, WAIT, &[]);
    for data in [&[0x90, 0][..], &[0x6d, 0], &[0x6a, 0x82]] {
        answer(&mut reader, 0, data);
    }

    // A reader of blocks: the ATR, then the card's blocks with their PCB first.
    let mut blocks = vec![4 | 8 | 16];
    answer(&mut blocks, 0, &[]);
    answer(&mut blocks, 0, b"\x3b\x80\x80\x01\x01");
    // Its protocol, T=1, then the answers to the first three commands.
    answer(&mut blocks, PART, &[1]);
    answer(&mut blocks, 0, &[0x00, 0x90, 0]);
    answer(&mut blocks, 0, &[0x40, 0x6d, 0]);
    answer(&mut blocks, 0, &[0x00, 0x6a, 0x82]);
    vec![("card", card), ("reader", reader), ("blocks", blocks)]
}
