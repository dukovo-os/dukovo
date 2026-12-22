// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The X550EM: the X550's MAC inside a processor, the X552 in Xeon D
//! (X550EM_x) and the X553 in Atom C3000 (X550EM_a). What a port is wired
//! to is in its device ID ([`Phy`]): a backplane, an SFP+ cage, an X557
//! 10GBASE-T PHY, or a 1 Gb/s PHY. After the reset the internal PHY, and
//! what is beyond it, are set up for that ([`setup`]).
//!
//! An X552 with an X557 also has to hold its internal link at the speed the
//! copper negotiated, which the kernel's tending does ([`Copper`]). The
//! X557 itself is left as its firmware starts it, without the PHY reset,
//! advertisement and overheating interrupt FreeBSD's driver adds.
//!
//! Left out, as no board is known to have them: the X552's XFI (0x15b0) and
//! the X553's QSFP (0x15ca, 0x15cc).

use core::sync::atomic::{AtomicBool, Ordering};

use radix_hw::Mmio;
use radix_nic::{Delay, Error, Link};

use super::cage::{Board, Cage};
use super::cs4227;
use super::hostif;
use super::i2c::I2CCTL_X550;
use super::iosf::Kr;
use super::mdio::{self, Mdio};
use super::sync::{PHY_SEMAPHORES, SHARED_I2C_SEMAPHORE, Semaphores};
use super::wires::Wires;
use super::{link, reg};
use crate::shared;

/// What a port's board has it wired to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phy {
    /// A KX4 backplane, as the NVM sets it up.
    Kx4,
    /// A KR backplane, at 10 or 1 Gb/s.
    Kr,
    /// The same at 1 Gb/s only.
    KrOneGigabit,
    /// An SFP+ cage behind a retimer.
    Sfp,
    /// An X553's SFP+ cage on the internal PHY.
    SfpSfi,
    /// An X557 10GBASE-T PHY.
    X557,
    /// An X552's 1000BASE-T PHY, which its firmware runs.
    CopperOne,
    /// An X553's 1000BASE-T PHY, told through the firmware.
    Firmware,
    /// SGMII to a 1 Gb/s PHY.
    Sgmii,
}

/// NW_MNG_IF_SEL: how the board has the port's PHY.
const NW_MNG_IF_SEL: usize = 0x1_1178;
const MDIO_ON: u32 = 1 << 1;
const MDIO_ADDRESS_SHIFT: u32 = 3;
const PHY_AT_2500: u32 = 1 << 20;
/// An X552's internal PHY stays in KR, rather than following the X557.
const KEEPS_KR: u32 = 1 << 24;
/// HLREG0's fast MDIO clock.
const MDIO_FAST: u32 = 1 << 16;
/// The NVM word that says which of a processor's two MACs a port is on.
const CONTROL_4: u16 = 0x45;
const SECOND_MAC: u16 = 1 << 4;

/// The X557's registers: whether it has just been powered and waits, and
/// what lets it go; its link, and what it negotiated.
const RESET_ALARM: u16 = 0xcc02;
const RESET_DONE: u16 = 0x3;
const PROCESSOR_CONTROL: u16 = 0xc479;
const STALL: u16 = 1 << 15;
const ID_HIGH: u16 = 2;
const STATUS: u16 = 1;
const LINK_UP: u16 = 1 << 2;
const NEGOTIATED: u16 = 0xc800;

/// Whether an X552's copper has a link, for each port: the MAC's own link
/// is to the X557, and stays up without a cable. There is one X552 in a
/// machine, as it is part of the processor.
static COPPER_UP: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];

/// The link of an X552 with an X557: the MAC's, while the copper has one.
pub(super) fn copper_link(regs: &Mmio) -> Link {
    let up = COPPER_UP[super::port(regs)].load(Ordering::Relaxed);
    if up { link(regs) } else { Link::default() }
}

/// An X552's X557, watched for the speed of its copper.
#[derive(Clone, Copy)]
pub(crate) struct Copper {
    phy: Mdio,
    kr: Kr,
    /// Whether the internal link is forced to the copper's speed.
    follows: bool,
    /// Whether it runs at 10 Gb/s, once set.
    ten: Option<bool>,
}

impl Copper {
    /// Looks at the copper's link and has the internal one follow.
    pub(crate) fn tend(&mut self, regs: &Mmio, delay: &mut Delay<'_>) {
        // The link's bit latches low: the second read says how it is now.
        let _ = self.phy.read(regs, mdio::AN, STATUS, delay);
        let status = self.phy.read(regs, mdio::AN, STATUS, delay);
        let mut up = status.is_some_and(|status| status & LINK_UP != 0);
        if up && self.follows {
            let speed = self.phy.read(regs, mdio::AN, NEGOTIATED, delay);
            let ten = match speed.map(|speed| speed & 7) {
                Some(7) => Some(true),
                Some(5) => Some(false),
                // A speed the internal link does not have.
                _ => None,
            };
            match ten {
                Some(ten) if self.ten != Some(ten) => {
                    if self.kr.ixfi(regs, ten, delay).is_ok() {
                        self.ten = Some(ten);
                    } else {
                        up = false;
                    }
                }
                Some(_) => {}
                None => up = false,
            }
        }
        if !up {
            self.ten = None;
        }
        COPPER_UP[self.phy.port].store(up, Ordering::Relaxed);
    }
}

/// What the kernel tends on a port, if anything.
#[derive(Clone, Copy, Default)]
pub(super) struct Tended {
    pub cage: Option<Cage>,
    pub copper: Option<Copper>,
}

/// A port being set up.
pub(super) struct Port {
    pub phy: Phy,
    /// Whether it is an X553.
    pub x553: bool,
    pub semaphores: Semaphores,
    pub number: usize,
}

const UNREACHED: Error = Error::Timeout("setting up its PHY");

/// Has the MDIO clock as fast as the port's PHY takes, which a reset
/// forgets.
fn set_mdio_speed(regs: &Mmio, port: &Port) {
    let fast = match (port.x553, port.phy) {
        (true, Phy::Firmware) => true,
        (true, Phy::Sgmii | Phy::X557 | Phy::Sfp) | (false, Phy::X557) => false,
        _ => return,
    };
    let (clear, set) = if fast { (0, MDIO_FAST) } else { (MDIO_FAST, 0) };
    shared::update(regs, reg::HLREG0, set, clear);
}

/// Sets up what the port is wired to, after the MAC's reset, and says in
/// `tended` what of it is to be tended.
#[inline(never)]
pub(super) fn setup(
    regs: &Mmio,
    port: &Port,
    tended: &mut Tended,
    delay: &mut Delay<'_>,
) -> Result<(), Error> {
    set_mdio_speed(regs, port);
    let kr = Kr { semaphores: port.semaphores, port: port.number, x553: port.x553 };
    let strapped = regs.read32(NW_MNG_IF_SEL);
    match port.phy {
        // As the NVM and the firmware have them.
        Phy::Kx4 | Phy::CopperOne => {}
        // One at 2.5 Gb/s is left as it is.
        Phy::Kr | Phy::KrOneGigabit if strapped & PHY_AT_2500 != 0 => {}
        Phy::Kr => kr.negotiate(regs, true, true, delay).map_err(|_| UNREACHED)?,
        Phy::KrOneGigabit => kr.negotiate(regs, false, true, delay).map_err(|_| UNREACHED)?,
        Phy::Sgmii => kr.sgmii(regs, delay).map_err(|_| UNREACHED)?,
        Phy::Firmware => firmware_phy(regs, port, kr, delay)?,
        Phy::Sfp | Phy::SfpSfi => cage(regs, port, kr, strapped, tended, delay)?,
        Phy::X557 => x557(regs, port, kr, strapped, tended, delay)?,
    }
    Ok(())
}

fn firmware_phy(regs: &Mmio, port: &Port, kr: Kr, delay: &mut Delay<'_>) -> Result<(), Error> {
    kr.sgmii_negotiated(regs, delay).map_err(|_| UNREACHED)?;
    let mask = PHY_SEMAPHORES[port.number];
    if !hostif::negotiate(regs, port.semaphores, mask, port.number, delay) {
        return Err(Error::Device("its firmware does not set the PHY's link up"));
    }
    Ok(())
}

/// The PHY on MDIO at the address the board is strapped with.
fn strapped_phy(port: &Port, strapped: u32) -> Mdio {
    let address = if strapped & MDIO_ON != 0 { (strapped >> MDIO_ADDRESS_SHIFT) & 0x1f } else { 0 };
    Mdio {
        semaphores: port.semaphores,
        port: port.number,
        address: address as u8,
        token: port.x553,
    }
}

#[inline(never)]
fn cage(
    regs: &Mmio,
    port: &Port,
    kr: Kr,
    strapped: u32,
    tended: &mut Tended,
    delay: &mut Delay<'_>,
) -> Result<(), Error> {
    let own = if port.x553 { PHY_SEMAPHORES[port.number] } else { 0 };
    let wires = Wires {
        pins: &I2CCTL_X550,
        semaphores: port.semaphores,
        mask: SHARED_I2C_SEMAPHORE | own,
        multiplexed: !port.x553 && port.number == 1,
    };
    let board = if !port.x553 {
        cs4227::multiplexer(regs, port.number);
        if !cs4227::start(regs, wires, delay) {
            return Err(Error::Device("the board's retimer does not come up"));
        }
        Board::Retimer(kr)
    } else if port.phy == Phy::SfpSfi {
        Board::Sfi(kr)
    } else {
        let word = hostif::nvm_word(regs, port.semaphores, CONTROL_4, delay);
        let second = word.is_some_and(|word| word & SECOND_MAC != 0);
        Board::MdioRetimer { kr, phy: strapped_phy(port, strapped), second }
    };
    tended.cage = Some(Cage::new(regs, port.number, wires, board, delay));
    Ok(())
}

/// Starts an X557: the X553's internal link is negotiated with it, and the
/// X552's follows its copper unless the board keeps it in KR.
#[inline(never)]
fn x557(
    regs: &Mmio,
    port: &Port,
    kr: Kr,
    strapped: u32,
    tended: &mut Tended,
    delay: &mut Delay<'_>,
) -> Result<(), Error> {
    const NONE: Error = Error::Device("its 10GBASE-T PHY does not answer");
    let mut phy = strapped_phy(port, strapped);
    if !port.x553 {
        // An X552's is at an address found by asking.
        phy.address = (0..32)
            .find(|&address| {
                let id = Mdio { address, ..phy }.read(regs, mdio::PMA, ID_HIGH, delay);
                !matches!(id, None | Some(0 | 0xffff))
            })
            .ok_or(NONE)?;
    }
    let alarm = phy.read(regs, mdio::PMA, RESET_ALARM, delay).ok_or(NONE)?;
    if alarm & RESET_DONE != 0 {
        let control = phy.read(regs, mdio::VENDOR, PROCESSOR_CONTROL, delay).ok_or(NONE)?;
        if !phy.write(regs, mdio::VENDOR, PROCESSOR_CONTROL, control & !STALL, delay) {
            return Err(NONE);
        }
    }
    let follows = !port.x553 && strapped & KEEPS_KR == 0;
    if !follows {
        kr.negotiate(regs, true, true, delay).map_err(|_| UNREACHED)?;
    }
    if port.x553 {
        return Ok(());
    }
    let mut copper = Copper { phy, kr, follows, ten: None };
    copper.tend(regs, delay);
    tended.copper = Some(copper);
    Ok(())
}
