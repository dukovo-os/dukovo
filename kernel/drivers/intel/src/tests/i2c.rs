// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is on the two wires: a module (SFF-8431, SFF-8472), and on an
//! X552 the CS4227 and the port expander that resets it. They see the
//! starts, stops and clocks that the driver makes of I2CCTL's bits,
//! acknowledge their addresses, and the module may hold the clock low.

use std::collections::BTreeMap;
use std::vec::Vec;

/// What the driver drives, and what it reads, on the 82599.
const CLOCK_IN: u32 = 1 << 0;
const CLOCK_OUT: u32 = 1 << 1;
const DATA_IN: u32 = 1 << 2;
const DATA_OUT: u32 = 1 << 3;
/// The X550EM's, whose outputs are turned off to let a line go.
const X_CLOCK_IN: u32 = 1 << 14;
const X_CLOCK_OUT: u32 = 1 << 9;
const X_DATA_IN: u32 = 1 << 12;
const X_DATA_OUT: u32 = 1 << 10;
const X_CLOCK_OFF: u32 = 1 << 13;
const X_DATA_OFF: u32 = 1 << 11;
const X_ENABLE: u32 = 1 << 8;

/// The addresses that may answer.
const MODULE: u8 = 0x50;
const DIAGNOSTICS: u8 = 0x51;
const RETIMER: u8 = 0x5f;
const EXPANDER: u8 = 0x70;

#[derive(Clone, Copy, Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Address,
    Receiving,
    Sending,
}

#[derive(Default)]
pub struct Wires {
    /// The memory at address 0x50, if a module is in.
    pub module: Option<[u8; 256]>,
    /// What was written to its second memory, at 0x51, if it has one.
    pub diagnostics: Option<Vec<(u8, u8)>>,
    /// The CS4227's registers, on an X552's board.
    pub retimer: Option<BTreeMap<u16, u16>>,
    /// What was written to the port expander.
    pub expander: Vec<(u8, u8)>,
    /// Whether the wires are an X550EM's.
    pub x550: bool,
    /// For how many reads the module holds the clock low after each time
    /// the driver lets it go: more than the driver waits is for good.
    pub stretch: u32,
    /// The longest run of bytes given in one transaction.
    pub longest: usize,
    held: u32,
    value: u32,
    clock_out: bool,
    data_out: bool,
    clock: bool,
    data: bool,
    /// Whether the device lets the data go.
    pulls: bool,
    phase: Phase,
    bit: u32,
    byte: u8,
    /// The device addressed, and what was written to it since.
    device: u8,
    received: Vec<u8>,
    pointer: u8,
    reply: Vec<u8>,
    sent: usize,
    clocked: bool,
    asked_more: bool,
}

impl Wires {
    pub fn write(&mut self, value: u32) {
        let (clock, data) = if self.x550 {
            assert!(value & X_ENABLE != 0 || value & (X_CLOCK_OFF | X_DATA_OFF) != 0);
            (value & (X_CLOCK_OUT | X_CLOCK_OFF) != 0, value & (X_DATA_OUT | X_DATA_OFF) != 0)
        } else {
            (value & CLOCK_OUT != 0, value & DATA_OUT != 0)
        };
        self.value = value;
        if clock && !self.clock_out {
            self.held = self.stretch;
        }
        self.clock_out = clock;
        self.data_out = data;
        self.settle();
    }

    pub fn read(&mut self) -> u32 {
        // Letting go sooner is seen at once.
        self.held = self.held.saturating_sub(1).min(self.stretch);
        self.settle();
        if self.x550 {
            let lines = [(self.clock, X_CLOCK_IN), (self.data, X_DATA_IN)];
            let driven = self.value & !(X_CLOCK_IN | X_DATA_IN);
            return driven
                | lines.into_iter().filter_map(|(high, bit)| high.then_some(bit)).sum::<u32>();
        }
        [
            (self.clock, CLOCK_IN),
            (self.data, DATA_IN),
            (self.clock_out, CLOCK_OUT),
            (self.data_out, DATA_OUT),
        ]
        .into_iter()
        .filter_map(|(high, bit)| high.then_some(bit))
        .sum()
    }

    /// Follows the lines after either end changed what it does.
    fn settle(&mut self) {
        let clock = self.clock_out && self.held == 0;
        let data = self.data_out && !self.pulls;
        let (was_clock, was_data) = (self.clock, self.data);
        (self.clock, self.data) = (clock, data);
        if clock && was_clock && data != was_data {
            // A start or a stop.
            self.written();
            self.phase = if data { Phase::Idle } else { Phase::Address };
            (self.bit, self.byte, self.sent, self.clocked) = (0, 0, 0, false);
        } else if clock && !was_clock {
            self.rise();
        } else if !clock && was_clock {
            self.fall();
        }
    }

    /// Takes what was written, at a start or a stop.
    fn written(&mut self) {
        if self.phase != Phase::Receiving {
            return;
        }
        let bytes = self.received.clone();
        match (self.device, bytes.as_slice()) {
            (RETIMER, &[high, low, most, least, _]) => {
                let register = u16::from_be_bytes([high >> 1, low]);
                let retimer = self.retimer.as_mut().unwrap();
                retimer.insert(register, u16::from_be_bytes([most, least]));
            }
            (RETIMER, _) => {}
            (device, &[register, value]) if device == DIAGNOSTICS => {
                let written = self.diagnostics.as_mut().unwrap();
                written.push((register, value));
            }
            (EXPANDER, &[register, value]) => self.expander.push((register, value)),
            _ => {}
        }
    }

    fn answers(&self, device: u8) -> bool {
        match device {
            MODULE => self.module.is_some(),
            DIAGNOSTICS => self.module.is_some() && self.diagnostics.is_some(),
            RETIMER | EXPANDER => self.retimer.is_some(),
            _ => false,
        }
    }

    /// What the device gives when read, after what was written to it.
    fn reply_to_read(&mut self) {
        let from = self.received.first().copied().unwrap_or(self.pointer);
        self.reply = match self.device {
            RETIMER => {
                let register = u16::from_be_bytes([self.received[0] >> 1, self.received[1]]);
                let value = self.retimer.as_ref().unwrap().get(&register).copied();
                value.unwrap_or(0).to_be_bytes().to_vec()
            }
            MODULE => {
                let memory = self.module.unwrap_or([0xff; 256]);
                (0..=255).map(|n: u8| memory[usize::from(from.wrapping_add(n))]).collect()
            }
            _ => std::vec![0; 4],
        };
        self.pointer = from;
    }

    fn rise(&mut self) {
        self.clocked = true;
        match self.phase {
            Phase::Sending if self.bit == 8 => self.asked_more = !self.data,
            Phase::Address | Phase::Receiving if self.bit < 8 => {
                self.byte = (self.byte << 1) | u8::from(self.data);
            }
            _ => {}
        }
    }

    fn fall(&mut self) {
        if !core::mem::take(&mut self.clocked) || self.phase == Phase::Idle {
            return;
        }
        self.bit += 1;
        let mut pulls = false;
        if self.bit == 8 && self.phase != Phase::Sending {
            if self.phase == Phase::Address && !self.answers(self.byte >> 1) {
                self.phase = Phase::Idle;
            } else {
                pulls = true;
            }
        } else if self.bit == 9 {
            self.bit = 0;
            match self.phase {
                Phase::Address if self.byte & 1 != 0 => {
                    if self.device != self.byte >> 1 {
                        self.received.clear();
                    }
                    self.device = self.byte >> 1;
                    self.reply_to_read();
                    self.phase = Phase::Sending;
                }
                Phase::Address => {
                    self.device = self.byte >> 1;
                    self.received.clear();
                    self.phase = Phase::Receiving;
                }
                Phase::Receiving => self.received.push(self.byte),
                Phase::Sending if self.asked_more => {}
                _ => self.phase = Phase::Idle,
            }
            self.byte = 0;
        }
        if self.phase == Phase::Sending && self.bit < 8 {
            if self.bit == 0 {
                self.byte = self.reply.get(self.sent).copied().unwrap_or(0xff);
                self.sent += 1;
                self.longest = self.longest.max(self.sent);
            }
            pulls = self.byte & (0x80 >> self.bit) == 0;
        }
        self.pulls = pulls;
        self.data = self.data_out && !pulls;
    }
}
