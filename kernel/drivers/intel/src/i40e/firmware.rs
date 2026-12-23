// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the driver has the X710's firmware do, each a command on the admin
//! queue ([`Admin`]): what the function has, its place in the card's switch
//! (a VSI, "virtual station interface") with the frames it takes, and its
//! port. The commands are those of FreeBSD's `i40e_adminq_cmd.h`.

use radix_hw::{Dma, Mmio, device_barrier};
use radix_nic::{Delay, Error, FirmwareVersion, Link, Spread, wait_for};

use super::admin::{Admin, BUFFER, EAGAIN, EIO, Failure};
use super::{Chip, reg};

/// The commands.
mod command {
    pub const GET_VERSION: u16 = 0x0001;
    pub const REQUEST_RESOURCE: u16 = 0x0008;
    pub const RELEASE_RESOURCE: u16 = 0x0009;
    pub const LIST_CAPABILITIES: u16 = 0x000a;
    pub const READ_ADDRESS: u16 = 0x0107;
    pub const CLEAR_PXE_MODE: u16 = 0x0110;
    pub const GET_SWITCH: u16 = 0x0200;
    pub const READ_REGISTER: u16 = 0x0206;
    pub const WRITE_REGISTER: u16 = 0x0207;
    pub const UPDATE_VSI: u16 = 0x0211;
    pub const GET_VSI: u16 = 0x0212;
    pub const ADD_ADDRESS: u16 = 0x0250;
    pub const REMOVE_ADDRESS: u16 = 0x0251;
    pub const SET_PROMISCUOUS: u16 = 0x0254;
    pub const ADD_CONTROL_FILTER: u16 = 0x025a;
    pub const GET_PHY: u16 = 0x0600;
    pub const SET_PHY: u16 = 0x0601;
    pub const SET_MAC: u16 = 0x0603;
    pub const RESTART_LINK: u16 = 0x0605;
    pub const GET_LINK: u16 = 0x0607;
    pub const SET_LINK_EVENTS: u16 = 0x0613;
    pub const READ_PHY_REGISTER: u16 = 0x0629;
    pub const READ_NVM: u16 = 0x0701;
    pub const STOP_LLDP: u16 = 0x0a05;
    pub const SET_HASH_KEY: u16 = 0x0b02;
    pub const SET_HASH_TABLE: u16 = 0x0b03;
}

/// The version of the commands the driver knows.
const API: u16 = 1;
/// How often the first command is given, and how long apart: the firmware
/// may still be starting.
const FIRST_TRIES: usize = 10;
const FIRST_US: u32 = 100_000;
/// How often a command is given that the firmware wants given again.
const TRIES: usize = 5;
const AGAIN_US: u32 = 1_000;
/// The same for what it knows of the PHY, which takes it longer.
const PHY_TRIES: usize = 100;

/// The bytes of one of the function's capabilities, and those used: the
/// queues it receives and sends with, and a light.
const CAPABILITY: usize = 32;
const RECEIVE_QUEUES: u16 = 0x41;
const TRANSMIT_QUEUES: u16 = 0x42;
const LIGHT: u16 = 0x61;
/// The most queues that a card has.
const QUEUES_MOST: u32 = 1536;

/// The bits that say that an address answered is one.
const OWN_ADDRESS: u32 = 0x10;

/// What is told of a VSI: how long it is, of which the driver writes the
/// first 96 bytes, and where it has what.
const VSI: usize = 128;
/// Which sections are told: its VLANs, and its queues.
const VSI_VLANS: u16 = 0x0004;
const VSI_QUEUES: u16 = 0x0040;
/// Every VLAN's frames, tagged and not, whose tags are left in them.
const VSI_VLAN_FLAGS: usize = 12;
const EVERY_VLAN: u8 = 0x03 | 0x18;
/// Its queues follow each other from the first; how many there are, as a
/// power of two from bit 9.
const VSI_MAPPING: usize = 28;
const VSI_FIRST_QUEUE: usize = 30;
const VSI_CLASS: usize = 62;
const CLASS_QUEUES_SHIFT: u32 = 9;
/// The queue set that its transmit queues are to join, and its counters.
const VSI_QUEUE_SET: usize = 96;
const VSI_COUNTERS: usize = 112;
/// That a VSI's number in a command is one.
const VALID: u32 = 1 << 15;

/// How an address is matched: exactly, whatever the VLAN; and in the command
/// that removes it.
const ADD_EXACT: u16 = 0x0001 | 0x0004;
const REMOVE_EXACT: u8 = 0x01;
const REMOVE_ANY_VLAN: u8 = 0x08;

/// What else a VSI takes: every unicast, multicast and broadcast frame, the
/// frames that nobody else takes, and those of every VLAN; and that it does
/// not take what the card itself sends.
const EVERY_UNICAST: u32 = 0x01;
const EVERY_MULTICAST: u32 = 0x02;
const BROADCAST: u32 = 0x04;
const THE_REST: u32 = 0x08;
const OF_EVERY_VLAN: u32 = 0x10;
const NOT_SENT_HERE: u32 = 0x8000;

/// A filter on what is sent, whatever its address, that drops it.
const DROP_SENT: u32 = 0x0001 | 0x0002 | 0x0008;
/// Ethernet's pause frames.
const PAUSE_FRAMES: u32 = 0x8808;

/// The longest frame the MAC is told to take, with its check sequence, which
/// it is to add; and how long before a pause ends it asks for another.
pub const LONGEST: u32 = 9_728;
const ADD_CRC: u32 = 0x04 << 16;
const PAUSE_REFRESH: u32 = 0x7fff << 16;

/// What the PHY can do and does: the bytes answered; that what it does at
/// the start is wanted; and in the answer that its link is enabled.
const PHY: usize = 0x218;
const AT_START: u32 = 0x0002;
const LINK_ENABLED: u8 = 0x08;
/// Changes the PHY's settings in one go.
const ATOMIC: u8 = 0x20;
/// What of its settings for forward error correction is told back.
const FEC: u8 = 0x1f;
/// Negotiates the link again, and enables it.
const RESTART: u32 = 0x02 | 0x04;
/// Before this version the link had to be started anew by the driver, some
/// time after a reset.
const STARTS_LINK: (u16, u16) = (4, 33);
const LINK_US: u32 = 75_000;

/// Which of the link's events there are none of: all but that it came up or
/// went down, that a module was taken out, and that one is not qualified.
const NO_EVENTS_OF: u32 = 0x3ff & !(0x0002 | 0x0004 | 0x0100);
/// That the next event is wanted.
const TELL: u32 = 0x3;
/// What is told of the link: that it is up, that a module or cable is there,
/// and that the NVM has it as qualified.
const LINK_UP: u8 = 0x01;
const PRESENT: u8 = 0x40;
const QUALIFIED: u8 = 0x80;

/// A module's memory, as a PHY's registers; and that its page stays as it is.
const MODULE: u32 = 2;
const SAME_PAGE: u32 = 0x01 << 16;

/// The NVM, as a resource that is read; where in its copy the version is; and
/// how long a word takes.
const NVM: u32 = 1 | (1 << 16);
const NVM_VERSION: u32 = 0x18;
const LAST: u32 = 1;
const NVM_US: u32 = 10_000;
const NVM_STEP_US: u32 = 5;

/// What the function has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// How many queues it receives and sends with.
    pub receive: u32,
    pub transmit: u32,
    /// The number on the card of its first queue.
    pub first: u32,
    /// The pins that are lights, a bit for each.
    pub lights: u32,
}

/// The function's place in the card's switch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Vsi {
    /// What commands name it by.
    pub seid: u16,
    /// What the hash's commands name it by.
    pub number: u16,
    /// The queue set of its transmit queues.
    pub queue_set: u16,
    /// Which counters it has.
    pub counters: u16,
}

/// What the firmware says of the port.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Port {
    pub link: Link,
    /// The kind of wire, as in [`super::jack`]'s table.
    pub kind: u8,
    /// Whether there is a module or a cable.
    pub present: bool,
    /// Whether the NVM lets it be used.
    pub qualified: bool,
}

/// What its PHY can do, or does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Phy {
    /// The kinds of wire, a bit for each, the later ones in a byte.
    kinds: u32,
    more_kinds: u8,
    speeds: u8,
    abilities: u8,
    eee: u16,
    eeer: u32,
    low_power: u8,
    fec: u8,
}

/// The firmware of a function's card.
pub struct Firmware {
    pub admin: Admin,
    regs: Mmio,
    chip: Chip,
    /// The versions of its commands and of itself.
    api: (u16, u16),
    release: (u16, u16),
}

impl Firmware {
    /// Sets the admin queue up, on a function that was reset, and waits for
    /// the firmware to answer.
    pub fn new(
        regs: &Mmio,
        chip: Chip,
        alloc: &mut dyn FnMut(usize) -> Option<Dma>,
        delay: &mut Delay<'_>,
    ) -> Result<Firmware, Error> {
        let mut admin = Admin::new(regs, alloc)?;
        let mut tries = 0;
        let [_, _, release, api] = loop {
            tries += 1;
            match admin.run(command::GET_VERSION, [0; 4], delay) {
                Ok(versions) => break versions,
                Err(why) if tries == FIRST_TRIES => return Err(why.of("its firmware's version")),
                Err(_) => {}
            }
            delay(FIRST_US);
        };
        let pair = |word: u32| (word as u16, (word >> 16) as u16);
        let (release, mut api) = (pair(release), pair(api));
        // Which says so of itself wrongly.
        if api == (1, 1) && release >= (4, 2) {
            api.1 = 2;
        }
        if api.0 != API {
            return Err(Error::Unsupported("its firmware's commands"));
        }
        Ok(Firmware { admin, regs: regs.clone(), chip, api, release })
    }

    /// Whose firmware it is.
    pub fn chip(&self) -> Chip {
        self.chip
    }

    /// Whether its commands are of this version or later: one for the
    /// X710's, and one for the X722's.
    fn since(&self, x710: u16, x722: u16) -> bool {
        self.api.1 >= if self.chip == Chip::X722 { x722 } else { x710 }
    }

    /// Gives `command` again for as long as the firmware wants that.
    fn insist(
        &mut self,
        command: u16,
        parameters: [u32; 4],
        delay: &mut Delay<'_>,
    ) -> Result<[u32; 4], Failure> {
        let mut answer = Err(Failure::Refused(EAGAIN));
        for _ in 0..TRIES {
            answer = self.admin.run(command, parameters, delay);
            if answer != Err(Failure::Refused(EAGAIN)) {
                break;
            }
            delay(AGAIN_US);
        }
        answer
    }

    /// Has the card take descriptors as a system gives them, by the dozen,
    /// not as a boot loader does.
    pub fn leave_pxe_mode(&mut self, delay: &mut Delay<'_>) {
        // It says no if it is in no such mode.
        let _ = self.admin.run(command::CLEAR_PXE_MODE, [2, 0, 0, 0], delay);
        self.regs.write32(reg::GLLAN_RCTL_0, 1);
    }

    /// What the function has.
    pub fn capabilities(&mut self, delay: &mut Delay<'_>) -> Result<Capabilities, Error> {
        const WHAT: &str = "what the card has";
        let [_, count, ..] = self
            .admin
            .ask(command::LIST_CAPABILITIES, [0; 2], BUFFER, delay)
            .map_err(|why| why.of(WHAT))?;
        let answer = self.admin.answer();
        let mut has = Capabilities::default();
        for at in (0..BUFFER).step_by(CAPABILITY).take(count as usize) {
            let [number, first] = [at + 4, at + 12].map(|at| answer.word(at));
            match answer.half(at) {
                RECEIVE_QUEUES => has.receive = number.min(QUEUES_MOST),
                TRANSMIT_QUEUES => (has.transmit, has.first) = (number.min(QUEUES_MOST), first),
                LIGHT => has.lights |= 1u32.checked_shl(first).unwrap_or(0),
                _ => {}
            }
        }
        let is_sound = has.receive > 0 && has.transmit > 0 && has.first < QUEUES_MOST;
        is_sound.then_some(has).ok_or(Error::Device(WHAT))
    }

    /// The function's own address, if the NVM has one.
    pub fn address(&mut self, delay: &mut Delay<'_>) -> Option<[u8; 6]> {
        let [valid, ..] = self.admin.ask(command::READ_ADDRESS, [0; 2], 24, delay).ok()?;
        let mut address = [0; 6];
        self.admin.answer().copy(0, &mut address);
        (valid & OWN_ADDRESS != 0 && radix_nic::usable_mac(address)).then_some(address)
    }

    /// Has the firmware's own LLDP agent stop, where it can be told to: it
    /// keeps the LLDP frames that come from the kernel, and does what a
    /// switch asks for in them.
    pub fn stop_lldp(&mut self, delay: &mut Delay<'_>) {
        if self.since(7, 6) || self.release < (4, 3) {
            // It says no if it runs none.
            let _ = self.admin.run(command::STOP_LLDP, [1, 0, 0, 0], delay);
        }
    }

    /// Whether the registers of the receive filters are the firmware's, which
    /// reads and writes them for the driver.
    fn owns_filters(&self) -> bool {
        self.chip != Chip::X722 && self.api.1 >= 5
    }

    /// Sets the bits `bits` of register `at` of the receive filters.
    pub fn set_filter_bits(&mut self, at: usize, bits: u32, delay: &mut Delay<'_>) {
        let by_firmware = self.owns_filters() && {
            let read = self.insist(command::READ_REGISTER, [0, at as u32, 0, 0], delay);
            read.is_ok_and(|[_, _, _, value]| {
                let write = [0, at as u32, 0, value | bits];
                self.insist(command::WRITE_REGISTER, write, delay).is_ok()
            })
        };
        if !by_firmware {
            self.regs.write32(at, self.regs.read32(at) | bits);
        }
    }

    /// Finds the function's VSI, and gives it `queues` queues, the function's
    /// first, and the frames of every VLAN.
    pub fn vsi(&mut self, queues: usize, delay: &mut Delay<'_>) -> Result<Vsi, Error> {
        const WHAT: &str = "its place in the card's switch";
        let failed = |why: Failure| why.of(WHAT);
        self.admin.ask(command::GET_SWITCH, [0; 2], BUFFER, delay).map_err(failed)?;
        // After a head of 16 bytes, the first element is the function's VSI.
        let answer = self.admin.answer();
        if answer.half(0) == 0 {
            return Err(Error::Device(WHAT));
        }
        let seid = answer.half(16 + 2);
        let [names, ..] =
            self.admin.ask(command::GET_VSI, [seid.into(), 0], VSI, delay).map_err(failed)?;
        let mut vsi = [0; VSI];
        let answer = self.admin.answer();
        answer.copy(0, &mut vsi);
        let (queue_set, counters) = (answer.half(VSI_QUEUE_SET), answer.half(VSI_COUNTERS));
        let mut tell = |at: usize, half: u16| vsi[at..at + 2].copy_from_slice(&half.to_le_bytes());
        tell(0, VSI_VLANS | VSI_QUEUES);
        tell(VSI_MAPPING, 0);
        tell(VSI_FIRST_QUEUE, 0);
        let power = queues.next_power_of_two().trailing_zeros();
        tell(VSI_CLASS, (power << CLASS_QUEUES_SHIFT) as u16);
        vsi[VSI_VLAN_FLAGS] = EVERY_VLAN;
        self.admin.give(command::UPDATE_VSI, [seid.into(), 0], &vsi, delay).map_err(failed)?;
        Ok(Vsi { seid, number: (names >> 16) as u16, queue_set, counters })
    }

    /// Has the VSI `seid` take the frames for `address`, of any VLAN.
    pub fn add_address(
        &mut self,
        seid: u16,
        address: [u8; 6],
        delay: &mut Delay<'_>,
    ) -> Result<(), Failure> {
        let mut filter = [0; 16];
        filter[..6].copy_from_slice(&address);
        filter[8..10].copy_from_slice(&ADD_EXACT.to_le_bytes());
        self.filter(command::ADD_ADDRESS, seid, &filter, delay)
    }

    /// Has the VSI `seid` take them no longer.
    pub fn remove_address(
        &mut self,
        seid: u16,
        address: [u8; 6],
        delay: &mut Delay<'_>,
    ) -> Result<(), Failure> {
        self.remove_filter(seid, address, REMOVE_EXACT | REMOVE_ANY_VLAN, delay)
    }

    fn remove_filter(
        &mut self,
        seid: u16,
        address: [u8; 6],
        flags: u8,
        delay: &mut Delay<'_>,
    ) -> Result<(), Failure> {
        let mut filter = [0; 16];
        filter[..6].copy_from_slice(&address);
        filter[8] = flags;
        self.filter(command::REMOVE_ADDRESS, seid, &filter, delay)
    }

    fn filter(
        &mut self,
        command: u16,
        seid: u16,
        filter: &[u8; 16],
        delay: &mut Delay<'_>,
    ) -> Result<(), Failure> {
        // One filter, for this VSI.
        let parameters = [1 | ((u32::from(seid) | VALID) << 16), 0];
        self.admin.give(command, parameters, filter, delay).map(|_| ())
    }

    /// Has the VSI `seid` take what every card does: frames for its `own`
    /// address, and every broadcast and multicast one; and send no pause
    /// frames but the MAC's own, which could stop the network.
    pub fn take_usual(
        &mut self,
        seid: u16,
        own: [u8; 6],
        delay: &mut Delay<'_>,
    ) -> Result<(), Error> {
        // The filters that the firmware has put there: without a VLAN's tag,
        // and with any.
        for flags in [REMOVE_EXACT, REMOVE_EXACT | REMOVE_ANY_VLAN] {
            let _ = self.remove_filter(seid, own, flags, delay);
        }
        self.add_address(seid, own, delay).map_err(|why| why.of("taking its address"))?;
        let every = BROADCAST | EVERY_MULTICAST | OF_EVERY_VLAN;
        self.set_promiscuous(seid, every, every, delay)
            .map_err(|why| why.of("taking broadcasts"))?;
        // Bytes 6 to 11: the type of frame, the flags, and the VSI.
        let filter = [0, PAUSE_FRAMES << 16, DROP_SENT | (u32::from(seid) << 16), 0];
        let _ = self.admin.run(command::ADD_CONTROL_FILTER, filter, delay);
        Ok(())
    }

    /// Has the VSI `seid` take every frame, or no longer.
    pub fn take_all(&mut self, seid: u16, all: bool, delay: &mut Delay<'_>) -> Result<(), Failure> {
        // Before it could be told not to take what the card sends too, it
        // takes what no one else does.
        let what = if self.api.1 >= 5 { EVERY_UNICAST | NOT_SENT_HERE } else { THE_REST };
        self.set_promiscuous(seid, if all { what } else { 0 }, what, delay)
    }

    /// Sets those of the bits `told` that are in `on`, and clears the others
    /// of them.
    fn set_promiscuous(
        &mut self,
        seid: u16,
        on: u32,
        told: u32,
        delay: &mut Delay<'_>,
    ) -> Result<(), Failure> {
        let parameters = [on | (told << 16), seid.into(), 0, 0];
        self.admin.run(command::SET_PROMISCUOUS, parameters, delay).map(|_| ())
    }

    /// Has the MAC take frames of up to [`LONGEST`], and add their check
    /// sequences: a boot loader may have told it otherwise.
    pub fn set_mac(&mut self, delay: &mut Delay<'_>) -> Result<(), Error> {
        let parameters = [LONGEST | ADD_CRC, PAUSE_REFRESH, 0, 0];
        let told = self.admin.run(command::SET_MAC, parameters, delay);
        told.map(|_| ()).map_err(|why| why.of("setting its MAC"))
    }

    /// Has the X722 hash with the key of `spread`, over the `table` that it
    /// then looks in, for the VSI numbered `number`. (The X710's are
    /// registers.)
    pub fn set_hash(
        &mut self,
        number: u16,
        spread: Spread,
        table: usize,
        delay: &mut Delay<'_>,
    ) -> Result<(), Error> {
        let vsi = u32::from(number) | VALID;
        // The key, and 12 bytes more for what is not used here.
        let mut key = [0; 52];
        for (bytes, word) in key.chunks_mut(4).zip(spread.key()) {
            bytes.copy_from_slice(&word.to_le_bytes());
        }
        let failed = |why: Failure| why.of("spreading what it receives");
        self.admin.give(command::SET_HASH_KEY, [vsi, 0], &key, delay).map_err(failed)?;
        let mut entries = [0; 512];
        for (bytes, word) in entries.chunks_mut(4).zip(spread.table(table)) {
            bytes.copy_from_slice(&word.to_le_bytes());
        }
        // The function's table, not one that the VSI has for itself.
        let function = 1 << 16;
        self.admin
            .give(command::SET_HASH_TABLE, [vsi | function, 0], &entries[..table], delay)
            .map_err(failed)?;
        Ok(())
    }

    /// What the PHY can do, or, `at_start`, does when it is first set up.
    fn phy(&mut self, at_start: bool, delay: &mut Delay<'_>) -> Result<Phy, Failure> {
        let parameters = [if at_start { AT_START } else { 0 }, 0];
        let mut asked = Err(Failure::Refused(EAGAIN));
        for _ in 0..PHY_TRIES {
            asked = self.admin.ask(command::GET_PHY, parameters, PHY, delay);
            if asked != Err(Failure::Refused(EAGAIN)) {
                break;
            }
            delay(AGAIN_US);
        }
        asked?;
        let answer = self.admin.answer();
        Ok(Phy {
            kinds: answer.word(0),
            speeds: answer.byte(4),
            abilities: answer.byte(5),
            eee: answer.half(6),
            eeer: answer.word(8),
            low_power: answer.byte(12),
            more_kinds: answer.byte(13),
            fec: answer.byte(14),
        })
    }

    /// Sees to it that the port's link comes up, and says so when it changes:
    /// its fastest speed, in megabits a second. A link that is up, or on its
    /// way, is left alone.
    pub fn start_link(&mut self, delay: &mut Delay<'_>) -> u32 {
        let _ = self.admin.run(command::SET_LINK_EVENTS, [0, 0, NO_EVENTS_OF, 0], delay);
        // One that does not answer to this yet may still come up.
        let Ok(usual) = self.phy(true, delay) else { return 0 };
        let Ok(now) = self.phy(false, delay) else { return fastest(usual.speeds) };
        // Another system may have left the port without any kind of wire, to
        // have its link down.
        let is_dumb = (now.kinds, now.more_kinds) == (0, 0);
        if is_dumb {
            let first = u32::from(usual.speeds)
                | (u32::from(usual.abilities | ATOMIC) << 8)
                | (u32::from(usual.eee) << 16);
            let last = u32::from(usual.low_power)
                | (u32::from(usual.more_kinds) << 8)
                | (u32::from(usual.fec & FEC) << 16);
            let parameters = [usual.kinds, first, usual.eeer, last];
            let _ = self.admin.run(command::SET_PHY, parameters, delay);
        }
        let is_old = self.release < STARTS_LINK;
        if is_old {
            delay(LINK_US);
        }
        if is_dumb || is_old || now.abilities & LINK_ENABLED == 0 {
            let _ = self.admin.run(command::RESTART_LINK, [RESTART, 0, 0, 0], delay);
        }
        fastest(usual.speeds)
    }

    /// What the port has now, whose next change the firmware then tells of.
    pub fn port(&mut self, delay: &mut Delay<'_>) -> Result<Port, Failure> {
        let [first, second, ..] = self.admin.run(command::GET_LINK, [TELL, 0, 0, 0], delay)?;
        let ([_, _, kind, speed], [info, negotiated, ..]) =
            (first.to_le_bytes(), second.to_le_bytes());
        let up = info & LINK_UP != 0;
        // It is full duplex at every speed.
        let link =
            if up { Link { up, mbps: fastest(speed), full_duplex: true } } else { Link::default() };
        let (present, qualified) = (info & PRESENT != 0, negotiated & QUALIFIED != 0);
        Ok(Port { link, kind, present, qualified })
    }

    /// Whether it reads a module's memory.
    pub fn reads_modules(&self) -> bool {
        self.since(7, 9)
    }

    /// Reads the byte at `offset` of a module's memory: at `place`, which is
    /// where on its wires, or, for a QSFP one, which page is to be there.
    /// `None` if nothing answers.
    pub fn module_byte(
        &mut self,
        place: Place,
        offset: u8,
        delay: &mut Delay<'_>,
    ) -> Result<Option<u8>, Failure> {
        let place = match place {
            Place::Address(address) => (u32::from(address) << 9) | SAME_PAGE,
            Place::Page(page) => u32::from(page) << 8,
        };
        let parameters = [MODULE | place, offset.into(), 0, 0];
        match self.admin.run(command::READ_PHY_REGISTER, parameters, delay) {
            Ok([_, _, value, _]) => Ok(Some(value as u8)),
            Err(Failure::Refused(EIO)) => Ok(None),
            Err(why) => Err(why),
        }
    }

    /// The version of the card's NVM, which its makers call the firmware's.
    pub fn nvm_version(&mut self, delay: &mut Delay<'_>) -> Option<FirmwareVersion> {
        // Read by one at a time, from this version on.
        let is_shared = self.since(5, 0);
        if is_shared {
            self.admin.run(command::REQUEST_RESOURCE, [NVM, 0, 0, 0], delay).ok()?;
        }
        let word = if self.chip == Chip::X722 {
            // Two bytes, by their place in bytes.
            let parameters = [LAST | (2 << 16), 2 * NVM_VERSION];
            let read = self.admin.ask(command::READ_NVM, parameters, 2, delay);
            read.ok().map(|_| self.admin.answer().half(0))
        } else {
            self.nvm_word(delay)
        };
        if is_shared {
            let _ = self.admin.run(command::RELEASE_RESOURCE, [NVM & 0xffff, 0, 0, 0], delay);
        }
        // Bits 8 to 11 are always 0.
        word.map(|word| FirmwareVersion { major: (word >> 12) as u8, minor: word as u8 })
    }

    fn nvm_word(&self, delay: &mut Delay<'_>) -> Option<u16> {
        let is_done = || self.regs.read32(reg::GLNVM_SRCTL) & reg::NVM_DONE != 0;
        let ready = wait_for(delay, NVM_US, NVM_STEP_US, is_done);
        let read = (NVM_VERSION << reg::NVM_ADDRESS_SHIFT) | reg::NVM_START;
        self.regs.write32(reg::GLNVM_SRCTL, read);
        device_barrier();
        (ready && wait_for(delay, NVM_US, NVM_STEP_US, is_done))
            .then(|| (self.regs.read32(reg::GLNVM_SRDATA) >> 16) as u16)
    }
}

/// Where a byte of a module's memory is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// At this address on an SFP module's two wires.
    Address(u8),
    /// In a QSFP module's memory with this page.
    Page(u8),
}

/// The fastest of the link's `speeds`, a bit for each, in megabits a second:
/// 0 for none.
fn fastest(speeds: u8) -> u32 {
    const MBPS: [u32; 8] = [2_500, 100, 1_000, 10_000, 40_000, 20_000, 25_000, 5_000];
    let has = |bit: usize| speeds & (1 << bit) != 0;
    (0..8).filter(|&bit| has(bit)).map(|bit| MBPS[bit]).max().unwrap_or(0)
}
