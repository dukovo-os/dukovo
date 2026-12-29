// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Two machines whose cards are joined by two cables, used as one link
//! (Phase 19, ADRs 0675 to 0678). Machine a has two virtio cards and b two
//! igb cards (Intel 82576), each with receive queues and segmentation of
//! its own. On each, network(8) makes bond0 of the two with LACP, gives
//! it an address, jumbo frames of 9000 bytes and VLAN 20, and has the
//! cards say who the machine is with LLDP.
//!
//! Both machines must say that LACP agreed on both ports; each must hear
//! the other's cards by name, one on each cable; and a packet of 9000
//! bytes that may not be split must go over the bond and over its VLAN.
//! iperf3 then sends for 24 seconds over 16 connections. Meanwhile one
//! cable is taken from a's card (QEMU's `set_link`), which b's card does
//! not notice: b must leave that port by LACP alone, say that the bond has
//! no spare, and use it again once the cable is back. iperf3 must end
//! well, and both of b's cards must have sent a good part of it. Eight
//! files copied side by side, 180 MB together, must arrive as they were.
//!
//! An MTU tried for 10 seconds must be 9000 again after them, a card's
//! light blinks when asked, and once the bond is removed its ports are
//! cards of their own, each with its own MAC address. A bond made and taken
//! away twenty times over, more than there are places for interfaces, finds
//! its place again each time, with nothing counted yet.

use super::super::*;

/// What each machine starts with: a root shell on its screen.
const CMDLINE: &str = "console-sign-in=off";

pub const CASE: Case = Case {
    name: "network-bond",
    about: "two machines joined by two cables, a with virtio cards and b with igb ones: network(8) bonds them with LACP, jumbo frames, a VLAN and LLDP; both ports agree, each machine hears the other's cards, 9000-byte packets pass unsplit, iperf3 goes on while one cable is out and b leaves its port by LACP alone, files arrive whole, a tried MTU is undone, a light blinks, the bond's ports are cards again once it is removed, and a bond made and removed twenty times finds a place each time (ADRs 0675-0678)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: CMDLINE,
    cpus: 2,
    // The files copied and the one they are of take 206 MB of `/tmp`, which
    // may fill half of the memory that the boot archive leaves.
    memory: "1536M",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[
        "-netdev",
        SECOND_CABLE[0],
        "-netdev",
        CABLE[0],
        "-device",
        "virtio-net-pci,netdev=cable,mac=52:54:00:12:34:b0",
        "-device",
        "virtio-net-pci,netdev=cable2,mac=52:54:00:12:34:b1",
        PEER,
        CMDLINE,
        "-netdev",
        SECOND_CABLE[1],
        "-netdev",
        CABLE[1],
        "-device",
        "igb,netdev=cable,mac=52:54:00:12:34:c0",
        "-device",
        "igb,netdev=cable2,mac=52:54:00:12:34:c1",
    ],
    script: network_bond,
    disks: &[],
    second: None,
};

/// Makes the bond, its VLAN and their addresses, which end in `host`. Each
/// result line's label is in the typed command only before its `$(`, so
/// the screen shows a line only once the command has run.
fn set_up(host: u8) -> String {
    format!(
        "clear; (network bond add bond0 net0 net1 mode 802.3ad hash layer3+4 lacp-rate fast && \
         network set bond0 fixed 10.9.0.{host}/24 && network mtu bond0 9000 && \
         network lldp bond0 yes && network vlan add bond0 20 && \
         network set bond0.20 fixed 10.9.20.{host}/24) > /tmp/said 2>&1; \
         echo \"made $(echo $?)\"; cat /tmp/said"
    )
}

/// Waits up to a minute until `network bonds` says that LACP agreed on
/// both ports, and `network ports` that each of them hears a card.
const AGREED: &str = "clear; \
    agreed() { network bonds --json | grep -o '\"lacp\":\"agreed\"' | wc -l; }; \
    heard() { network ports --json | grep -o '\"neighbor\":{[^}]*' | grep -c '\"port\":\"net[01]\"'; }; \
    for i in $(seq 1 60); do [ \"$(agreed) $(heard)\" = '2 2' ] && break; sleep 1; done; \
    echo \"agreed $(agreed)\"; network ports";

/// What b sees of the bond, its ports' MTU and long packets to a.
const JUMBO: &str = "clear; \
    echo \"mtu $(cat /kernel/class/net/bond0/mtu /kernel/class/net/net0/mtu | tr '\\n' ' ')\"; \
    long() { ping -M do -s 8972 -c 3 $1 | grep -c 'bytes from'; }; \
    echo \"long $(long 10.9.0.1)\"; echo \"tagged $(long 10.9.20.1)\"; \
    echo \"problem $(network bonds --json | grep -o '\"problem\":[^,]*')\"";

/// a serves iperf3 once, and the file to copy, for eight that ask.
const SERVE: &str = "clear; seq 1 3000000 > /tmp/numbers; iperf3 -s -1 > /tmp/iperf & \
    for i in 1 2 3 4 5 6 7 8; do nc -N -l 700$i < /tmp/numbers & done; echo \"serves $(echo yes)\"";

/// b sends for 24 seconds, on 16 connections.
const SEND: &str = "clear; network blink net1 5 > /dev/null; \
    iperf3 -c 10.9.0.1 -P 16 -t 24 > /tmp/iperf 2>&1; echo \"sent $(echo $?)\"";

/// What b's cards sent, in MB, and the files copied from a.
const COPY: &str = "clear; seq 1 3000000 > /tmp/numbers; \
    for i in 0 1; do echo \"card$i $([ $(cat /kernel/class/net/net$i/statistics/tx_bytes) -gt 20000000 ] && echo much)\"; done; \
    for i in 1 2 3 4 5 6 7 8; do nc -d 10.9.0.1 700$i > /tmp/copy$i & done; wait; \
    echo \"same $(for i in 1 2 3 4 5 6 7 8; do cmp /tmp/numbers /tmp/copy$i && echo yes; done | grep -c yes)\"; \
    rm /tmp/copy*";

/// An MTU tried for 10 seconds, then the VLAN and the bond taken away.
const TRIED: &str = "clear; mtu() { cat /kernel/class/net/bond0/mtu; }; \
    network mtu bond0 4000 --try 10 > /dev/null; sleep 1; echo \"tried $(mtu)\"; \
    for i in $(seq 1 40); do [ $(mtu) = 9000 ] && break; sleep 1; done; echo \"back $(mtu)\"; \
    (network vlan remove bond0.20 && network bond remove bond0) > /dev/null; sleep 2; \
    echo \"left $(ls /kernel/class/net | grep -c bond)\"; \
    echo \"cards $(cat /kernel/class/net/net[01]/address | tr '\\n' ' ')\"";

/// A bond made and taken away twenty times, then what the last one counted.
const AGAIN: &str = "clear; n=0; for i in $(seq 1 20); do \
    ip link add bond9 type bond && ip link delete bond9 && n=$((n+1)); done; \
    echo \"again $n\"; ip link add bond9 type bond; \
    echo \"counted $(cat /kernel/class/net/bond9/statistics/rx_packets)\"; \
    ip link delete bond9";

/// Waits up to `seconds` until the screen shows `needles`.
fn shows_within(vm: &mut Vm, needles: &[&str], seconds: u64) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        match vm.expect_screen(needles) {
            Err(_) if Instant::now() < deadline => {}
            shown => return shown,
        }
    }
}

/// Waits for the shell of `vm`, then makes the bond there.
fn bond(vm: &mut Vm, host: u8) -> Result<(), String> {
    vm.expect_anywhere("Boot complete.")?;
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    answer_prompt(vm, "#", &set_up(host))?;
    shows_within(vm, &["made 0"], 30)?;
    vm.expect_anywhere("Net: bond0 is a bond")?;
    vm.expect_anywhere("Net: net1 is a port of bond0")
}

fn network_bond(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.boot_peer()?;
    bond(vm, 1)?;
    bond(vm.peer()?, 2)?;
    answer_prompt(vm, "#", AGREED)?;
    answer_prompt(vm.peer()?, "#", AGREED)?;
    // Each hears the other's card at the end of the same cable.
    let heard = ["agreed 2", " net0 (", " net1 ("];
    shows_within(vm, &heard, 90)?;
    let b = vm.peer()?;
    shows_within(b, &heard, 90)?;
    answer_prompt(b, "#", JUMBO)?;
    shows_within(b, &["mtu 9000 9000", "long 3", "tagged 3", "problem \"problem\":null"], 30)?;

    answer_prompt(vm, "#", SERVE)?;
    shows_within(vm, &["serves yes"], 30)?;
    answer_prompt(vm.peer()?, "#", SEND)?;
    vm.peer()?.expect("Net: the lights of net1 blink")?;
    std::thread::sleep(Duration::from_secs(4));
    let before = vm.peer()?.log().lines().count();
    vm.monitor("set_link cable off")?;
    vm.expect("Net: the link of net0 went down")?;
    // LACP's three seconds without a word, and some.
    std::thread::sleep(Duration::from_secs(7));
    vm.monitor("set_link cable on")?;
    vm.expect("Net: the link of net0 is up")?;
    let b = vm.peer()?;
    b.expect("Net: bond0 sends on net0 no more: its link is up, and LACP does not agree on it")?;
    b.expect("Net: bond0 sends on net0")?;
    shows_within(b, &["sent 0"], 60)?;
    let noticed = "Net: the link of net0 went down";
    if b.log().lines().skip(before).any(|line| line.contains(noticed)) {
        return Err("b's card noticed that a's cable was out: LACP was not needed".into());
    }

    answer_prompt(b, "#", COPY)?;
    shows_within(b, &["card0 much", "card1 much", "same 8"], 120)?;
    answer_prompt(b, "#", TRIED)?;
    shows_within(
        b,
        &["tried 4000", "back 9000", "left 0", "cards 52:54:00:12:34:c0 52:54:00:12:34:c1"],
        90,
    )?;
    answer_prompt(b, "#", AGAIN)?;
    shows_within(b, &["again 20", "counted 0"], 60)?;
    if [vm.log(), vm.peer()?.log()].iter().any(|log| log.contains("Radix panic")) {
        return Err("a kernel panicked".into());
    }
    Ok(())
}
