// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The block protocol T=1 (ISO 7816-3 section 11), for a reader that exchanges
//! TPDUs: each block goes to the reader whole, and the card's block comes
//! back.

use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use crate::{Error, apdu::ANSWER_MAX, atr::Atr};

/// The most bytes of a block's information field.
pub const IFS_MAX: u8 = 254;

/// The most failed exchanges in a row before the next step of recovery.
const RETRIES: u32 = 3;
/// The most time extensions a card gets for one command.
const EXTENSIONS_MAX: u32 = 120;
/// The most blocks of one command: an answer of the largest size in blocks of
/// 32 bytes, and room to recover.
const BLOCKS_MAX: u32 = 4096;
/// The most time one command takes.
const EXCHANGE_MAX: Duration = Duration::from_secs(60);

// The codes of S-blocks (bits 1 to 6).
const RESYNCH: u8 = 0x00;
const IFS: u8 = 0x01;
const ABORT: u8 = 0x02;
const WTX: u8 = 0x03;
const S_BLOCK: u8 = 0xc0;
const S_RESPONSE: u8 = 0x20;

// The error codes of R-blocks.
const EDC_ERROR: u8 = 1;
const OTHER_ERROR: u8 = 2;

/// A block, as it goes to a reader and comes from it.
pub type Block = Zeroizing<Vec<u8>>;

/// What a block that arrived says.
#[derive(Clone, Copy)]
enum Received<'a> {
    Information { sequence: u8, more: bool, field: &'a [u8] },
    Ready { expects: u8 },
    Supervisory { code: u8, response: bool, field: &'a [u8] },
}

impl Exchange<'_> {
    /// Whether the command is sent whole once the block on its way is there.
    fn is_all_sent(&self) -> bool {
        !self.sending || self.sent + self.in_flight == self.command.len()
    }
}

/// The state of T=1 with a powered card.
#[derive(Clone, Debug)]
pub struct T1 {
    crc: bool,
    // The largest field the card takes, and the largest the reader carries.
    ifsc: u8,
    ifsc_first: u8,
    field_max: u8,
    // The size this side asks the card to send, and whether it is to be told.
    ifsd: u8,
    announce: bool,
    // The sequence bit of the next I-block each side sends.
    ours: u8,
    theirs: u8,
}

/// Where the exchange of one command stands.
struct Exchange<'a> {
    command: &'a [u8],
    // How much of the command the card has acknowledged, and how much the
    // block on its way carries. That block is sent again unchanged, even
    // after the card asks for another size.
    sent: usize,
    in_flight: usize,
    sending: bool,
    answer: Block,
    // Failed exchanges in a row, and the time extensions given.
    errors: u32,
    extensions: u32,
}

/// What follows a block of the card's.
enum Next {
    /// A block to send, with the multiple of the waiting time it gets.
    Send(Block, u8),
    /// The whole answer is there.
    Done,
    /// The card gave the command up.
    Aborted,
}

/// The check bytes of a block (ISO 7816-3 section 11.4.4).
fn check(bytes: &[u8], crc: bool) -> Vec<u8> {
    if !crc {
        return vec![bytes.iter().fold(0, |sum, byte| sum ^ byte)];
    }
    // ISO/IEC 13239's CRC, low bit first, from all ones and not inverted.
    let sum = bytes.iter().fold(0xffff_u16, |mut sum, &byte| {
        sum ^= u16::from(byte);
        for _ in 0..8 {
            let carry = if sum & 1 == 0 { 0 } else { 0x8408 };
            sum = (sum >> 1) ^ carry;
        }
        sum
    });
    sum.to_be_bytes().to_vec()
}

fn block(pcb: u8, field: &[u8], crc: bool) -> Block {
    let mut block = Zeroizing::new(Vec::with_capacity(field.len() + 5));
    // No field here is longer than IFS_MAX.
    block.extend_from_slice(&[0, pcb, field.len() as u8]);
    block.extend_from_slice(field);
    let sum = check(&block, crc);
    block.extend_from_slice(&sum);
    block
}

/// Reads a block, or says with which R-block error code it is to be refused.
fn receive(bytes: &[u8], crc: bool) -> Result<Received<'_>, u8> {
    let trailer = if crc { 2 } else { 1 };
    let end = bytes.len().checked_sub(trailer).filter(|&end| end >= 3).ok_or(OTHER_ERROR)?;
    let (body, sum) = bytes.split_at(end);
    if check(body, crc) != sum {
        return Err(EDC_ERROR);
    }
    let [nad, pcb, length, field @ ..] = body else { return Err(OTHER_ERROR) };
    if *nad != 0 || usize::from(*length) != field.len() || *length > IFS_MAX {
        return Err(OTHER_ERROR);
    }
    let pcb = *pcb;
    if pcb & 0x80 == 0 {
        let more = pcb & 0x20 != 0;
        if pcb & 0x1f != 0 {
            return Err(OTHER_ERROR);
        }
        Ok(Received::Information { sequence: (pcb >> 6) & 1, more, field })
    } else if pcb & 0x40 == 0 {
        if pcb & 0x20 != 0 || !field.is_empty() {
            return Err(OTHER_ERROR);
        }
        Ok(Received::Ready { expects: (pcb >> 4) & 1 })
    } else {
        let code = pcb & 0x1f;
        let length = usize::from(code == IFS || code == WTX);
        if code > WTX || field.len() != length {
            return Err(OTHER_ERROR);
        }
        Ok(Received::Supervisory { code, response: pcb & S_RESPONSE != 0, field })
    }
}

impl T1 {
    /// The state after `atr`, for a reader that carries blocks of up to
    /// `room` bytes. With `announce`, the card is told before the first
    /// command how large its blocks may be.
    #[must_use]
    pub fn new(atr: &Atr, room: usize, announce: bool) -> T1 {
        // Five bytes of a block are its frame.
        let field_max = u8::try_from(room.saturating_sub(5)).unwrap_or(IFS_MAX).clamp(1, IFS_MAX);
        T1 {
            crc: atr.crc,
            ifsc: atr.ifsc.clamp(1, IFS_MAX),
            ifsc_first: atr.ifsc.clamp(1, IFS_MAX),
            field_max,
            ifsd: field_max,
            announce,
            ours: 0,
            theirs: 0,
        }
    }

    /// Sends `command` and gives the card's answer. `blocks` carries one block
    /// to the card and brings back the card's; its second argument multiplies
    /// the block waiting time, 0 for not at all.
    ///
    /// # Errors
    ///
    /// What `blocks` fails with, and [`Error::Protocol`] once the card cannot
    /// be brought to make sense. The command is then not sent again: the card
    /// may have acted on it, and a PIN sent twice costs two tries.
    pub fn exchange(
        &mut self,
        command: &[u8],
        mut blocks: impl FnMut(&[u8], u8) -> Result<Block, Error>,
    ) -> Result<Block, Error> {
        if self.announce {
            self.tell_size(&mut blocks)?;
        }
        let deadline = Instant::now() + EXCHANGE_MAX;
        let mut state = Exchange {
            command,
            sent: 0,
            in_flight: 0,
            sending: true,
            // Room for an RSA key's result, so that a secret is not left
            // behind by a buffer that grows.
            answer: Zeroizing::new(Vec::with_capacity(1024)),
            errors: 0,
            extensions: 0,
        };
        let mut out = self.next_information(&mut state);
        let mut multiplier = 0;
        for _ in 0..BLOCKS_MAX {
            if Instant::now() >= deadline {
                return Err(Error::Timeout);
            }
            let arrived = match blocks(&out, std::mem::take(&mut multiplier)) {
                Ok(bytes) => Ok(bytes),
                // The card said nothing, or not so that the reader could
                // tell what.
                Err(Error::Reader(0xfd | 0xfe)) => Err(OTHER_ERROR),
                Err(error) => return Err(error),
            };
            let received = arrived.as_ref().map_err(|&code| code);
            match self.answer_to(&mut state, received.and_then(|b| receive(b, self.crc)))? {
                Next::Send(block, waiting) => (out, multiplier) = (block, waiting),
                Next::Done => return Ok(state.answer),
                Next::Aborted => {
                    // The card's answer to this is of no use: the command is
                    // over either way.
                    let _ = blocks(&block(S_BLOCK | S_RESPONSE | ABORT, &[], self.crc), 0);
                    return Err(Error::Protocol("the card stopped the command"));
                }
            }
            if state.errors >= RETRIES {
                return Err(self.resynchronize(&mut blocks));
            }
        }
        Err(Error::Protocol("a command that does not end"))
    }

    fn answer_to(
        &mut self,
        state: &mut Exchange<'_>,
        received: Result<Received<'_>, u8>,
    ) -> Result<Next, Error> {
        match received {
            Ok(Received::Supervisory { code, response: false, field }) => {
                self.grant(state, code, field)
            }
            Ok(Received::Information { sequence, more, field })
                if sequence == self.theirs && state.is_all_sent() =>
            {
                self.take(state, more, field)
            }
            Ok(Received::Ready { expects }) => Ok(self.acknowledged(state, expects)),
            Ok(_) => Ok(self.refuse(state, OTHER_ERROR)),
            Err(code) => Ok(self.refuse(state, code)),
        }
    }

    fn refuse(&self, state: &mut Exchange<'_>, code: u8) -> Next {
        state.errors += 1;
        Next::Send(self.ready(code), 0)
    }

    /// A request of the card's.
    fn grant(&mut self, state: &mut Exchange<'_>, code: u8, field: &[u8]) -> Result<Next, Error> {
        let multiplier = match (code, field.first()) {
            (ABORT, _) => return Ok(Next::Aborted),
            (WTX, Some(&multiplier)) => {
                state.extensions += 1;
                if state.extensions > EXTENSIONS_MAX {
                    return Err(Error::Timeout);
                }
                multiplier
            }
            (IFS, Some(&size)) if (1..=IFS_MAX).contains(&size) => {
                self.ifsc = size;
                0
            }
            // Only this side may ask to resynchronize.
            _ => return Ok(self.refuse(state, OTHER_ERROR)),
        };
        state.errors = 0;
        Ok(Next::Send(block(S_BLOCK | S_RESPONSE | code, field, self.crc), multiplier))
    }

    /// A part of the card's answer, which also acknowledges the command.
    fn take(&mut self, state: &mut Exchange<'_>, more: bool, field: &[u8]) -> Result<Next, Error> {
        if std::mem::take(&mut state.sending) {
            self.ours ^= 1;
        }
        self.theirs ^= 1;
        state.errors = 0;
        if state.answer.len() + field.len() > ANSWER_MAX + 2 {
            return Err(Error::Protocol("an answer that is too long"));
        }
        state.answer.extend_from_slice(field);
        Ok(if more { Next::Send(self.ready(0), 0) } else { Next::Done })
    }

    fn acknowledged(&mut self, state: &mut Exchange<'_>, expects: u8) -> Next {
        if !state.sending {
            // While the card chains, it asks for this side's last block.
            state.errors += 1;
            Next::Send(self.ready(0), 0)
        } else if expects == self.ours {
            state.errors += 1;
            Next::Send(self.information(state), 0)
        } else if state.is_all_sent() {
            // The answer to a command's last block is the card's own block.
            self.refuse(state, OTHER_ERROR)
        } else {
            self.ours ^= 1;
            state.sent += state.in_flight;
            state.errors = 0;
            Next::Send(self.next_information(state), 0)
        }
    }

    /// The I-block with the next part of the command.
    fn next_information(&self, state: &mut Exchange<'_>) -> Block {
        let size = usize::from(self.ifsc.min(self.field_max));
        state.in_flight = (state.command.len() - state.sent).min(size);
        self.information(state)
    }

    fn information(&self, state: &Exchange<'_>) -> Block {
        let more = if state.is_all_sent() { 0 } else { 0x20 };
        let field = &state.command[state.sent..state.sent + state.in_flight];
        block(self.ours << 6 | more, field, self.crc)
    }

    fn ready(&self, error: u8) -> Block {
        block(0x80 | self.theirs << 4 | error, &[], self.crc)
    }

    /// Makes the supervisory request `code` until the card answers it.
    fn supervise(
        &self,
        code: u8,
        field: &[u8],
        blocks: &mut impl FnMut(&[u8], u8) -> Result<Block, Error>,
    ) -> Result<(), Error> {
        let request = block(S_BLOCK | code, field, self.crc);
        for _ in 0..RETRIES {
            let bytes = match blocks(&request, 0) {
                Ok(bytes) => bytes,
                Err(Error::Reader(0xfd | 0xfe)) => continue,
                Err(error) => return Err(error),
            };
            if let Ok(Received::Supervisory { code: got, response: true, field: echo }) =
                receive(&bytes, self.crc)
                && got == code
                && echo == field
            {
                return Ok(());
            }
        }
        Err(Error::Protocol("the card stopped answering"))
    }

    fn tell_size(
        &mut self,
        blocks: &mut impl FnMut(&[u8], u8) -> Result<Block, Error>,
    ) -> Result<(), Error> {
        self.supervise(IFS, &[self.ifsd], blocks)?;
        self.announce = false;
        Ok(())
    }

    /// Brings both sides back to the start, and says why the command failed.
    fn resynchronize(
        &mut self,
        blocks: &mut impl FnMut(&[u8], u8) -> Result<Block, Error>,
    ) -> Error {
        if let Err(error) = self.supervise(RESYNCH, &[], blocks) {
            return error;
        }
        (self.ours, self.theirs) = (0, 0);
        self.ifsc = self.ifsc_first;
        // The card has forgotten the size it was told.
        self.announce = true;
        Error::Protocol("blocks went missing")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atr(ifsc: u8) -> Atr {
        let mut bytes = vec![0x3b, 0x80, 0x81, 0x11, ifsc];
        bytes.push(bytes[1..].iter().fold(0, |sum, byte| sum ^ byte));
        Atr::parse(&bytes).expect("an ATR")
    }

    /// A block of the card or of this side, without its LRC.
    fn framed(bytes: &[u8]) -> Vec<u8> {
        [bytes, &check(bytes, false)].concat()
    }

    /// Exchanges `command` with a card that answers `script`'s second blocks,
    /// and checks that this side sends the first ones. An empty answer is a
    /// mute card.
    fn play(t1: &mut T1, command: &[u8], script: &[(&[u8], &[u8])]) -> Result<Vec<u8>, Error> {
        let mut steps = script.iter();
        let answer = t1.exchange(command, |sent: &[u8], _| {
            let (expected, reply) = steps.next().expect("the script is over");
            assert_eq!(sent, framed(expected), "sent block");
            if reply.is_empty() {
                return Err(Error::Reader(0xfe));
            }
            Ok(Zeroizing::new(framed(reply)))
        });
        assert!(steps.next().is_none(), "blocks left in the script");
        answer.map(|answer| answer.to_vec())
    }

    // The scenarios of ISO 7816-3 annex A: NAD, PCB, LEN, INF.

    #[test]
    fn blocks_are_numbered_over_commands() {
        let mut t1 = T1::new(&atr(32), 271, false);
        let first = play(&mut t1, &[1, 2], &[(&[0, 0, 2, 1, 2], &[0, 0, 1, 9])]);
        assert_eq!(first.unwrap(), [9]);
        let second = play(&mut t1, &[3], &[(&[0, 0x40, 1, 3], &[0, 0x40, 1, 8])]);
        assert_eq!(second.unwrap(), [8]);
    }

    #[test]
    fn a_command_and_an_answer_are_chained() {
        let mut t1 = T1::new(&atr(2), 271, false);
        let script: [(&[u8], &[u8]); 4] = [
            (&[0, 0x20, 2, 1, 2], &[0, 0x90, 0]),
            (&[0, 0x60, 2, 3, 4], &[0, 0x80, 0]),
            (&[0, 0, 1, 5], &[0, 0x20, 2, 6, 7]),
            (&[0, 0x90, 0], &[0, 0x40, 1, 8]),
        ];
        assert_eq!(play(&mut t1, &[1, 2, 3, 4, 5], &script).unwrap(), [6, 7, 8]);
    }

    #[test]
    fn time_extensions_and_a_new_size_are_granted() {
        let mut t1 = T1::new(&atr(32), 271, false);
        let script: [(&[u8], &[u8]); 3] = [
            (&[0, 0, 1, 1], &[0, 0xc3, 1, 3]),
            (&[0, 0xe3, 1, 3], &[0, 0xc1, 1, 254]),
            (&[0, 0xe1, 1, 254], &[0, 0, 1, 2]),
        ];
        assert_eq!(play(&mut t1, &[1], &script).unwrap(), [2]);
        assert_eq!(t1.ifsc, 254);
    }

    #[test]
    fn lost_and_damaged_blocks_are_sent_again() {
        let mut t1 = T1::new(&atr(32), 271, false);
        let script: [(&[u8], &[u8]); 3] = [
            // The card did not get the block: it asks for block 0.
            (&[0, 0, 1, 1], &[0, 0x81, 0]),
            // Its answer is lost: this side asks for block 0 of the card.
            (&[0, 0, 1, 1], &[]),
            (&[0, 0x82, 0], &[0, 0, 1, 2]),
        ];
        assert_eq!(play(&mut t1, &[1], &script).unwrap(), [2]);
        // A wrong check byte, then the block again.
        let mut count = 0;
        let answer = t1.exchange(&[1], |sent: &[u8], _| {
            count += 1;
            let mut reply = framed(&[0, 0x40, 1, 2]);
            if count == 1 {
                reply[4] ^= 1;
            } else {
                assert_eq!(sent, framed(&[0, 0x91, 0]));
            }
            Ok(Zeroizing::new(reply))
        });
        assert_eq!(*answer.unwrap(), [2]);
    }

    #[test]
    fn a_card_that_stays_confused_is_resynchronized_and_not_asked_again() {
        let mut t1 = T1::new(&atr(32), 271, false);
        let script: [(&[u8], &[u8]); 4] = [
            (&[0, 0, 1, 1], &[]),
            (&[0, 0x82, 0], &[]),
            (&[0, 0x82, 0], &[]),
            (&[0, 0xc0, 0], &[0, 0xe0, 0]),
        ];
        assert!(matches!(play(&mut t1, &[1], &script), Err(Error::Protocol(_))));
        assert_eq!((t1.ours, t1.theirs, t1.announce), (0, 0, true));
    }

    #[test]
    fn a_card_that_aborts_or_never_ends_is_given_up() {
        let mut t1 = T1::new(&atr(32), 271, false);
        let script: [(&[u8], &[u8]); 2] =
            [(&[0, 0, 1, 1], &[0, 0xc2, 0]), (&[0, 0xe2, 0], &[0, 0x81, 0])];
        assert!(play(&mut t1, &[1], &script).is_err());
        let extend = framed(&[0, 0xc3, 1, 1]);
        let endless = t1.exchange(&[1], |_: &[u8], _| Ok(Zeroizing::new(extend.clone())));
        assert!(matches!(endless, Err(Error::Timeout)));
        let mut chain = 0;
        let empty = t1.exchange(&[1], |_: &[u8], _| {
            chain ^= 0x40;
            Ok(Zeroizing::new(framed(&[0, chain ^ 0x40 | 0x20, 0])))
        });
        assert!(matches!(empty, Err(Error::Protocol(_))));
    }

    #[test]
    fn the_size_is_announced_once_and_a_crc_is_the_iso_one() {
        // CRC-16/MCRF4XX's published check value.
        assert_eq!(check(b"123456789", true), [0x6f, 0x91]);
        let mut t1 = T1::new(&atr(32), 271, true);
        let script: [(&[u8], &[u8]); 2] =
            [(&[0, 0xc1, 1, 254], &[0, 0xe1, 1, 254]), (&[0, 0, 1, 1], &[0, 0, 1, 2])];
        assert_eq!(play(&mut t1, &[1], &script).unwrap(), [2]);
        assert!(!t1.announce);
    }

    #[test]
    fn any_block_is_read_without_panic() {
        for pcb in 0..=255 {
            for length in [0, 1, 2, 254, 255] {
                let mut block = vec![0, pcb, length];
                block.resize(3 + usize::from(length), 7);
                let whole = framed(&block);
                for end in 0..whole.len().min(8) {
                    let _ = receive(&whole[..end], end % 2 == 0);
                }
                let _ = receive(&whole, false);
            }
        }
    }
}
