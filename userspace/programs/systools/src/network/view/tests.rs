// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::io::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::JoinHandle;

use serde_json::{Value, json};

use super::*;
use crate::optics::tests::short_reach;

pub(crate) const MAC0: &str = "52:54:00:00:00:00";
pub(crate) const MAC1: &str = "52:54:00:00:00:01";
pub(crate) const MAC2: &str = "52:54:00:00:00:02";

/// A machine's files, as the kernel shows them, in a folder of its own.
pub(crate) struct Fake(PathBuf);

impl Fake {
    fn empty() -> Fake {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        let call = CALLS.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("network-view-{}-{call}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("net")).unwrap();
        Fake(dir)
    }

    pub fn write(&self, name: &str, file: &str, value: &str) {
        let path = self.0.join("net").join(name).join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("{value}\n")).unwrap();
    }

    fn interface(&self, name: &str, index: u32, mac: &str, files: &[(&str, &str)]) {
        self.write(name, "ifindex", &index.to_string());
        self.write(name, "address", mac);
        self.write(name, "mtu", "1500");
        self.write(name, "carrier", "1");
        for (file, value) in files {
            self.write(name, file, value);
        }
    }

    /// Three cards, the first two with lights and jumbo frames.
    pub fn cards() -> Fake {
        let fake = Fake::empty();
        for (number, mac) in [MAC0, MAC1, MAC2].into_iter().enumerate() {
            let most = if number == 2 { "1500" } else { "9000" };
            fake.interface(
                &format!("net{number}"),
                number as u32 + 2,
                mac,
                &[("max_mtu", most), ("speed", "1000"), ("link", "card")],
            );
        }
        fake.write("net0", "features", "checksum-send card\ncut card\nblink card");
        fake
    }

    /// net0 and net1 in bond0, in 802.3ad, with VLAN 20 on it; net1 has no
    /// link.
    pub fn bonded() -> Fake {
        let fake = Fake::cards();
        for (name, mac, state) in [("net0", MAC0, "active"), ("net1", MAC1, "backup")] {
            fake.write(name, "address", MAC0);
            fake.write(name, "link", "card\nmaster bond0");
            fake.write(name, "bonding_slave/state", state);
            fake.write(name, "bonding_slave/perm_hwaddr", mac);
            fake.write(name, "bonding_slave/link_failure_count", "2");
            fake.write(name, "bonding_slave/ad_partner_system", "00:1e:c9:b4:00:01");
            fake.write(name, "bonding_slave/ad_partner_key", "20");
            fake.write(name, "bonding_slave/ad_actor_oper_port_state", "61");
        }
        fake.write("net1", "carrier", "0");
        fake.interface(
            "bond0",
            5,
            MAC0,
            &[
                ("link", "bond\nport net0\nport net1"),
                ("speed", "1000"),
                ("ipv4", "10.0.20.15/24"),
                ("bonding/mode", "802.3ad 4"),
                ("bonding/xmit_hash_policy", "layer3+4 1"),
                ("bonding/lacp_rate", "fast 1"),
                ("bonding/active_slave", "net0"),
                ("bonding/failovers", "1"),
                ("bonding/ad_partner_mac", "00:1e:c9:b4:00:01"),
                ("bonding/ad_partner_key", "20"),
            ],
        );
        fake.interface("bond0.20", 6, MAC0, &[("link", "vlan 20 on bond0")]);
        fake.made("bond bond0\n");
        fake
    }

    /// Has netd have made what `text` says.
    pub fn made(&self, text: &str) {
        fs::write(self.0.join("made"), text).unwrap();
    }

    /// Has netd take `name` away at the moment its list is read, which then
    /// says `text`.
    pub fn takes_away(&self, name: &str, text: &'static str) -> JoinHandle<()> {
        let (list, link) = (self.0.join("made"), self.interfaces().join(name));
        fs::remove_file(&list).unwrap();
        sysapi::fs::make_fifo(&list, 0o600).unwrap();
        std::thread::spawn(move || {
            // The open waits for the reader's.
            let mut list = fs::OpenOptions::new().write(true).open(list).unwrap();
            fs::remove_dir_all(link).unwrap();
            list.write_all(text.as_bytes()).unwrap();
        })
    }

    pub fn interfaces(&self) -> PathBuf {
        self.0.join("net")
    }

    fn sources(&self) -> Sources {
        Sources {
            interfaces: self.interfaces(),
            routes: self.0.join("route"),
            settings: self.0.join("settings"),
            made: self.0.join("made"),
            labels: vec![("net0".into(), "Integrated NIC 1, port 1".into())],
        }
    }

    pub fn machine(&self) -> Machine {
        Machine::read(&self.sources()).unwrap()
    }
}

#[test]
fn a_port_is_listed_with_what_its_card_and_its_neighbor_say() {
    let fake = Fake::cards();
    fake.write(
        "net0",
        "card",
        "driver radix-intel-net\nmodel Intel I350\nbus 0000:01:00.0\nfastest 1000\ndropped 0",
    );
    fake.write("net0", "queues", "rx0 frames 1 dropped 0\nrx1 frames 2 dropped 0");
    fake.write("net0", "statistics/rx_crc_errors", "3");
    let unit = lldp::unit([2, 0, 0, 0, 0, 9], "Te1/0/12", "core-b4");
    let mut bytes = vec![0x01, 0x80, 0xc2, 0, 0, 0x0e, 2, 0, 0, 0, 0, 9, 0x88, 0xcc];
    bytes.extend(unit);
    let frame = bytes.iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    });
    fake.write("net0", "lldp", &format!("12 {frame}"));
    fs::write(fake.0.join("settings"), "[net0]\nlldp = yes\n").unwrap();
    let ports: Value = serde_json::to_value(ports(&fake.machine())).unwrap();
    let port = &ports["ports"][0];
    assert_eq!(port["label"], json!("Integrated NIC 1, port 1"));
    assert_eq!(port["driver"], json!("radix-intel-net"));
    assert_eq!(
        (&port["queues"], &port["offloads"], &port["blinks"]),
        (&json!(2), &json!(true), &json!(true))
    );
    assert_eq!(
        (&port["up"], &port["why"], &port["carries"]),
        (&json!(true), &json!(null), &json!(true))
    );
    assert_eq!(
        (&port["mbps"], &port["fastest"], &port["mtu_most"]),
        (&json!(1000), &json!(1000), &json!(9000))
    );
    assert_eq!(port["lldp"], json!(true));
    assert_eq!(port["neighbor"]["name"], json!("core-b4"));
    assert_eq!(port["neighbor"]["switch"], json!(false));
    assert_eq!(port["neighbor"]["port"], json!("Te1/0/12"));
    assert_eq!(port["neighbor"]["age"], json!(12));
    assert_eq!(port["errors"], json!({"receive": 0, "crc": 3, "dropped": 0, "send": 0}));
    assert_eq!(ports["ports"].as_array().unwrap().len(), 3);
}

#[test]
fn a_port_that_is_down_says_whether_a_module_is_missing() {
    let fake = Fake::cards();
    for name in ["net0", "net1"] {
        fake.write(name, "carrier", "0");
    }
    fs::write(fake.interfaces().join("net0/module"), "").unwrap();
    let listed = ports(&fake.machine());
    let why: Vec<_> = listed.ports.iter().map(|port| (port.why, port.cage)).collect();
    assert_eq!(why, [(Some("no-module"), true), (Some("no-cable"), false), (None, false)]);
    assert!(listed.text().contains("no module"));
}

#[test]
fn a_bond_shows_its_ports_their_lacp_and_that_one_is_not_spare() {
    let fake = Fake::bonded();
    let bonds: Value = serde_json::to_value(bonds(&fake.machine())).unwrap();
    let bond = &bonds["bonds"][0];
    assert_eq!(bond["mode"], json!("802.3ad"));
    assert_eq!((&bond["hash"], &bond["rate"]), (&json!("layer3+4"), &json!("fast")));
    assert_eq!(bond["addresses"], json!(["10.0.20.15/24"]));
    assert_eq!(bond["vlans"], json!(["bond0.20"]));
    assert_eq!(bond["made_by_settings"], json!(true));
    assert_eq!(bond["partner"], json!({"system": "00:1e:c9:b4:00:01", "key": 20}));
    assert_eq!(bond["problem"], json!("no-spare"));
    assert_eq!(bond["ports"][0]["lacp"], json!("agreed"));
    assert_eq!(bond["ports"][0]["failures"], json!(2));
    assert_eq!(
        (&bond["ports"][1]["up"], &bond["ports"][1]["carries"]),
        (&json!(false), &json!(false))
    );
    // The ports keep their own addresses.
    let listed: Value = serde_json::to_value(ports(&fake.machine())).unwrap();
    assert_eq!(listed["ports"][1]["mac"], json!(MAC1));
    assert_eq!(listed["ports"][1]["bond"], json!("bond0"));
}

#[test]
fn two_switches_and_a_silent_one_are_told_apart() {
    let fake = Fake::bonded();
    fake.write("net1", "carrier", "1");
    fake.write("net1", "bonding_slave/ad_partner_system", "00:1e:c9:b4:00:02");
    fake.write("net1", "bonding_slave/ad_actor_oper_port_state", "13");
    let shown = bonds(&fake.machine());
    assert_eq!(shown.bonds[0].problem, Some("partners"));
    assert_eq!(shown.bonds[0].ports[1].lacp, Some("other-partner"));
    // Defaulted: nothing heard.
    fake.write("net1", "bonding_slave/ad_actor_oper_port_state", "69");
    let shown = bonds(&fake.machine());
    assert_eq!(shown.bonds[0].ports[1].lacp, Some("silent"));
    assert!(shown.text().contains("LACP silent"));
}

#[test]
fn optics_reads_the_module_of_each_card_that_has_one() {
    let fake = Fake::cards();
    fs::write(fake.interfaces().join("net1/module"), short_reach()).unwrap();
    fs::write(fake.interfaces().join("net2/module"), "").unwrap();
    let shown = optics(&fake.machine(), None).unwrap();
    assert_eq!(shown.modules.len(), 1);
    assert_eq!(shown.modules[0].port, "net1");
    assert!(shown.modules[0].optical);
    assert!(shown.text().contains("temperature"));
    assert!(optics(&fake.machine(), Some("net0")).unwrap().modules.is_empty());
    let error = optics(&fake.machine(), Some("net9")).unwrap_err();
    assert!(error.message.ends_with("(NET-181)"));
}
