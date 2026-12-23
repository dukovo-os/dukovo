// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;
use crate::network::view::tests::{Fake, MAC0, MAC1, MAC2};

fn plan(fake: &Fake, text: &str, line: &str) -> Result<String, String> {
    let edit = link::parse(&line.split_whitespace().collect::<Vec<_>>()).unwrap();
    link::check(&edit).unwrap();
    planned(fake.machine(), text, &edit).map_err(|error| error.message)
}

#[test]
fn a_new_bond_takes_the_addresses_of_the_one_port_that_has_them() {
    let fake = Fake::cards();
    let text = format!("[{MAC0}]\n# net0\naddress = 10.0.0.2/24\nrouter = 10.0.0.1\n");
    let new = plan(&fake, &text, "bond add bond0 net0 net1 mode 802.3ad").unwrap();
    assert_eq!(
        new,
        format!(
            "[bond0]\n# Set by network(8)\nports = {MAC0} {MAC1}\nmode = 802.3ad\n\
             address = 10.0.0.2/24\nrouter = 10.0.0.1\n"
        )
    );
}

#[test]
fn a_port_with_settings_the_bond_cannot_take_is_refused() {
    let fake = Fake::cards();
    for text in [
        "[net0]\nmtu = 9000\n",
        "[net0]\naddress = 10.0.0.2/24\n[net1]\naddress = 10.0.1.2/24\n",
        "[bond0]\naddress = 10.0.1.2/24\n[net0]\naddress = 10.0.0.2/24\n",
    ] {
        let error = plan(&fake, text, "bond add bond0 net0 net1").unwrap_err();
        assert!(error.ends_with("(NET-187)"), "{text}: {error}");
    }
}

#[test]
fn a_port_of_another_bond_or_with_a_vlan_is_refused() {
    let fake = Fake::cards();
    let text = format!("[other]\nports = {MAC0}\n");
    let error = plan(&fake, &text, "bond add bond0 net0").unwrap_err();
    assert!(error.contains("port of other") && error.ends_with("(NET-186)"), "{error}");
    let fake = Fake::bonded();
    let text = format!("[bond0]\nports = {MAC0} {MAC1}\n");
    let error = plan(&fake, &text, "bond add bond1 net0").unwrap_err();
    assert!(error.ends_with("(NET-186)"), "{error}");
    let error = plan(&fake, &text, "mtu net0 9000").unwrap_err();
    assert!(error.contains("set bond0's"), "{error}");
}

#[test]
fn a_bond_is_changed_and_its_primary_port_goes_with_its_mode_or_its_port() {
    let fake = Fake::cards();
    let text = format!("[bond0]\nports = {MAC0} {MAC1}\nprimary = {MAC0}\n");
    let new = plan(&fake, &text, "bond set bond0 ports net1 net2").unwrap();
    assert_eq!(new, format!("[bond0]\nports = {MAC1} {MAC2}\n"));
    let new = plan(&fake, &text, "bond set bond0 mode 802.3ad lacp-rate fast").unwrap();
    assert_eq!(new, format!("[bond0]\nports = {MAC0} {MAC1}\nmode = 802.3ad\nlacp-rate = fast\n"));
    let error = plan(&fake, &text, "bond set bond0 primary net2").unwrap_err();
    assert!(error.contains("not one of the bond's ports"), "{error}");
    let error = plan(&fake, &text, "bond set bond1 mode broadcast").unwrap_err();
    assert!(error.ends_with("(NET-189)"), "{error}");
}

#[test]
fn a_vlan_goes_on_a_bond_before_the_bond_goes() {
    let fake = Fake::cards();
    let text = format!("[bond0]\nports = {MAC0}\n");
    let new = plan(&fake, &text, "vlan add bond0 20").unwrap();
    assert!(new.ends_with("[bond0.20]\n# Set by network(8)\nvlan = yes\n"), "{new}");
    let error = plan(&fake, &new, "bond remove bond0").unwrap_err();
    assert!(error.contains("vlan remove bond0.20"), "{error}");
    let back = plan(&fake, &new, "vlan remove bond0.20").unwrap();
    assert_eq!(back, text);
    assert_eq!(plan(&fake, &back, "bond remove bond0").unwrap(), "");
    let error = plan(&fake, "", "vlan add bond7 20").unwrap_err();
    assert!(error.ends_with("(NET-181)"), "{error}");
}

#[test]
fn what_netd_is_still_to_take_away_is_gone_and_what_it_is_still_to_join_is_taken() {
    let fake = Fake::bonded();
    let text = format!("[bond0]\nports = {MAC0} {MAC1}\n");
    // The VLAN on the bond is not netd's, and stays until someone takes it.
    let error = plan(&fake, &text, "bond remove bond0").unwrap_err();
    assert!(error.contains("bond0.20"), "{error}");
    fake.made("bond bond0\nvlan bond0.20\n");
    assert_eq!(plan(&fake, &text, "bond remove bond0").unwrap(), "");
    let new = plan(&fake, &text, "vlan add bond0 20").unwrap();
    assert!(new.contains("[bond0.20]"), "{new}");
    // The bond's ports are cards of their own again, by their own addresses.
    let new = plan(&fake, "", "bond add bond1 net0 net1").unwrap();
    assert!(new.contains(&format!("ports = {MAC0} {MAC1}\n")), "{new}");
    let error = plan(&fake, "", "mtu bond0 1400").unwrap_err();
    assert!(error.ends_with("(NET-181)"), "{error}");
    // Those of a bond that is not made yet are its ports already.
    let fake = Fake::cards();
    for line in ["mtu net1 1400", "vlan add net1 20", "bond add bond1 net1"] {
        let error = plan(&fake, &text, line).unwrap_err();
        assert!(error.contains("a port of bond0"), "{line}: {error}");
    }
}

#[test]
fn a_vlan_that_netd_takes_away_while_the_machine_is_read_is_gone() {
    let fake = Fake::bonded();
    let text = format!("[bond0]\nports = {MAC0} {MAC1}\n");
    let netd = fake.takes_away("bond0.20", "bond bond0\n");
    assert_eq!(plan(&fake, &text, "bond remove bond0").unwrap(), "");
    netd.join().unwrap();
}

#[test]
fn an_mtu_is_at_most_what_the_card_takes() {
    let fake = Fake::cards();
    let new = plan(&fake, "", "mtu net0 9000").unwrap();
    assert_eq!(new, format!("[{MAC0}]\n# Set by network(8)\nmtu = 9000\n"));
    let back = plan(&fake, &new, "mtu net0 default").unwrap();
    assert!(back.ends_with("mtu = default\n"), "{back}");
    let error = plan(&fake, "", "mtu net0 9001").unwrap_err();
    assert!(error.ends_with("(NET-188)"), "{error}");
    let error = plan(&fake, &format!("[bond0]\nports = {MAC2}\n"), "mtu bond0 9000");
    assert!(error.unwrap_err().contains("at most 1500"));
}

#[test]
fn a_bond_made_already_and_its_vlan_take_an_mtu_though_they_have_a_port_s_mac_address() {
    let fake = Fake::bonded();
    let text = format!("[bond0]\nports = {MAC0} {MAC1}\n");
    let new = plan(&fake, &text, "mtu bond0 9000").unwrap();
    assert_eq!(new, format!("{text}mtu = 9000\n"));
    let text = format!("{text}[bond0.20]\nvlan = yes\n");
    let new = plan(&fake, &text, "mtu bond0.20 1400").unwrap();
    assert_eq!(new, format!("{text}mtu = 1400\n"));
    let error = plan(&fake, &text, "mtu net1 1400").unwrap_err();
    assert!(error.contains("port of bond0"), "{error}");
}

#[test]
fn lldp_is_said_in_the_card_s_section() {
    let fake = Fake::cards();
    let new = plan(&fake, "[net1]\nlldp = yes\n", "lldp net1 no").unwrap();
    assert_eq!(new, "[net1]\nlldp = no\n");
}

#[test]
fn a_light_is_blinked_for_five_minutes_unless_told_and_only_where_there_is_one() {
    assert_eq!(blink_seconds(&[]).unwrap(), 300);
    assert_eq!(blink_seconds(&["stop"]).unwrap(), 0);
    assert_eq!(blink_seconds(&["10"]).unwrap(), 10);
    for words in [&["0"][..], &["3601"], &["soon"], &["1", "2"]] {
        assert!(blink_seconds(words).unwrap_err().usage, "{words:?}");
    }
}

#[test]
fn a_card_without_a_light_to_blink_and_no_card_at_all_are_refused() {
    let fake = Fake::cards();
    let machine = fake.machine();
    let blink = |port| blink_on(&machine, &fake.interfaces(), &ip::Slots, port, 10);
    assert!(blink("net2").unwrap_err().message.contains("no light"));
    assert!(blink("net9").unwrap_err().message.ends_with("(NET-181)"));
}
