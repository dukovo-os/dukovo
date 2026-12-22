// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A module on the two wires (SFF-8431, SFF-8472): it sees the starts,
//! stops and clocks that the driver makes of I2CCTL's bits, acknowledges
//! its address, gives its memory, and may hold the clock low.

/// What the driver drives, and what it reads, on the 82599.
const CLOCK_IN: u32 = 1 << 0;
const CLOCK_OUT: u32 = 1 << 1;
const DATA_IN: u32 = 1 << 2;
const DATA_OUT: u32 = 1 << 3;

#[derive(Clone, Copy, Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Address,
    Offset,
    Sending,
}

#[derive(Default)]
pub struct Wires {
    /// The memory at address 0x50, if a module is in.
    pub module: Option<[u8; 256]>,
    /// For how many reads the module holds the clock low after each time
    /// the driver lets it go: more than the driver waits is for good.
    pub stretch: u32,
    /// The longest run of bytes given in one transaction.
    pub longest: usize,
    held: u32,
    clock_out: bool,
    data_out: bool,
    clock: bool,
    data: bool,
    /// Whether the module lets the data go.
    pulls: bool,
    phase: Phase,
    bit: u32,
    byte: u8,
    pointer: u8,
    sent: usize,
    clocked: bool,
    asked_more: bool,
}

impl Wires {
    pub fn write(&mut self, value: u32) {
        let (clock, data) = (value & CLOCK_OUT != 0, value & DATA_OUT != 0);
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
            self.phase = if data { Phase::Idle } else { Phase::Address };
            (self.bit, self.byte, self.sent, self.clocked) = (0, 0, 0, false);
        } else if clock && !was_clock {
            self.rise();
        } else if !clock && was_clock {
            self.fall();
        }
    }

    fn rise(&mut self) {
        self.clocked = true;
        match self.phase {
            Phase::Sending if self.bit == 8 => self.asked_more = !self.data,
            Phase::Address | Phase::Offset if self.bit < 8 => {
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
            if self.phase == Phase::Address && !(self.byte >> 1 == 0x50 && self.module.is_some()) {
                self.phase = Phase::Idle;
            } else {
                pulls = true;
            }
        } else if self.bit == 9 {
            self.bit = 0;
            match self.phase {
                Phase::Address if self.byte & 1 != 0 => self.phase = Phase::Sending,
                Phase::Address => self.phase = Phase::Offset,
                Phase::Offset => (self.pointer, self.phase) = (self.byte, Phase::Idle),
                Phase::Sending if self.asked_more => {}
                _ => self.phase = Phase::Idle,
            }
            self.byte = 0;
        }
        if self.phase == Phase::Sending && self.bit < 8 {
            if self.bit == 0 {
                let memory = self.module.unwrap_or([0xff; 256]);
                self.byte = memory[usize::from(self.pointer)];
                self.pointer = self.pointer.wrapping_add(1);
                self.sent += 1;
                self.longest = self.longest.max(self.sent);
            }
            pulls = self.byte & (0x80 >> self.bit) == 0;
        }
        self.pulls = pulls;
        self.data = self.data_out && !pulls;
    }
}
