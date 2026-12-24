// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The i40e driver against a simulated X710 and X722: their queues
//! ([`card`]) and their firmware ([`firmware`]). Lanes, long frames and
//! packets that the card cuts are tried with the other families' in
//! [`super::lanes`].

pub mod card;
pub mod firmware;

use std::sync::Arc;
use std::vec::Vec;

use radix_nic::{
    Error, Errors, Filtered, FirmwareVersion, Jack as _, LARGE, Light, Link, Nic, Receive, Spread,
    Work,
};

use self::card::{
    ATQLEN, Card, GL_FWSTS, GLGEN_RSTAT, PF_MDET_TX, PFGEN_CTRL, PORT, QRX_ENA, QTX_ENA,
};
use self::firmware::{COUNTERS, MAC, PRESENT, Phy, QUALIFIED, UP};
use super::igb::{FALLBACK, frame};
use super::lanes::packet;
use super::{macs, no_delay, with_resources};
use crate::i40e::{self, Chip, Jack, Mac, Socket};
use crate::jack::UNANSWERED;
use crate::rings::Format;
use crate::{Interrupt, Kind, Lane, identify};

const PFQF_CTL_0: u32 = 0x1c_0ac0;
const PFQF_HENA: u32 = 0x24_5900;
const GLGEN_GPIO_CTL: usize = 0x08_8100;
const GLPRT_CRCERRS: usize = 0x30_0080;
const GLPRT_RDPC: usize = 0x30_0600;
const GLV_RDPC: usize = 0x31_0000;

const SFP: Mac = Mac { chip: Chip::X710, socket: Socket::Sfp, phy_has_lights: false };

type Started = Result<(i40e::Card, Jack), Error>;

/// Starts `card`, whose ports are `mac`'s, its lanes given to `give`.
pub fn start_as(
    card: &Arc<Card>,
    mac: Mac,
    interrupt: Interrupt,
    give: &mut dyn FnMut(Lane) -> bool,
) -> Started {
    let mut jack = None;
    let mut keep = |its| jack.replace(its).is_none();
    let started = with_resources(give, |resources| {
        i40e::start("test", mac, card.regs(), interrupt, FALLBACK, resources, &mut keep)
    });
    started.map(|card| (card, jack.expect("a card that runs has its jack")))
}

fn start(card: &Arc<Card>) -> Started {
    start_as(card, SFP, Interrupt::Msi, &mut |_| false)
}

fn running() -> (Arc<Card>, i40e::Card, Jack) {
    let card = Card::new(Chip::X710);
    let (nic, jack) = start(&card).unwrap();
    (card, nic, jack)
}

#[test]
fn the_whole_family_is_known() {
    let mac = |device: u16| match identify(0x8086, device).map(|model| model.kind) {
        Some(Kind::I40e(mac)) => Some((mac.chip, mac.socket)),
        _ => None,
    };
    assert_eq!(mac(0x1572), Some((Chip::X710, Socket::Sfp)));
    assert_eq!(mac(0x1583), Some((Chip::X710, Socket::Qsfp)));
    assert_eq!(mac(0x158b), Some((Chip::X710, Socket::Sfp)));
    assert_eq!(mac(0x15ff), Some((Chip::X710Tl, Socket::Copper)));
    assert_eq!(mac(0x37d2), Some((Chip::X722, Socket::Copper)));
    // Functions given to a virtual machine are another driver's.
    assert_eq!((mac(0x154c), mac(0x1571)), (None, None));
}

#[test]
fn a_card_is_set_up_by_its_firmware() {
    let (card, nic, _jack) = running();
    let info = nic.info();
    assert_eq!((info.model, info.mac), ("test", MAC));
    assert_eq!((info.receive_slots, info.transmit_slots), (511, 511));
    assert_eq!(nic.fastest(), 10_000);
    let version = nic.firmware().unwrap();
    assert_eq!(
        (version, std::format!("{version}").as_str()),
        (FirmwareVersion { major: 9, minor: 0x53 }, "9.53")
    );
    card.with(|state| {
        let firmware = &state.firmware;
        assert_eq!(state.resets, 1);
        // Its VLANs' frames, tags and all; and the first of its queues.
        assert_eq!(firmware.vsi[..2], [0x44, 0]);
        assert_eq!((firmware.vsi[12], &firmware.vsi[28..32]), (0x1b, &[0; 4][..]));
        assert_eq!(firmware.vsi[62..64], [0, 0], "one");
        // Its address in any VLAN, broadcasts and multicasts.
        assert_eq!((firmware.addresses.as_slice(), firmware.untagged), (&[MAC][..], None));
        assert_eq!(firmware.promiscuous, 0x16);
        assert_eq!(firmware.longest, 9_728);
        // The filters' registers are the firmware's to write.
        assert_eq!(firmware.written, [(PFQF_CTL_0, 0x000d_0000)]);
        assert!(firmware.was_given(0x0110) && firmware.was_given(0x0a05));
        // A link that is on its way is left alone, and its changes told.
        assert_eq!((firmware.link_restarts, firmware.untold), (0, 0x3ff & !0x106));
    });
}

#[test]
fn a_card_without_an_address_is_given_one() {
    let card = Card::new(Chip::X710);
    card.with(|state| (state.firmware.address, state.firmware.untagged) = (None, None));
    let (nic, _jack) = start(&card).unwrap();
    assert_eq!(nic.info().mac, FALLBACK);
    assert_eq!(card.with(|state| state.firmware.addresses.clone()), [FALLBACK]);
}

#[test]
fn frames_go_both_ways_with_one_vector_or_none() {
    for interrupt in [Interrupt::Msi, Interrupt::Polled] {
        let card = Card::new(Chip::X710);
        let (mut nic, _jack) = start_as(&card, SFP, interrupt, &mut |_| false).unwrap();
        let raised = |expected: &[u32]| {
            let expected = if interrupt == Interrupt::Msi { expected } else { &[] };
            assert_eq!(card.raised(), expected);
        };
        assert_eq!(card.writes_back(), interrupt == Interrupt::Polled);
        let mut into = std::vec![0; LARGE];
        for n in 0..1_200 {
            assert!(card.deliver_to(0, &frame(n), 0) && card.deliver_to(0, &frame(n + 1), 0));
            raised(&[0]);
            for n in [n, n + 1] {
                let len = nic.receive(&mut into).unwrap();
                assert_eq!(into[..len], frame(n));
            }
            assert_eq!(nic.receive(&mut into), None);
            raised(&[0]);
            assert_eq!(nic.receive(&mut into), None);
            raised(&[]);
            assert!(nic.can_send() && nic.send(&frame(n)));
            nic.flush();
            raised(&[0]);
            assert_eq!(card.sent(), [frame(n)]);
            assert_eq!(nic.receive(&mut into), None);
            raised(&[]);
        }
        assert_eq!(nic.dropped(), 0);
        assert!(!nic.failed());
    }
}

#[test]
fn nothing_that_the_card_calls_malicious_is_asked_of_it() {
    let (card, mut nic, _jack) = running();
    // Frames shorter than it sends are longer by zeros.
    for len in 14..=18 {
        assert!(nic.send(&std::vec![7; len]));
        nic.flush();
        let mut expected = std::vec![7; len];
        expected.resize(len.max(17), 0);
        assert_eq!(card.sent(), [expected]);
    }
    assert!(!nic.send(&[7; 13]));
    // A packet cut into the smallest pieces there may be, and into fewer.
    for (cut, piece) in [(64, 64), (1, 64), (65, 65)] {
        let (packet, ip) = packet(false, false, true, 200);
        assert!(nic.send_with(&packet, Work::of(&packet, ip, cut).unwrap()));
        nic.flush();
        let sent = card.sent();
        assert_eq!(sent[0].len(), 66 + piece, "{cut}");
        assert_eq!(sent.iter().map(|frame| frame.len() - 66).sum::<usize>(), 200);
    }
}

#[test]
fn each_packet_that_is_cut_has_a_context_and_no_other() {
    let (card, mut nic, _jack) = running();
    let mut send = |len: usize| {
        let (packet, ip) = packet(false, false, true, len);
        assert!(nic.send_with(&packet, Work::of(&packet, ip, 1400).unwrap()));
        nic.flush();
        card.with(|state| state.contexts)
    };
    assert_eq!([send(100), send(1400), send(1401), send(5000), send(9)], [0, 0, 1, 2, 2]);
}

#[test]
fn the_cards_word_is_taken_for_packets_it_looked_at() {
    const DONE: u64 = 0x3;
    const LOOKED: u64 = 1 << 3;
    let word = |kind: u64, status: u64| DONE | status | (kind << 30) | (60 << 38);
    let checked = |word| Format::I40e.received(word).unwrap().checked;
    for kind in [24, 26, 90, 92] {
        assert!(checked(word(kind, LOOKED)), "UDP or TCP");
        assert!(!checked(word(kind, 0)), "not looked at");
        for error in [15, 22, 23, 24] {
            assert!(!checked(word(kind, LOOKED | (1 << error))), "bit {error}");
        }
    }
    for kind in [0, 11, 22, 23, 27, 28, 88, 89, 255] {
        assert!(!checked(word(kind, LOOKED)), "{kind}: a fragment, or something else");
    }
    let received = Format::I40e.received(word(26, LOOKED)).unwrap();
    assert_eq!((received.len, received.ends, received.damaged), (60, true, false));
    for error in [19, 25] {
        assert!(Format::I40e.received(word(26, 1 << error)).unwrap().damaged);
    }
    assert_eq!(Format::I40e.received(word(26, LOOKED) & !1), None);
}

#[test]
fn the_jack_tells_of_the_link() {
    let (card, mut nic, mut jack) = running();
    assert_eq!(nic.link(), Link::default(), "until its jack has looked");
    assert!(jack.tends() && !jack.has_news());
    let up = Link { up: true, mbps: 10_000, full_duplex: true };
    let (link, _) = jack.tend(&mut no_delay);
    assert_eq!(link, Some(up));
    nic.set_link(up);
    assert_eq!(nic.link(), up);
    // Many times round the ring of events, of which each is told once.
    for _ in 0..40 {
        for (port, expected) in [(PRESENT, Link::default()), (UP | PRESENT, up)] {
            card.with(|state| state.port_has(port | QUALIFIED));
            assert!(jack.has_news());
            assert_eq!(jack.tend(&mut no_delay).0, Some(expected));
            assert!(!jack.has_news());
        }
    }
    for (speed, mbps) in [(0x04, 1_000), (0x10, 40_000), (0x40, 25_000), (0x80, 5_000), (0, 0)] {
        card.with(|state| state.firmware.speed = speed);
        assert_eq!(jack.tend(&mut no_delay).0.unwrap().mbps, mbps);
    }
}

/// A module's memory with its maker and part from `at` on.
fn module(at: usize) -> [u8; 256] {
    let mut memory: [u8; 256] = core::array::from_fn(|n| n as u8);
    memory[at..at + 16].copy_from_slice(b"Some Maker      ");
    memory[at + 20..at + 36].copy_from_slice(b"PART-1          ");
    memory
}

#[test]
fn a_module_is_read_and_told_of() {
    let (card, _nic, mut jack) = running();
    assert!(jack.is_cage());
    let more: [u8; 256] = core::array::from_fn(|n| 255 - n as u8);
    card.with(|state| state.firmware.module = Some([module(20), more]));
    assert_eq!(jack.tend(&mut no_delay).1, None, "it may not be known yet");
    let found = jack.tend(&mut no_delay).1.unwrap();
    assert_eq!((found.kind, found.trouble), ("10GBASE-SR", None));
    assert_eq!((&found.vendor, &found.part), (b"Some Maker      ", b"PART-1          "));
    assert_eq!(jack.tend(&mut no_delay).1, None, "once");
    let mut out = [0; 3];
    assert_eq!(jack.read(0x50, 253, &mut out, &mut no_delay), Ok(true));
    assert_eq!(out, [253, 254, 255]);
    assert_eq!(jack.read(0x51, 96, &mut out, &mut no_delay), Ok(true));
    assert_eq!(out, [159, 158, 157]);
    // One that is taken out, and another that the NVM does not let in.
    card.with(|state| state.port_has(0));
    assert_eq!(jack.tend(&mut no_delay).1, None);
    assert_eq!(jack.read(0x50, 0, &mut out, &mut no_delay), Ok(false));
    card.with(|state| (state.firmware.kind, state.firmware.port) = (0xfe, PRESENT));
    assert_eq!(jack.tend(&mut no_delay).1, None);
    let found = jack.tend(&mut no_delay).1.unwrap();
    assert_eq!(found.trouble, Some("the card's NVM does not let it be used"));
}

#[test]
fn a_qsfp_modules_pages_are_read() {
    let card = Card::new(Chip::X710);
    let mac = Mac { socket: Socket::Qsfp, ..SFP };
    let (_nic, mut jack) = start_as(&card, mac, Interrupt::Msi, &mut |_| false).unwrap();
    let third: [u8; 256] = [3; 256];
    card.with(|state| {
        state.firmware.module = Some([module(148), third]);
        state.firmware.kind = 0x19;
    });
    let found = [jack.tend(&mut no_delay).1, jack.tend(&mut no_delay).1][1].unwrap();
    assert_eq!((found.kind, &found.part), ("40GBASE-SR4", b"PART-1          "));
    let mut out = [0; 2];
    jack.turn(3, &mut no_delay).unwrap();
    assert_eq!(jack.read(0x50, 127, &mut out, &mut no_delay), Ok(true));
    assert_eq!(out, [127, 3]);
    jack.turn(0, &mut no_delay).unwrap();
    assert_eq!(jack.read(0x50, 127, &mut out, &mut no_delay), Ok(true));
    assert_eq!(out, [127, 128]);
    assert_eq!(jack.read(0x51, 0, &mut out, &mut no_delay), Ok(false), "it has one address");
}

#[test]
fn a_copper_jack_is_no_cage() {
    let card = Card::new(Chip::X710Tl);
    let mac = Mac { chip: Chip::X710Tl, socket: Socket::Copper, phy_has_lights: false };
    let (_nic, mut jack) = start_as(&card, mac, Interrupt::Msi, &mut |_| false).unwrap();
    assert!(!jack.is_cage());
    let read = jack.read(0x50, 0, &mut [0], &mut no_delay);
    assert_eq!(read, Err(Error::Unsupported("modules")));
    assert!((0..3).all(|_| jack.tend(&mut no_delay).1.is_none()));
}

#[test]
fn the_ports_own_light_is_told_and_put_back() {
    let card = Card::new(Chip::X710);
    // The capabilities have pins 22 and 25 as lights: port 0's, and ours,
    // which blinks as frames go by. Pin 24 is no light.
    let usual = PORT | (1 << 7) | (1 << 11) | (0xc << 12) | (1 << 19);
    let pin = |number: usize| GLGEN_GPIO_CTL + 4 * number;
    card.set(pin(22), 1 << 7);
    card.set(pin(24), PORT);
    card.set(pin(25), usual);
    let (_nic, mut jack) = start(&card).unwrap();
    for (light, expected) in [
        (Light::On, PORT | (1 << 7) | (0xf << 12) | (1 << 19)),
        (Light::Off, PORT | (1 << 7) | (1 << 19)),
        (Light::Usual, usual),
    ] {
        jack.light(light).unwrap();
        assert_eq!(card.reg(pin(25)), expected);
    }
    assert_eq!((card.reg(pin(22)), card.reg(pin(24))), (1 << 7, PORT));
    let mac = Mac { phy_has_lights: true, socket: Socket::Copper, ..SFP };
    let (_nic, mut jack) = start_as(&card, mac, Interrupt::Msi, &mut |_| false).unwrap();
    assert_eq!(jack.light(Light::On), Err(Error::Unsupported("its lights")));
}

#[test]
fn a_port_takes_the_frames_for_more_addresses_or_all() {
    let (card, mut nic, mut jack) = running();
    let addresses = || card.with(|state| state.firmware.addresses.clone());
    let takes_all = || card.with(|state| state.firmware.promiscuous & 1 != 0);
    assert!(matches!(nic.set_receive(Receive::Own), Err(Error::Unsupported(_))), "its jack's");
    let mut set = |receive: Receive<'_>| jack.set_receive(receive, &mut no_delay);
    let more = macs(3);
    assert_eq!(set(Receive::Extra(&more)), Ok(Filtered::Exact));
    assert_eq!(addresses(), [&[MAC], more.as_slice()].concat());
    // Some go, some stay and some come.
    let next = [more[1], [2, 9, 9, 9, 9, 9]];
    assert_eq!(set(Receive::Extra(&next)), Ok(Filtered::Exact));
    assert_eq!(addresses(), [MAC, next[0], next[1]]);
    assert!(!takes_all());
    set(Receive::All).unwrap();
    assert!(takes_all());
    assert_eq!(card.with(|state| state.firmware.promiscuous), 0x8017, "but not what it sends");
    assert_eq!(set(Receive::Own), Ok(Filtered::Exact));
    assert_eq!((addresses(), takes_all()), (std::vec![MAC], false));
    // More than the switch has room for, and more than are remembered.
    for count in [50, 65] {
        card.with(|state| state.firmware.room = if count == 50 { 40 } else { 1_000 });
        assert_eq!(set(Receive::Extra(&macs(count))), Ok(Filtered::Promiscuous));
        assert!(takes_all());
        assert_eq!(set(Receive::Extra(&more)), Ok(Filtered::Exact));
        assert_eq!((addresses().len(), takes_all()), (4, false));
    }
}

#[test]
fn an_x722_has_its_hash_and_its_nvm_from_its_firmware() {
    let card = Card::new(Chip::X722);
    let mac = Mac { chip: Chip::X722, ..SFP };
    let interrupt = Interrupt::Lanes(Spread::new(3, core::array::from_fn(|n| n as u8)));
    let mut lanes = Vec::new();
    let (nic, _jack) = start_as(&card, mac, interrupt, &mut |lane| {
        lanes.push(lane);
        true
    })
    .unwrap();
    assert_eq!(nic.firmware(), Some(FirmwareVersion { major: 9, minor: 0x53 }));
    card.with(|state| {
        let firmware = &state.firmware;
        assert_eq!(
            (firmware.key.len(), &firmware.key[..41]),
            (52, &core::array::from_fn::<u8, 41, _>(|n| if n < 40 { n as u8 } else { 0 })[..])
        );
        assert_eq!((firmware.table.len(), &firmware.table[..5]), (512, &[0, 1, 2, 0, 1][..]));
        assert_eq!(firmware.vsi[62..64], [0, 2 << 1], "four queues");
        assert_eq!(firmware.written, [], "the filters' registers are the driver's");
        assert_eq!(state.reg(PFQF_CTL_0 as usize), 0x000d_0000);
        assert_eq!(state.reg(PFQF_HENA as usize), 0xe000_0000);
        assert_eq!(state.reg(PFQF_HENA as usize + 128), 0x0000_7f9f);
    });
}

#[test]
fn old_firmware_is_asked_for_what_it_knows() {
    let card = Card::new(Chip::X710);
    // It has the version of its commands wrong.
    card.with(|state| (state.firmware.api, state.firmware.release) = ((1, 1), (4, 2)));
    let (nic, mut jack) = start(&card).unwrap();
    assert_eq!(nic.firmware(), Some(FirmwareVersion { major: 9, minor: 0x53 }));
    card.with(|state| {
        let firmware = &state.firmware;
        assert_eq!(firmware.link_restarts, 1, "it does not come up by itself");
        assert!(!firmware.was_given(0x0008) && !firmware.was_given(0x0207));
        assert_eq!(state.reg(PFQF_CTL_0 as usize), 0x000d_0000);
        state.firmware.module = Some([module(20); 2]);
    });
    assert_eq!(
        jack.read(0x50, 0, &mut [0], &mut no_delay),
        Err(Error::Unsupported("reading modules with firmware this old"))
    );
    let found = [jack.tend(&mut no_delay).1, jack.tend(&mut no_delay).1][1].unwrap();
    assert_eq!((found.kind, found.vendor), ("10GBASE-SR", [0; 16]));
    jack.set_receive(Receive::All, &mut no_delay).unwrap();
    assert_eq!(card.with(|state| state.firmware.promiscuous), 0x1e, "what no one else takes");
}

#[test]
fn a_port_left_down_is_brought_up() {
    let usual = Phy { kinds: 0x55, speeds: 0x48, abilities: 0x0b };
    let started = |now: Phy| {
        let card = Card::new(Chip::X710);
        card.with(|state| {
            (state.firmware.usual, state.firmware.phy) = (usual, now);
            state.firmware.knows_phy_after = 20;
        });
        let (nic, _jack) = start(&card).unwrap();
        assert_eq!(nic.fastest(), 25_000);
        card.with(|state| (state.firmware.phy, state.firmware.link_restarts))
    };
    assert_eq!(started(usual), (usual, 0));
    assert_eq!(started(Phy { abilities: 0x03, ..usual }), (usual, 1), "its link disabled");
    assert_eq!(started(Phy { kinds: 0, speeds: 0, ..usual }), (usual, 1), "with no kind of wire");
}

#[test]
fn a_card_that_cannot_run_says_why() {
    let refused = |change: fn(&mut card::State), interrupt: Interrupt| {
        let card = Card::new(Chip::X710);
        card.with(change);
        let started = start_as(&card, SFP, interrupt, &mut |_| true);
        assert_eq!(card.with(|state| state.reg(ATQLEN)), 0, "nothing is left running");
        started.map(|_| ()).unwrap_err()
    };
    let recovery = |state: &mut card::State| {
        state.regs.insert(GL_FWSTS, 0x3100);
    };
    assert_eq!(
        refused(recovery, Interrupt::Msi),
        Error::Device("its firmware is in recovery mode and needs a new NVM")
    );
    let stuck = |state: &mut card::State| {
        state.regs.insert(GLGEN_RSTAT, 1);
    };
    assert_eq!(refused(stuck, Interrupt::Msi), Error::Timeout("a reset of the whole card"));
    assert_eq!(
        refused(|state| state.firmware.is_silent = true, Interrupt::Msi),
        Error::Timeout("its firmware's version")
    );
    assert_eq!(
        refused(|state| state.firmware.api = (2, 0), Interrupt::Msi),
        Error::Unsupported("its firmware's commands")
    );
}

#[test]
fn a_card_that_stops_lets_go_of_everything() {
    let (card, mut nic, mut jack) = running();
    nic.stop();
    assert!(!nic.can_send() && !nic.send(&frame(1)));
    assert!(!card.deliver_to(0, &frame(1), 0));
    assert_eq!([QTX_ENA, QRX_ENA, ATQLEN].map(|at| card.reg(at)), [0; 3]);
    assert_eq!(card.with(|state| state.resets), 2);
    // Its jack finds the firmware gone, and waits for nothing.
    let mut waited = 0;
    let mut delay = |us: u32| waited += us;
    assert_eq!(jack.tend(&mut delay), (None, None));
    assert!(jack.read(0x50, 0, &mut [0], &mut delay).is_err());
    assert!(jack.set_receive(Receive::Extra(&macs(1)), &mut delay).is_err());
    assert_eq!(waited, 0);
    // The memory of its queues' contexts is given back once they are off.
    drop(nic);
    drop(jack);
}

#[test]
fn a_card_that_fails_is_told_of() {
    for fail in [
        (|state| state.write_all_ones()) as fn(&mut card::State),
        |state| {
            state.regs.insert(QTX_ENA, 0);
        },
        |state| {
            state.regs.insert(PF_MDET_TX, 1);
        },
    ] {
        let (card, nic, _jack) = running();
        assert!(!nic.failed());
        card.with(fail);
        assert!(nic.failed());
    }
}

#[test]
fn a_silent_firmware_is_given_no_more_to_do() {
    let (card, _nic, mut jack) = running();
    let given = || card.with(|state| state.firmware.given.len());
    card.with(|state| state.firmware.is_silent = true);
    let before = given();
    assert_eq!(jack.tend(&mut no_delay), (None, None));
    let mut waited = 0;
    assert_eq!(jack.tend(&mut |us| waited += us), (None, None));
    assert_eq!((waited, given()), (0, before), "it still has the first");
    // Once it goes on it does that, and then the next.
    card.with(|state| {
        state.firmware.is_silent = false;
        state.commands();
    });
    assert!(jack.tend(&mut no_delay).0.unwrap().up);
    assert_eq!(given(), before + 2);
}

/// Nothing else would say that the link went.
#[test]
fn a_port_whose_firmware_stays_silent_has_no_link() {
    let (card, _nic, mut jack) = running();
    assert!(jack.tend(&mut no_delay).0.unwrap().up);
    for _ in 0..2 {
        card.with(|state| state.firmware.is_silent = true);
        for _ in 1..UNANSWERED {
            assert_eq!(jack.tend(&mut no_delay).0, None, "it may be busy");
        }
        for _ in 0..3 {
            assert_eq!(jack.tend(&mut no_delay).0, Some(Link::default()));
        }
        card.with(|state| {
            state.firmware.is_silent = false;
            state.commands();
        });
        assert!(jack.tend(&mut no_delay).0.unwrap().up);
    }
}

#[test]
fn the_frames_the_card_lost_add_up() {
    let card = Card::new(Chip::X710);
    let port = 8 * PORT as usize;
    let counters = [GLPRT_CRCERRS + port, GLPRT_RDPC + port, GLV_RDPC + 8 * usize::from(COUNTERS)];
    // What was counted before is not this driver's, and they go round.
    counters.iter().for_each(|&at| card.set(at, u32::MAX - 1));
    let (mut nic, _jack) = start(&card).unwrap();
    assert_eq!(nic.errors(), Errors::default());
    for (at, value) in counters.into_iter().zip([1, 2, 3]) {
        card.set(at, value);
    }
    let expected = Errors { damaged: 3, missed: 9 };
    assert_eq!([nic.errors(), nic.errors()], [expected; 2]);
    nic.stop();
    counters.iter().for_each(|&at| card.set(at, 100));
    assert_eq!(nic.errors(), expected);
}

#[test]
fn a_reset_of_the_function_waits_for_the_card() {
    let (card, nic, jack) = running();
    drop((nic, jack));
    assert_eq!(card.reg(PFGEN_CTRL) & 1, 1, "asked for as it stopped");
    // Another system has it after that, or this one again.
    let (nic, _jack) = start(&card).unwrap();
    assert!(!nic.failed());
}
