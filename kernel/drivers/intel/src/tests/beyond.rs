// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a simulated X550EM has besides its MAC ([`super::ixgbe`]): the
//! internal PHY's registers behind the sideband, the PHYs on the MDIO bus,
//! and the firmware's command buffer.

use std::collections::BTreeMap;
use std::vec::Vec;

const IOSF_CTRL: usize = 0x1_1144;
const IOSF_DATA: usize = 0x1_1148;
const MSCA: usize = 0x0_425c;
const MSRWD: usize = 0x0_4260;
const HICR: usize = 0x1_5f00;
const BUFFER: usize = 0x1_5800;

#[derive(Default)]
pub struct Beyond {
    /// The internal PHY's registers, by address.
    pub kr: BTreeMap<u32, u32>,
    selected: u32,
    /// Whether the data written next goes to the register selected: the
    /// driver reads each register before it writes it.
    read: bool,
    /// The MDIO registers, by PHY address, device type and register.
    pub mdio: BTreeMap<(u32, u32, u32), u16>,
    address: u32,
    data: u32,
    /// The commands the firmware was given.
    pub commands: Vec<[u32; 6]>,
    buffer: [u32; 6],
    /// How many times the token is answered as busy.
    pub token_busy: u32,
    /// Whether the firmware has the host interface off.
    pub interface_off: bool,
}

impl Beyond {
    /// The register at `offset`, if it is one of these.
    pub fn read(&mut self, offset: usize) -> Option<u32> {
        Some(match offset {
            IOSF_CTRL => self.selected,
            IOSF_DATA => {
                self.read = true;
                self.kr.get(&self.selected).copied().unwrap_or(0)
            }
            MSCA => 0,
            MSRWD => self.data,
            HICR => u32::from(!self.interface_off) | (1 << 2),
            BUFFER..0x1_5818 => self.buffer[(offset - BUFFER) / 4],
            _ => return None,
        })
    }

    /// Writes the register at `offset`, with `held` in SW_FW_SYNC: whether
    /// it is one of these.
    pub fn write(&mut self, offset: usize, value: u32, held: u32, nvm: &[u16]) -> bool {
        match offset {
            IOSF_CTRL => {
                assert_eq!(held & 0x6, 0x6, "the sideband with both PHYs held");
                self.selected = value;
            }
            IOSF_DATA => {
                assert!(core::mem::take(&mut self.read), "written after it was read");
                self.kr.insert(self.selected, value);
            }
            MSRWD => self.data = value,
            MSCA => {
                assert_ne!(held & 0x6, 0, "the bus with a PHY held");
                self.mdio_command(value);
            }
            HICR => {
                assert_ne!(held & 0x400, 0, "a command with the interface held");
                if value & 2 != 0 {
                    self.run(nvm);
                }
            }
            BUFFER..0x1_5818 => self.buffer[(offset - BUFFER) / 4] = value,
            _ => return false,
        }
        true
    }

    fn mdio_command(&mut self, command: u32) {
        let at = ((command >> 21) & 0x1f, (command >> 16) & 0x1f, command & 0xffff);
        match command & 0x0c00_0000 {
            0 => self.address = command & 0xffff,
            op => {
                let at = (at.0, at.1, self.address);
                if op == 0x0c00_0000 {
                    let value = self.mdio.get(&at).copied().unwrap_or(0xffff);
                    self.data = u32::from(value) << 16;
                } else {
                    self.mdio.insert(at, self.data as u16);
                }
            }
        }
    }

    fn run(&mut self, nvm: &[u16]) {
        self.commands.push(self.buffer);
        let mut status = 1;
        match self.buffer[0] & 0xff {
            0xa if self.buffer[1] >> 8 == 0 && self.token_busy > 0 => {
                self.token_busy -= 1;
                status = 0x80;
            }
            0x31 => {
                let word = u32::from_be(self.buffer[1]) / 2;
                self.buffer[3] = u32::from(nvm[word as usize]);
            }
            _ => {}
        }
        self.buffer[0] = (self.buffer[0] & !0x00ff_0000) | (status << 16);
    }
}
