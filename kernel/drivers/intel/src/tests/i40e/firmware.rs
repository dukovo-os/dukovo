// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The simulated X710's firmware: the commands of its admin queue, and what
//! it knows of the port, the switch and the module in the cage.

use std::vec::Vec;

use super::card::{ARQLEN, ARQT, ATQLEN, ATQT, FIRST, QUEUES, State};
use crate::i40e::Chip;
use crate::tests::{read_mem, u64_at, write_mem};

const ATQBAL: usize = 0x08_0000;
const ATQBAH: usize = 0x08_0100;
const ATQH: usize = 0x08_0300;
const ARQBAL: usize = 0x08_0080;
const ARQBAH: usize = 0x08_0180;
const ARQH: usize = 0x08_0380;

pub const MAC: [u8; 6] = [0x24, 0x6e, 0x96, 0xd8, 0xa4, 0xe1];
const SEID: u16 = 0x0186;
pub const VSI: u16 = 0x000b;
pub const QUEUE_SET: u16 = 0x0014;
pub const COUNTERS: u16 = 0x0016;

/// The codes that the firmware says no with.
const ENOENT: u16 = 2;
const EIO: u16 = 5;
const EAGAIN: u16 = 8;
const ENOSPC: u16 = 16;

/// The bits of what the port has: its link is up, there is a module, and it
/// is a qualified one.
pub const UP: u32 = 0x01;
pub const PRESENT: u32 = 0x40;
pub const QUALIFIED: u32 = 0x80 << 16;

/// What a PHY can do or does, as a command tells of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Phy {
    pub kinds: u32,
    pub speeds: u8,
    pub abilities: u8,
}

pub struct Firmware {
    chip: Chip,
    /// The versions of its commands and of itself.
    pub api: (u16, u16),
    pub release: (u16, u16),
    /// Commands are left lying.
    pub is_silent: bool,
    /// How often it says of the PHY that it does not know it yet.
    pub knows_phy_after: usize,
    /// Every command given, with its parameters.
    pub given: Vec<(u16, [u32; 4])>,
    /// Whether its NVM is being read.
    holds_nvm: bool,
    pub address: Option<[u8; 6]>,
    pub vsi: [u8; 128],
    /// The addresses whose frames the function takes, whatever the VLAN; and
    /// the one it has for frames without one.
    pub addresses: Vec<[u8; 6]>,
    pub untagged: Option<[u8; 6]>,
    pub room: usize,
    pub promiscuous: u32,
    /// The registers of the filters that it wrote for the driver.
    pub written: Vec<(u32, u32)>,
    pub key: Vec<u8>,
    pub table: Vec<u8>,
    /// The longest frame the MAC takes, with its check sequence.
    pub longest: usize,
    /// What the PHY does at the start, and now.
    pub usual: Phy,
    pub phy: Phy,
    pub link_restarts: usize,
    /// The bits of the port's state, its kind of wire and its speed.
    pub port: u32,
    pub kind: u8,
    pub speed: u8,
    /// Whether the next change of the link is to be told, and which are not.
    pub tells: bool,
    pub untold: u32,
    /// A module's memory: its two for an SFP one; and for a QSFP one the
    /// lower half with page 0, and page 3.
    pub module: Option<[[u8; 256]; 2]>,
}

impl Default for Firmware {
    fn default() -> Firmware {
        Firmware::new(Chip::X710)
    }
}

impl Firmware {
    pub fn new(chip: Chip) -> Firmware {
        // 10GBASE-SFI, at 10 and 1 Gb/s, with its link enabled.
        let usual = Phy { kinds: 1 << 6, speeds: 0x0c, abilities: 0x08 };
        Firmware {
            chip,
            api: (1, if chip == Chip::X722 { 10 } else { 15 }),
            release: (9, 153),
            is_silent: false,
            knows_phy_after: 0,
            given: Vec::new(),
            holds_nvm: false,
            address: Some(MAC),
            vsi: [0; 128],
            addresses: Vec::new(),
            untagged: Some(MAC),
            room: 40,
            promiscuous: 0,
            written: Vec::new(),
            key: Vec::new(),
            table: Vec::new(),
            longest: 1518,
            usual,
            phy: usual,
            link_restarts: 0,
            port: UP | PRESENT | QUALIFIED,
            kind: 0x14,
            speed: 0x08,
            tells: false,
            untold: 0,
            module: None,
        }
    }

    pub fn reset(&mut self) {
        self.addresses.clear();
        self.untagged = self.address;
        self.promiscuous = 0;
        self.longest = 1518;
        self.tells = false;
        self.holds_nvm = false;
    }

    /// Whether `command` was given.
    pub fn was_given(&self, command: u16) -> bool {
        self.given.iter().any(|(given, _)| *given == command)
    }

    /// The word at `at` of the NVM: its version is 0x18.
    pub fn nvm_word(&self, at: u32) -> u16 {
        assert!(self.holds_nvm || self.api < (1, 5), "by one at a time");
        assert_eq!(at, 0x18);
        0x9153
    }

    /// The byte at `offset` of the module's memory, where `place` says.
    fn module_byte(&self, place: u32, offset: usize) -> Option<u8> {
        let [first, second] = self.module.as_ref()?;
        // An address with its bit for writing, or a page.
        match (place >> 8) as u8 {
            0xa0 | 0 => Some(first[offset]),
            0xa2 => Some(second[offset]),
            3 => Some(if offset < 128 { first } else { second }[offset]),
            _ => None,
        }
    }

    /// Does `command`, whose buffer has `data` when it is to read it, or gets
    /// what it answers.
    fn run(
        &mut self,
        command: u16,
        [a, b, c, d]: [u32; 4],
        data: &mut Vec<u8>,
        filters: impl FnOnce(u32, Option<u32>) -> u32,
    ) -> Result<[u32; 4], u16> {
        let half = |word: u32| [word as u16, (word >> 16) as u16];
        let is_own = |vsi: u32| assert_eq!(vsi, u32::from(SEID), "the function's VSI");
        let mut answer = [a, b, c, d];
        match command {
            0x0001 => {
                let pair = |(major, minor): (u16, u16)| u32::from(major) | (u32::from(minor) << 16);
                answer = [0, 0, pair(self.release), pair(self.api)];
            }
            0x0008 => self.holds_nvm = true,
            0x0009 => self.holds_nvm = false,
            0x000a => {
                let mut tell = |what: u16, number: u32, first: u32| {
                    data.extend(what.to_le_bytes());
                    data.extend([1, 0]);
                    [number, 0, first, 0, 0, 0, 0]
                        .iter()
                        .for_each(|w| data.extend(w.to_le_bytes()));
                };
                tell(0x0005, 1, 0);
                tell(0x0041, QUEUES, FIRST);
                tell(0x0042, QUEUES, FIRST);
                // Two lights, the first of port 0.
                tell(0x0061, 1, 22);
                tell(0x0061, 1, 25);
                answer[1] = 5;
            }
            0x0107 => {
                data.extend(self.address.unwrap_or_default());
                answer[0] = if self.address.is_some() { 0x10 } else { 0 };
            }
            0x0110 => assert_eq!(a, 2),
            0x0200 => {
                data.extend([1, 0].iter().chain(&[0; 14]));
                data.extend([19, 1]);
                data.extend(SEID.to_le_bytes());
                data.extend([0; 12]);
            }
            0x0206 => answer[3] = filters(b, None),
            0x0207 => {
                self.written.push((b, d));
                filters(b, Some(d));
            }
            0x0212 => {
                is_own(a);
                let mut vsi = [0x55; 128];
                vsi[96..98].copy_from_slice(&QUEUE_SET.to_le_bytes());
                vsi[112..114].copy_from_slice(&COUNTERS.to_le_bytes());
                data.extend(vsi);
                answer[0] = u32::from(SEID) | (u32::from(VSI) << 16);
            }
            0x0211 => {
                is_own(a);
                self.vsi.copy_from_slice(data);
            }
            0x0250 | 0x0251 => {
                assert_eq!(half(a), [1, SEID | 0x8000]);
                let address: [u8; 6] = data[..6].try_into().unwrap();
                let flags = u16::from_le_bytes([data[8], data[9]]);
                match (command, flags) {
                    (0x0250, 0x0005) if self.addresses.len() == self.room => return Err(ENOSPC),
                    (0x0250, 0x0005) => self.addresses.push(address),
                    (0x0251, 0x0001) => {
                        self.untagged.take_if(|own| *own == address).ok_or(ENOENT)?;
                    }
                    (0x0251, 0x0009) => {
                        let at = self.addresses.iter().position(|has| *has == address);
                        self.addresses.remove(at.ok_or(ENOENT)?);
                    }
                    _ => panic!("a filter with flags {flags:#x}"),
                }
            }
            0x0254 => {
                is_own(b & 0xffff);
                let [on, told] = half(a).map(u32::from);
                self.promiscuous = (self.promiscuous & !told) | on;
            }
            0x025a => {
                assert_eq!((b >> 16, c), (0x8808, 0x000b | (u32::from(SEID) << 16)));
            }
            0x0600 => {
                if self.knows_phy_after > 0 {
                    self.knows_phy_after -= 1;
                    return Err(EAGAIN);
                }
                let phy = if a & 2 != 0 { self.usual } else { self.phy };
                data.extend(phy.kinds.to_le_bytes());
                data.extend([phy.speeds, phy.abilities, 0x06, 0, 9, 0, 0, 0, 0, 0, 0, 0]);
            }
            0x0601 => {
                let [speeds, abilities, eee, _] = b.to_le_bytes();
                assert_eq!((abilities & 0x20, eee, c), (0x20, 0x06, 9), "what was told of it");
                self.phy = Phy { kinds: a, speeds, abilities: abilities & !0x20 };
            }
            0x0603 => {
                assert_eq!(a >> 16, 4, "the check sequence is added");
                self.longest = (a & 0xffff) as usize;
            }
            0x0605 => {
                assert_eq!(a, 6);
                self.link_restarts += 1;
                self.phy.abilities |= 0x08;
            }
            0x0607 => {
                self.tells = a & 3 == 3;
                let speed = if self.port & UP != 0 { self.speed } else { 0 };
                answer[0] = (a & 0xffff) | (u32::from(self.kind) << 16) | (u32::from(speed) << 24);
                answer[1] = self.port;
            }
            0x0613 => self.untold = c,
            0x0629 => {
                assert_eq!(a & 0xff, 2, "a module");
                let place = a & !(1 << 16);
                answer[2] = self.module_byte(place, b as usize).ok_or(EIO)?.into();
            }
            0x0701 => {
                assert_eq!((self.chip, a, b), (Chip::X722, 1 | (2 << 16), 0x30));
                data.extend(self.nvm_word(0x18).to_le_bytes());
            }
            0x0a05 => assert_eq!(a, 1),
            0x0b02 => {
                assert_eq!((self.chip, a), (Chip::X722, u32::from(VSI) | 0x8000));
                self.key.clone_from(data);
            }
            0x0b03 => {
                assert_eq!((self.chip, a), (Chip::X722, u32::from(VSI) | 0x8000 | (1 << 16)));
                self.table.clone_from(data);
            }
            _ => panic!("command {command:#06x}"),
        }
        Ok(answer)
    }
}

impl State {
    /// A ring's address.
    fn ring(&self, low: usize, high: usize) -> u64 {
        u64::from(self.reg(low)) | (u64::from(self.reg(high)) << 32)
    }

    /// Does the commands that were given.
    pub fn commands(&mut self) {
        let len = self.reg(ATQLEN);
        let count = len & 0x3ff;
        while len & (1 << 31) != 0 && !self.firmware.is_silent && self.reg(ATQH) != self.reg(ATQT) {
            let head = self.reg(ATQH);
            self.command(self.ring(ATQBAL, ATQBAH) + u64::from(head * 32));
            self.regs.insert(ATQH, (head + 1) % count);
        }
    }

    /// Does the command in the descriptor at `at`.
    fn command(&mut self, at: u64) {
        let word = |n: u64| u32::from_le_bytes(read_mem(at + 4 * n, 4).try_into().unwrap());
        let (flags, command) = (word(0) as u16, (word(0) >> 16) as u16);
        let bytes = (word(1) & 0xffff) as usize;
        assert_eq!((word(1) >> 16, u64_at(at + 8)), (0, 0), "nothing of an earlier one");
        let parameters: [u32; 4] = core::array::from_fn(|n| word(4 + n as u64));
        let [_, _, high, low] = parameters.map(u64::from);
        let (has_buffer, reads) = (flags & (1 << 12) != 0, flags & (1 << 10) != 0);
        assert_eq!(flags & (1 << 9) != 0, bytes > 512, "whether its buffer is large");
        assert!(has_buffer == (bytes > 0) && bytes <= 4096);
        let buffer = (high << 32) | low;
        let mut data = if reads { read_mem(buffer, bytes) } else { Vec::new() };
        self.firmware.given.push((command, parameters));
        let regs = &mut self.regs;
        let filters = |at: u32, value: Option<u32>| {
            let reg = regs.entry(at as usize).or_insert(0);
            *reg = value.unwrap_or(*reg);
            *reg
        };
        let (code, answer) = match self.firmware.run(command, parameters, &mut data, filters) {
            Ok(answer) => (0, answer),
            Err(code) => (code, parameters),
        };
        if has_buffer && !reads {
            data.truncate(bytes);
            write_mem(buffer, &data);
        }
        for (number, value) in answer.into_iter().enumerate() {
            // The buffer's address stays.
            if !has_buffer || number < 2 {
                write_mem(at + 16 + 4 * number as u64, &value.to_le_bytes());
            }
        }
        write_mem(at + 6, &code.to_le_bytes());
        write_mem(at, &(flags | 0x3).to_le_bytes());
    }

    /// The port has `port` from now on, which the driver is told of if it
    /// asked for that.
    pub fn port_has(&mut self, port: u32) {
        self.firmware.port = port;
        let len = self.reg(ARQLEN);
        if !core::mem::take(&mut self.firmware.tells) || len & (1 << 31) == 0 {
            return;
        }
        let head = self.reg(ARQH);
        assert_ne!(head, self.reg(ARQT), "room for an event");
        let at = self.ring(ARQBAL, ARQBAH) + u64::from(head * 32);
        assert_eq!(u64_at(at) as u16, (1 << 12) | (1 << 9), "a large buffer");
        write_mem(at + 2, &0x0607u16.to_le_bytes());
        write_mem(at, &(0x3u16 | (1 << 12) | (1 << 9)).to_le_bytes());
        self.regs.insert(ARQH, (head + 1) % (len & 0x3ff));
    }
}
