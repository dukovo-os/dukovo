// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! CTAPHID (CTAP 2.1, 11.2): messages of up to 7609 bytes cut into reports
//! of 64, on channels, one transaction at a time. A request that needs a
//! touch stays here, and the key says so until the touch, a cancel or the
//! end of its patience.

use std::collections::VecDeque;

use crate::ctap::{Authenticator, Outcome, status};

const REPORT: usize = 64;
/// The bytes of data in a message's first report and in each that follows.
const FIRST: usize = REPORT - 7;
const NEXT: usize = REPORT - 5;
/// A first report and 128 that follow.
const MESSAGE_MAX: usize = FIRST + 128 * NEXT;
const BROADCAST: u32 = 0xffff_ffff;

const PING: u8 = 0x81;
const INIT: u8 = 0x86;
const WINK: u8 = 0x88;
const CBOR: u8 = 0x90;
const CANCEL: u8 = 0x91;
const KEEPALIVE: u8 = 0xbb;
const ERROR: u8 = 0xbf;

const ERR_COMMAND: u8 = 0x01;
const ERR_LENGTH: u8 = 0x03;
const ERR_SEQUENCE: u8 = 0x04;
const ERR_TIMEOUT: u8 = 0x05;
const ERR_BUSY: u8 = 0x06;
const ERR_CHANNEL: u8 = 0x0b;

/// WINK and CBOR; no CTAP1 messages (NMSG).
const CAPABILITIES: u8 = 0x01 | 0x04 | 0x08;

/// How often a key that waits says so, in milliseconds.
const KEEPALIVE_EVERY: u64 = 100;
/// How long it waits for a touch.
const PATIENCE: u64 = 30_000;
/// How long it waits for the rest of a message.
const REST_WITHIN: u64 = 500;
/// The keepalive status that asks for a touch.
const UP_NEEDED: u8 = 2;

/// A message some of which has arrived.
struct Incoming {
    channel: u32,
    command: u8,
    length: usize,
    data: Vec<u8>,
    sequence: u8,
    /// Milliseconds since the last report of it.
    quiet: u64,
}

/// A request that waits for a touch.
struct Waiting {
    channel: u32,
    request: Vec<u8>,
    elapsed: u64,
    since_keepalive: u64,
}

#[derive(Default)]
pub struct Hid {
    /// Channels 1 to this one have been given out.
    channels: u32,
    incoming: Option<Incoming>,
    waiting: Option<Waiting>,
    outgoing: VecDeque<[u8; REPORT]>,
}

impl Hid {
    pub fn next(&mut self) -> Option<[u8; REPORT]> {
        self.outgoing.pop_front()
    }

    pub fn wants_touch(&self) -> bool {
        self.waiting.is_some()
    }

    pub fn report(&mut self, report: &[u8; REPORT], authenticator: &mut Authenticator) {
        let channel = u32::from_be_bytes([report[0], report[1], report[2], report[3]]);
        if report[4] & 0x80 == 0 {
            self.continuation(channel, report, authenticator);
        } else {
            self.initial(channel, report, authenticator);
        }
    }

    /// The first report of a message.
    fn initial(&mut self, channel: u32, report: &[u8; REPORT], authenticator: &mut Authenticator) {
        let command = report[4];
        let length = usize::from(u16::from_be_bytes([report[5], report[6]]));
        let known = channel != 0 && channel <= self.channels;
        if !(known || channel == BROADCAST && command == INIT) {
            return self.error(channel, ERR_CHANNEL);
        }
        if command == INIT {
            return self.init(channel, length, &report[7..15]);
        }
        if command == CANCEL {
            return self.cancel(channel);
        }
        let holder = self.incoming.as_ref().map(|incoming| incoming.channel);
        if self.waiting.is_some() || holder.is_some_and(|holder| holder != channel) {
            return self.error(channel, ERR_BUSY);
        }
        if holder.is_some() {
            // A new message before the end of the last one.
            self.incoming = None;
            return self.error(channel, ERR_SEQUENCE);
        }
        if length > MESSAGE_MAX {
            return self.error(channel, ERR_LENGTH);
        }
        let data = report[7..7 + length.min(FIRST)].to_vec();
        self.incoming = Some(Incoming { channel, command, length, data, sequence: 0, quiet: 0 });
        self.complete(authenticator);
    }

    /// A report that goes on with a message. One that belongs to none is
    /// dropped without an answer.
    fn continuation(
        &mut self,
        channel: u32,
        report: &[u8; REPORT],
        authenticator: &mut Authenticator,
    ) {
        let Some(incoming) = self.incoming.as_mut().filter(|i| i.channel == channel) else {
            return;
        };
        if report[4] != incoming.sequence {
            self.incoming = None;
            return self.error(channel, ERR_SEQUENCE);
        }
        let left = incoming.length - incoming.data.len();
        incoming.data.extend(&report[5..5 + left.min(NEXT)]);
        incoming.sequence += 1;
        incoming.quiet = 0;
        self.complete(authenticator);
    }

    /// Runs the message once all of it is here.
    fn complete(&mut self, authenticator: &mut Authenticator) {
        let Some(incoming) = self.incoming.take_if(|i| i.data.len() == i.length) else { return };
        let channel = incoming.channel;
        match incoming.command {
            PING => self.send(channel, PING, &incoming.data),
            WINK if incoming.data.is_empty() => self.send(channel, WINK, &[]),
            CBOR if !incoming.data.is_empty() => {
                self.run(channel, incoming.data, authenticator, false);
            }
            WINK | CBOR => self.error(channel, ERR_LENGTH),
            _ => self.error(channel, ERR_COMMAND),
        }
    }

    fn run(
        &mut self,
        channel: u32,
        request: Vec<u8>,
        authenticator: &mut Authenticator,
        touched: bool,
    ) {
        match authenticator.handle(&request, touched) {
            Outcome::Reply(reply) => self.send(channel, CBOR, &reply),
            Outcome::Touch => {
                self.waiting = Some(Waiting { channel, request, elapsed: 0, since_keepalive: 0 });
            }
        }
    }

    /// INIT gives out a channel on the broadcast one, and on a channel of its
    /// own ends what that channel was doing.
    fn init(&mut self, channel: u32, length: usize, nonce: &[u8]) {
        if length != 8 {
            return self.error(channel, ERR_LENGTH);
        }
        let given = if channel == BROADCAST {
            // The broadcast number is never given out.
            self.channels = (self.channels + 1).min(BROADCAST - 1);
            self.channels
        } else {
            self.incoming.take_if(|incoming| incoming.channel == channel);
            self.waiting.take_if(|waiting| waiting.channel == channel);
            channel
        };
        let mut answer = nonce.to_vec();
        answer.extend(given.to_be_bytes());
        // CTAPHID version 2, device version 1.0.0.
        answer.extend([2, 1, 0, 0, CAPABILITIES]);
        self.send(channel, INIT, &answer);
    }

    /// CANCEL has no answer of its own: the request it ends answers.
    fn cancel(&mut self, channel: u32) {
        if self.waiting.take_if(|waiting| waiting.channel == channel).is_some() {
            self.send(channel, CBOR, &[status::KEEPALIVE_CANCEL]);
        }
    }

    pub fn touch(&mut self, authenticator: &mut Authenticator) {
        if let Some(waiting) = self.waiting.take() {
            self.run(waiting.channel, waiting.request, authenticator, true);
        }
    }

    pub fn tick(&mut self, ms: u64) {
        if let Some(incoming) = &mut self.incoming {
            incoming.quiet = incoming.quiet.saturating_add(ms);
            let channel = incoming.channel;
            if incoming.quiet >= REST_WITHIN {
                self.incoming = None;
                self.error(channel, ERR_TIMEOUT);
            }
        }
        let Some(waiting) = &mut self.waiting else { return };
        waiting.elapsed = waiting.elapsed.saturating_add(ms);
        waiting.since_keepalive = waiting.since_keepalive.saturating_add(ms);
        let channel = waiting.channel;
        if waiting.elapsed >= PATIENCE {
            self.waiting = None;
            self.send(channel, CBOR, &[status::USER_ACTION_TIMEOUT]);
        } else if waiting.since_keepalive >= KEEPALIVE_EVERY {
            // One for all the time that passed: only the newest says anything.
            waiting.since_keepalive %= KEEPALIVE_EVERY;
            self.send(channel, KEEPALIVE, &[UP_NEEDED]);
        }
    }

    fn error(&mut self, channel: u32, code: u8) {
        self.send(channel, ERROR, &[code]);
    }

    /// Queues a message of at most [`MESSAGE_MAX`] bytes: every answer of the
    /// key's is shorter, and a PING is what came.
    fn send(&mut self, channel: u32, command: u8, data: &[u8]) {
        let (first, rest) = data.split_at(data.len().min(FIRST));
        let mut report = [0; REPORT];
        report[..4].copy_from_slice(&channel.to_be_bytes());
        report[4] = command;
        report[5..7].copy_from_slice(&(data.len() as u16).to_be_bytes());
        report[7..7 + first.len()].copy_from_slice(first);
        self.outgoing.push_back(report);
        for (sequence, part) in rest.chunks(NEXT).enumerate() {
            report[4..].fill(0);
            report[4] = sequence as u8;
            report[5..5 + part.len()].copy_from_slice(part);
            self.outgoing.push_back(report);
        }
    }
}
