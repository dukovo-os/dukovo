// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::cell::RefCell;
use std::net::{Ipv4Addr, Ipv6Addr};

use radix_abi::network::Ipv6Settings;

use super::*;
use crate::ip::{Cidr, Cidr6};
use crate::netd::parse_settings;

/// A kernel that writes down what it is asked, and gives new interfaces
/// numbers from 10.
#[derive(Default)]
struct Kernel(RefCell<Vec<String>>, RefCell<u32>);

impl Kernel {
    fn say(&self, what: String) -> Result<(), Status> {
        self.0.borrow_mut().push(what);
        Ok(())
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.0.borrow_mut())
    }
}

impl Network for Kernel {
    fn configure(&self, _: u32, _: &[Cidr], _: Option<Ipv4Addr>) -> Result<(), Status> {
        unreachable!("links have no addresses of their own to give")
    }

    fn configure_ipv6(
        &self,
        _: u32,
        _: Option<&Ipv6Settings>,
        _: &[Cidr6],
        _: Option<Ipv6Addr>,
    ) -> Result<(), Status> {
        unreachable!()
    }

    fn add_link(&self, kind: LinkKind, parent: u32, vlan: u16, name: &str) -> Result<u32, Status> {
        let mut count = self.1.borrow_mut();
        *count += 1;
        self.say(format!("add {kind:?} {parent} {vlan} {name}"))?;
        Ok(9 + *count)
    }

    fn set_master(&self, index: u32, bridge: Option<u32>) -> Result<(), Status> {
        self.say(format!("master {index} {bridge:?}"))
    }

    fn remove_link(&self, index: u32) -> Result<(), Status> {
        self.say(format!("remove {index}"))
    }

    fn set_mtu(&self, index: u32, mtu: u32) -> Result<(), Status> {
        self.say(format!("mtu {index} {mtu}"))
    }

    fn set_bond(&self, index: u32, settings: &BondSettings) -> Result<(), Status> {
        let BondSettings { mode, hash, fast, primary } = *settings;
        self.say(format!("bond {index} {mode} {hash} {fast} {primary}"))
    }

    fn announce(&self, index: u32, unit: &[u8]) -> Result<(), Status> {
        self.say(format!("announce {index} {}", if unit.is_empty() { "nothing" } else { "unit" }))
    }

    fn blink(&self, _: u32, _: u32) -> Result<(), Status> {
        unreachable!()
    }
}

fn card(name: &str, index: u32) -> Seen {
    Seen { name: name.into(), index, mac: format!("52:54:00:00:00:{index:02x}"), ..Seen::default() }
}

fn cards() -> Vec<Seen> {
    vec![card("net0", 2), card("net1", 3), card("net2", 4)]
}

fn sections(text: &str) -> Vec<(String, Setup)> {
    let (sections, wrong) = parse_settings(text);
    assert_eq!(wrong, Vec::<String>::new(), "{text}");
    sections
}

const FILE: &str = "[bond0]\nports = net1 52:54:00:00:00:04\nmode = 802.3ad\nhash = layer3+4\n\
                    lacp-rate = fast\nmtu = 9000\n\n[bond0.20]\nvlan = yes\nmtu = 1500\n\n\
                    [net0]\nmtu = 9000\n";

/// The bond0 of FILE as the kernel then has it, with its VLAN.
fn after() -> Vec<Seen> {
    let mut seen = cards();
    for port in &mut seen[1..] {
        port.master = Some("bond0".into());
    }
    seen.push(Seen {
        name: "bond0".into(),
        index: 10,
        kind: Kind::Bond { ports: vec!["net1".into(), "net2".into()] },
        bond: Some(BondNow {
            mode: "802.3ad".into(),
            hash: "layer3+4".into(),
            fast: true,
            primary: String::new(),
        }),
        ..Seen::default()
    });
    seen.push(Seen {
        name: "bond0.20".into(),
        index: 11,
        kind: Kind::Vlan { id: 20, parent: "bond0".into() },
        ..Seen::default()
    });
    seen
}

#[test]
fn a_bond_is_made_set_joined_and_told_its_mtu_then_the_vlan_on_it() {
    let kernel = Kernel::default();
    let mut made = Made::default();
    reconcile(&sections(FILE), &cards(), &mut made, &kernel);
    assert_eq!(
        kernel.asked(),
        [
            "add Bond 0 0 bond0",
            "bond 10 4 1 1 0",
            "master 3 Some(10)",
            "master 4 Some(10)",
            "mtu 2 9000",
            "mtu 10 9000",
            "add Vlan 10 20 bond0.20",
            "mtu 11 1500",
        ]
    );
    assert_eq!(made.text(), "bond bond0\nvlan bond0.20\nmtu bond0\nmtu bond0.20\nmtu net0\n");
    assert_eq!(Made::parse(&made.text()), made);
}

#[test]
fn what_is_as_the_file_says_is_left_and_what_differs_is_changed() {
    let kernel = Kernel::default();
    let mut made = Made::parse("bond bond0\nvlan bond0.20\n");
    let mut seen = after();
    seen.retain(|interface| interface.name != "net0");
    reconcile(&sections(FILE), &seen, &mut made, &kernel);
    assert_eq!(kernel.asked(), ["mtu 10 9000", "mtu 11 1500"]);
    // Another mode, another port and a primary.
    let changed = "[bond0]\nports = net1 net0\nprimary = net0\n[bond0.20]\nvlan = yes\n";
    let mut seen = after();
    seen[0].name = "net0".into();
    reconcile(&sections(changed), &seen, &mut made, &kernel);
    let asked = kernel.asked();
    assert_eq!(asked[..3], ["bond 10 1 0 0 2", "master 4 None", "master 2 Some(10)"]);
    // The MTUs netd told and the file no longer gives are taken back.
    assert!(asked.contains(&"mtu 10 0".to_string()), "{asked:?}");
}

#[test]
fn what_netd_made_and_the_file_no_longer_has_is_taken_away() {
    let kernel = Kernel::default();
    let mut made = Made::parse("bond bond0\nvlan bond0.20\nmtu bond0\n");
    reconcile(&[], &after(), &mut made, &kernel);
    assert_eq!(kernel.asked(), ["remove 11", "remove 10"]);
    assert_eq!(made, Made::default());
    // A bond whose ports line does not read stays as it is.
    let mut made = Made::parse("bond bond0\n");
    let (broken, wrong) = parse_settings("[bond0]\nports = net1 net1\n");
    assert_eq!(wrong.len(), 1, "{wrong:?}");
    reconcile(&broken, &after(), &mut made, &kernel);
    assert_eq!(kernel.asked(), Vec::<String>::new());
    assert!(made.bonds.contains("bond0"));
}

#[test]
fn what_ip_made_is_never_touched() {
    let kernel = Kernel::default();
    let mut made = Made::default();
    let mut seen = after();
    for port in &mut seen {
        port.master = None;
    }
    let changed = "[bond0]\nports = net0\nmtu = 1400\n";
    reconcile(&sections(changed), &seen, &mut made, &kernel);
    assert_eq!(kernel.asked(), ["mtu 10 1400"]);
    reconcile(&[], &seen, &mut Made::default(), &kernel);
    assert_eq!(kernel.asked(), Vec::<String>::new());
}

#[test]
fn an_mtu_of_default_takes_back_and_a_ports_mtu_is_the_bonds() {
    let kernel = Kernel::default();
    let mut made = Made::parse("mtu net0\n");
    reconcile(&sections("[net0]\nmtu = default\n"), &cards(), &mut made, &kernel);
    assert_eq!(kernel.asked(), ["mtu 2 0"]);
    assert_eq!(made, Made::default());
    let file = "[bond0]\nports = net1\n[net1]\nmtu = 9000\n";
    reconcile(&sections(file), &cards(), &mut made, &kernel);
    let asked = kernel.asked();
    assert!(!asked.iter().any(|what| what.starts_with("mtu")), "{asked:?}");
}

#[test]
fn a_card_says_who_the_machine_is_where_its_section_or_bonds_asks() {
    let kernel = Kernel::default();
    let (mut said, mut made) = (HashMap::new(), Made::default());
    let file = sections("[net0]\nlldp = yes\n[bond0]\nports = net1 net2\nlldp = yes\n");
    announce(&file, &after(), "nas", &mut said, &mut made, &kernel);
    assert_eq!(kernel.asked(), ["announce 2 unit", "announce 3 unit", "announce 4 unit"]);
    // Nothing is told twice, and a new name is.
    announce(&file, &after(), "nas", &mut said, &mut made, &kernel);
    assert_eq!(kernel.asked(), Vec::<String>::new());
    announce(&file, &after(), "nas2", &mut said, &mut made, &kernel);
    assert_eq!(kernel.asked().len(), 3);
    // netd started again, with no line that asks: those it had say it stop.
    let quiet = sections("[net0]\nlldp = no\n");
    announce(&quiet, &after(), "nas", &mut HashMap::new(), &mut made, &kernel);
    assert_eq!(kernel.asked(), ["announce 2 nothing", "announce 3 nothing", "announce 4 nothing"]);
    assert!(made.lldp.is_empty());
    // A card nobody asked for one is left alone.
    announce(&[], &cards(), "nas", &mut HashMap::new(), &mut made, &kernel);
    assert_eq!(kernel.asked(), Vec::<String>::new());
}

#[test]
fn the_lines_of_bonds_and_vlans_are_checked_as_the_commands_words_are() {
    let (sections, wrong) = parse_settings(
        "[bond0]\nports = net0 net1\nmode = fast\nmtu = 100\nlldp = maybe\n\
         [bond1]\nports = net1 net2\nprimary = net5\n\
         [net7]\nmode = broadcast\n\
         [data]\nvlan = yes\n\
         [net3]\nports = net4\n",
    );
    let wrong = wrong.join("\n");
    for part in [
        "'fast' is not a mode",
        "'100' is not a mtu",
        "'maybe' is not a lldp",
        "bond1: net1 is a port of a bond above",
        "net5 is not one of the bond's ports",
        "net7: its mode",
        "data: a VLAN's section",
        "net3: is not a bond's name",
    ] {
        assert!(wrong.contains(part), "{part}: {wrong}");
    }
    let of = |name: &str| &sections.iter().find(|(section, _)| section == name).unwrap().1;
    let bond0 = of("bond0").bond.bond("bond0").unwrap();
    assert_eq!(bond0.mode, "active-backup");
    assert_eq!(of("bond1").bond.bond("bond1").unwrap().ports, ["net2"]);
    assert_eq!(of("net3").bond, BondLines::default());
    assert_eq!(of("data").vlan, None);
}
