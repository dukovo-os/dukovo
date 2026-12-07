// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A container has an address of its own on the machine's LAN (Phase 18 step
//! 7b, ADR 0944). QEMU's hub joins an `e1000e`, the card of the machine, to
//! QEMU's user network, which is the LAN's other host: its router 192.168.77.1,
//! its DHCP server and an IPv6 prefix fd77::/64 whose host is fd77::2. The
//! card is the parent of the networks, which Podman makes as root, for the
//! disks, the Podman bundle and the first runs are `containers-podman`'s. The
//! machine's address is the first QEMU's DHCP server gives, 192.168.77.15.
//! A program of the test, on the host, serves a page, which QEMU's user
//! network carries to a connection to the router's address.
//!
//! In a macvlan network, bridge mode, containers `a` and `b` have 192.168.77.50
//! and .51 and fetch the host's page through the router; `a` fetches `b`'s
//! page and the machine fetches `a`'s. In a second network of the mode
//! private, two containers fetch the host's page and not each other's. A
//! container with the MAC address 02:42:c0:a8:4d:34 sends it as its own on the
//! LAN, and the other containers' addresses go with MACs of their own. The
//! test reads the hub's dump to say what the LAN saw, as the machine has no
//! way to show its neighbors: ip(8) lists none.
//!
//! In an ipvlan network, two containers of mode l2 reach the router and each
//! other, and the LAN sees both with the card's MAC address; one of mode l3
//! reaches the router through the machine. A network with an IPv6 prefix
//! lets a container fetch the host's page at fd77::2. The modes passthru and
//! l3s are refused with their reasons, and a network made by alice is
//! refused when a container is put on it. A container that is made again
//! with another MAC address is seen on the LAN with it, from its first frame.
//! In a macvlan network with `--ipam-driver dhcp`, a container has an address
//! from QEMU's DHCP server, 192.168.77.16 or above, reaches the router, and
//! gives it back when it stops: the next container has the same one.
//!
//! The script runs in phases, and between them the test reads the hub's
//! dump. Every wait is bounded and every command runs under `timeout`. Each
//! check says what it measured on the serial log. The case needs a budget of
//! 1200 seconds: run it with `--timeout 1200`.

use std::io::{Read as _, Write as _};
use std::net::TcpListener;

use super::super::*;
use super::containers_podman::{
    DISKS, PODMAN_FILE, first_run, install, power_off, ready, run_script,
};

/// How long each phase of the script may take, in seconds.
const PHASE_SECONDS: u64 = 900;

/// The card's MAC address, which the hub's dump says frames come from, and
/// the machine's address the DHCP server of the user network gives it.
const CARD_MAC: &str = "52:54:00:12:34:77";
const MACHINE: &str = "192.168.77.15";

/// The MAC addresses the containers are given.
const STATIC_MAC: &str = "02:42:c0:a8:4d:34";
const NEW_MAC: &str = "02:42:c0:a8:4d:35";

/// What the test's page says.
const PAGE: &str = "lan-page";

/// The hub: a user network that is the LAN, a port of the hub for it, and one
/// for the card, whose traffic is dumped to `<case>.pcap`.
const QEMU: &[&str] = &[
    "-netdev",
    "user,id=lan,net=192.168.77.0/24,host=192.168.77.1,ipv6-net=fd77::/64",
    "-netdev",
    "hubport,id=port0,hubid=0,netdev=lan",
    "-netdev",
    "hubport,id=hub0,hubid=0",
    "-device",
    "e1000e,netdev=hub0,mac=52:54:00:12:34:77",
    "-object",
    HUB_DUMP,
];

/// The test.
pub const CASE: Case = Case {
    name: "containers-lan",
    about: "A container has an address of its own on the LAN (ADR 0944), on QEMU's hub joining an e1000e and a user network: in a macvlan network two containers fetch the host's page through the router, reach each other, and the machine reaches them; a network of the mode private has containers that fetch the page and not each other; a given MAC address is the one the LAN sees; ipvlan l2 containers reach the router and each other and the LAN sees the card's MAC address for them, and one of l3 reaches the router through the machine; a container with an IPv6 address reaches the user network's fd77::2; the modes passthru and l3s are refused with their reasons and a network made by alice is refused with missing_rights; a container made again with another MAC address is seen with it; with --ipam-driver dhcp a container takes an address of QEMU's DHCP server, reaches the router and gives the address back when it stops",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "",
    cpus: 2,
    memory: "2G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: QEMU,
    script: containers_lan,
    disks: DISKS,
    second: None,
};

/// The steps of this case: `run-lan.sh PORT PHASE`, where PORT is the host's
/// port of the page, which QEMU carries a connection to the router's to.
const SCRIPT: &str = r#"port=$1
phase=$2
seconds=300
card=net0
gateway=192.168.77.1
subnet=192.168.77.0/24
page="http://$gateway:$port/"
state=/system/state/containers-lan
live=/system/live/containers-lan
options="--root $state/storage --runroot $live/storage --tmpdir $live/libpod --network-config-dir $state/networks"
tool=podman
rp="elevate $tool $options"
run folders elevate mkdir -p "$state" "$live"
# lan NAME [OPTION...]: a macvlan or ipvlan network on the card, over the
# LAN's prefix, which the router is the first host of.
lan() {
	lan_name=$1
	shift
	run "net-$lan_name" $rp network create -o parent=$card --subnet $subnet --gateway $gateway "$@" "$lan_name"
	exits "net-$lan_name" 0
}
# refused STEP TEXT: the last run failed, and said TEXT.
refused() {
	if [ "$code" != 0 ]; then check "$1" "$2" "$out/$run_name.out"; else fail "$1" "was accepted: $(head -n 1 "$out/$run_name.out")"; fi
}
# serve NAME NETWORK ADDRESS [OPTION...]: a container that serves its name,
# at ADDRESS on NETWORK.
serve() {
	serve_name=$1
	serve_network=$2
	serve_address=$3
	shift 3
	run "start-$serve_name" $rp run -d --name "$serve_name" --network "$serve_network" --ip "$serve_address" "$@" $busybox sh -c "mkdir -p /www && echo page-$serve_name > /www/index.html && exec httpd -f -p 80 -h /www"
	exits "start-$serve_name" 0
}
# fetch STEP CONTAINER URL WANT: the container fetches WANT from URL.
fetch() {
	waits "$1" 60 $rp exec "$2" wget -q -T 5 -O - "$3"
	check "$1-page" "^$4\$" "$out/$1.out"
}
# unreachable STEP CONTAINER URL: the container fetches nothing from URL.
unreachable() {
	run "$1" $rp exec "$2" wget -q -T 3 -O - "$3"
	if [ "$code" != 0 ]; then pass "$1" "exit $code: $(grep -v '^exit-status' "$out/$1.out" | tail -n 1)"; else fail "$1" "fetched $(head -n 1 "$out/$1.out")"; fi
}
case "$phase" in
bridge)
	run load $rp load -i "$disk/busybox.tar"
	check load "^Loaded image: $busybox\$" "$out/load.out"
	# 1. A macvlan network in bridge mode: its containers fetch the host's page
	# through the router.
	lan lan -d macvlan
	serve a lan 192.168.77.50
	serve b lan 192.168.77.51
	fetch a-host a "$page" "$page_text"
	# 2. They reach each other, and the machine reaches them.
	fetch a-reaches-b a http://192.168.77.51/ page-b
	waits machine-reaches-a 30 curl -s -m 5 http://192.168.77.50/
	check machine-reaches-a-page '^page-a$' "$out/machine-reaches-a.out"
	# 3. Private mode: the containers fetch the host's page and not each
	# other's.
	lan lanp -d macvlan -o mode=private
	serve c lanp 192.168.77.70
	serve d lanp 192.168.77.71
	fetch c-host c "$page" "$page_text"
	fetch d-host d "$page" "$page_text"
	unreachable private-c-d c http://192.168.77.71/
	unreachable private-d-c d http://192.168.77.70/
	# 4. A MAC address given is the one the container has.
	serve e lan 192.168.77.52 --mac-address 02:42:c0:a8:4d:34
	run e-mac $rp inspect e --format '{{(index .NetworkSettings.Networks "lan").MacAddress}}'
	check e-mac '^02:42:c0:a8:4d:34$' "$out/e-mac.out"
	fetch e-host e "$page" "$page_text"
	;;
ipvlan)
	# 5. Mode l2: the containers reach the router and each other.
	lan lanv -d ipvlan
	serve f lanv 192.168.77.60
	serve g lanv 192.168.77.61
	fetch f-host f "$page" "$page_text"
	fetch g-host g "$page" "$page_text"
	fetch f-reaches-g f http://192.168.77.61/ page-g
	fetch g-reaches-f g http://192.168.77.60/ page-f
	# 6. Mode l3: the machine routes what the container sends.
	lan lanl3 -d ipvlan -o mode=l3
	serve h lanl3 192.168.77.62
	fetch h-host h "$page" "$page_text"
	;;
ipv6)
	# 7. An IPv6 prefix: the container reaches the user network's host.
	run net-lan6 $rp network create -d macvlan -o parent=$card --ipv6 --subnet $subnet --gateway $gateway --subnet fd77::/64 --gateway fd77::1 lan6
	exits net-lan6 0
	serve i lan6 192.168.77.80 --ip6 fd77::50
	fetch i-host6 i "http://[fd77::2]:$port/" "$page_text"
	;;
refusals)
	# 8. What is refused, and why.
	run passthru $rp network create -d macvlan -o parent=$card -o mode=passthru --subnet $subnet --gateway $gateway lanpass
	refused passthru "the macvlan mode passthru is not available"
	run l3s $rp network create -d ipvlan -o parent=$card -o mode=l3s --subnet $subnet --gateway $gateway lanl3s
	refused l3s "the ipvlan mode l3s is not available"
	run alice-load podman load -i "$disk/busybox.tar"
	check alice-load "^Loaded image: $busybox\$" "$out/alice-load.out"
	run alice-net podman network create -d macvlan -o parent=$card --subnet $subnet --gateway $gateway lanalice
	if [ "$code" = 0 ]; then
		run alice-run podman run --rm --network lanalice $busybox true
		refused alice-run missing_rights
		run alice-net-rm podman network rm lanalice
	else
		refused alice-net missing_rights
	fi
	;;
restart)
	# 9. The container is made again with another MAC address, and the LAN
	# sees the address with it.
	run a-rm $rp rm -f a
	exits a-rm 0
	serve a lan 192.168.77.50 --mac-address 02:42:c0:a8:4d:35
	fetch a-again a "$page" "$page_text"
	;;
dhcp)
	# 10. The address of a container comes from the LAN's DHCP server and
	# goes back to it when the container stops.
	lan landhcp -d macvlan --ipam-driver dhcp
	for n in 1 2; do
		run "dhcp$n-start" $rp run -d --name "dhcp$n" --network landhcp $busybox sh -c "mkdir -p /www && echo page-dhcp$n > /www/index.html && exec httpd -f -p 80 -h /www"
		exits "dhcp$n-start" 0
		waits "dhcp$n-address" 60 sh -c "$rp exec dhcp$n ip -o -4 addr show eth0 | awk '{ print \$4 }' | cut -d/ -f1 | grep -E '^192[.]168[.]77[.]'"
		leased=$(sed -n 1p "$out/dhcp$n-address.out")
		matches "dhcp$n-lease" '^192\.168\.77\.(1[5-9]|[2-9][0-9])$' "$leased"
		eval "lease$n=$leased"
		fetch "dhcp$n-host" "dhcp$n" "$page" "$page_text"
		if [ "$n" = 1 ]; then
			run dhcp1-stop $rp stop -t 3 dhcp1
			exits dhcp1-stop 0
			run dhcp1-rm $rp rm dhcp1
			exits dhcp1-rm 0
		fi
	done
	equals dhcp-released "$lease1" "$lease2"
	run clean-containers $rp rm -f -i a b c d e f g h i dhcp2
	run clean-networks $rp network rm -f lan lanp lanv lanl3 lan6 landhcp
	;;
esac
"#;

/// The script with the page's text, which the phases fetch.
fn script_body() -> String {
    format!("page_text={PAGE}\n{SCRIPT}")
}

/// Writes the case's script into `staged`, the folder of the disk of
/// archives.
pub(super) fn stage(staged: &Path) -> Result<(), String> {
    let script = super::containers_podman::script("containers-lan", &script_body())?;
    let file = staged.join("run-lan.sh");
    std::fs::write(&file, script).map_err(|err| format!("writing {}: {err}", file.display()))
}

/// Serves [`PAGE`] to each connection to the host's loopback, in threads that
/// live as long as the test, and says the port.
/// QEMU's user network carries a connection to the router's address to the
/// host's own, so the containers reach the page there.
fn serve_page() -> Result<u16, String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|err| format!("no port for the page: {err}"))?;
    let port = listener.local_addr().map_err(|err| err.to_string())?.port();
    // QEMU's user network reaches the host's IPv6 loopback for fd77::2; a
    // host without IPv6 serves the IPv4 page alone.
    let mut listeners = vec![listener];
    listeners.extend(TcpListener::bind(("::1", port)));
    for listener in listeners {
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut request = [0u8; 1024];
                // The request is not read to its end: the answer is the same.
                let _ = stream.read(&mut request);
                let answer = format!(
                    "HTTP/1.0 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{PAGE}",
                    PAGE.len()
                );
                let _ = stream.write_all(answer.as_bytes());
            }
        });
    }
    Ok(port)
}

/// The IPv4 addresses and MAC addresses of the frames in the hub's dump, in
/// the order they were seen: the sender of an ARP message with the address it
/// says, and the source of an IPv4 packet.
fn senders(dump: &[u8]) -> Vec<(String, String)> {
    let mac = |bytes: &[u8]| {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(":")
    };
    let ip = |bytes: &[u8]| bytes.iter().map(u8::to_string).collect::<Vec<_>>().join(".");
    let mut seen = Vec::new();
    // A pcap file: a 24-byte header, then each frame after a 16-byte one
    // whose third word is its length.
    let mut at = 24;
    while at + 16 <= dump.len() {
        let length =
            u32::from_le_bytes([dump[at + 8], dump[at + 9], dump[at + 10], dump[at + 11]]) as usize;
        let frame = &dump[at + 16..(at + 16 + length).min(dump.len())];
        at += 16 + length;
        if frame.len() < 14 {
            continue;
        }
        match u16::from_be_bytes([frame[12], frame[13]]) {
            // ARP: the sender's hardware and protocol addresses, unless it
            // is a probe, whose sender address is 0.0.0.0.
            0x0806 if frame.len() >= 42 && frame[28..32] != [0, 0, 0, 0] => {
                seen.push((mac(&frame[22..28]), ip(&frame[28..32])));
            }
            0x0800 if frame.len() >= 34 => seen.push((mac(&frame[6..12]), ip(&frame[26..30]))),
            _ => {}
        }
    }
    seen
}

/// The MAC addresses the LAN saw for `address`, each once, in the order
/// first seen.
fn macs_of(seen: &[(String, String)], address: &str) -> Vec<String> {
    let mut macs: Vec<String> = Vec::new();
    for (mac, ip) in seen {
        if ip == address && !macs.contains(mac) {
            macs.push(mac.clone());
        }
    }
    macs
}

/// What the LAN saw for each of `wanted`, an address and the one MAC address
/// it was seen with, as the hub's dump says.
fn the_lan_saw(vm: &Vm, wanted: &[(&str, &str)]) -> Result<(), String> {
    let path = vm.dir().join(format!("{}.pcap", CASE.name));
    let dump =
        std::fs::read(&path).map_err(|err| format!("reading {}: {err}", path.display()))?;
    let seen = senders(&dump);
    let mut wrong = Vec::new();
    for (address, mac) in wanted {
        let macs = macs_of(&seen, address);
        if macs != [mac.to_string()] {
            wrong.push(format!("{address} was seen with {macs:?}, not only {mac}"));
        }
    }
    if wrong.is_empty() { Ok(()) } else { Err(wrong.join("; ")) }
}

/// Whether the first octet of `mac` says it is a unicast address that is
/// locally administered, as the kernel makes a container's.
fn is_made_up(mac: &str) -> bool {
    u8::from_str_radix(&mac[..2], 16).is_ok_and(|first| first & 0b11 == 0b10)
}

/// The container `a` has a MAC address of its own: not the card's, and made
/// up as the kernel makes one.
fn a_has_a_mac_of_its_own(vm: &Vm) -> Result<(), String> {
    let path = vm.dir().join(format!("{}.pcap", CASE.name));
    let dump =
        std::fs::read(&path).map_err(|err| format!("reading {}: {err}", path.display()))?;
    let macs = macs_of(&senders(&dump), "192.168.77.50");
    match macs.as_slice() {
        [one] if one != CARD_MAC && is_made_up(one) => Ok(()),
        other => Err(format!("192.168.77.50 was seen with {other:?}, one made-up MAC was wanted")),
    }
}

/// Runs the phase `phase` of the script and says which of its steps failed,
/// if any: a phase that does not end stops the test.
fn phase(vm: &mut Vm, port: u16, phase: &str) -> Result<Option<String>, String> {
    match run_script(vm, &format!("run-lan.sh {port} {phase}"), "containers-lan", PHASE_SECONDS) {
        Ok(()) => Ok(None),
        Err(err) if err.contains("not every step passed") => Ok(Some(format!("{phase}: {err}"))),
        Err(err) => Err(err),
    }
}

fn containers_lan(vm: &mut Vm, case: &Case) -> Result<(), String> {
    ready(vm, case)?;
    vm.expect_anywhere(&format!("netd: net0 has {MACHINE}/24"))?;
    install(vm, PODMAN_FILE, true)?;
    first_run(vm, "podman --version", "podman version 6.2.1")?;
    first_run(vm, "elevate podman --version", "podman version 6.2.1")?;
    let port = serve_page()?;
    let mut failed = Vec::new();
    failed.extend(phase(vm, port, "bridge")?);
    failed.extend(
        the_lan_saw(vm, &[("192.168.77.52", STATIC_MAC)])
            .and_then(|()| a_has_a_mac_of_its_own(vm))
            .err(),
    );
    failed.extend(phase(vm, port, "ipvlan")?);
    failed.extend(
        the_lan_saw(
            vm,
            &[("192.168.77.60", CARD_MAC), ("192.168.77.61", CARD_MAC), ("192.168.77.62", CARD_MAC)],
        )
        .err(),
    );
    failed.extend(phase(vm, port, "ipv6")?);
    failed.extend(phase(vm, port, "refusals")?);
    failed.extend(phase(vm, port, "restart")?);
    failed.extend(the_lan_saw(vm, &[("192.168.77.52", STATIC_MAC)]).err());
    failed.extend(last_mac_of_a_is_new(vm).err());
    failed.extend(phase(vm, port, "dhcp")?);
    if !failed.is_empty() {
        return Err(format!("containers-lan: not every step passed: {}", failed.join(" | ")));
    }
    power_off(vm)
}

/// After the container is made again, the last MAC address the LAN saw for
/// its address is the new one: its first frames, the gratuitous ARP, say it.
fn last_mac_of_a_is_new(vm: &Vm) -> Result<(), String> {
    let path = vm.dir().join(format!("{}.pcap", CASE.name));
    let dump =
        std::fs::read(&path).map_err(|err| format!("reading {}: {err}", path.display()))?;
    let seen = senders(&dump);
    match seen.iter().rev().find(|(_, ip)| ip == "192.168.77.50") {
        Some((mac, _)) if mac == NEW_MAC => Ok(()),
        other => Err(format!("the last MAC address seen for 192.168.77.50 is {other:?}, not {NEW_MAC}")),
    }
}

#[cfg(test)]
mod tests {
    use super::super::containers_podman::{ARCHIVES, unbounded_calls};
    use super::*;

    /// A pcap file with `frames`.
    fn pcap(frames: &[Vec<u8>]) -> Vec<u8> {
        let mut file = vec![0xd4, 0xc3, 0xb2, 0xa1, 2, 0, 4, 0];
        file.extend([0u8; 16]);
        for frame in frames {
            file.extend([0u8; 8]);
            file.extend((frame.len() as u32).to_le_bytes());
            file.extend((frame.len() as u32).to_le_bytes());
            file.extend(frame);
        }
        file
    }

    /// An Ethernet frame from `mac` of `kind` with `body`.
    fn frame(mac: [u8; 6], kind: u16, body: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0xff; 6];
        bytes.extend(mac);
        bytes.extend(kind.to_be_bytes());
        bytes.extend(body);
        bytes
    }

    /// An ARP message from `mac` and `ip`.
    fn arp(mac: [u8; 6], ip: [u8; 4]) -> Vec<u8> {
        let mut body = vec![0, 1, 8, 0, 6, 4, 0, 1];
        body.extend(mac);
        body.extend(ip);
        body.extend([0u8; 10]);
        frame(mac, 0x0806, &body)
    }

    /// An IPv4 packet from `ip`, which is all that the dump reads of it.
    fn ipv4(mac: [u8; 6], ip: [u8; 4]) -> Vec<u8> {
        let mut body = vec![0x45, 0, 0, 20, 0, 0, 0, 0, 64, 6, 0, 0];
        body.extend(ip);
        body.extend([192, 168, 77, 1]);
        frame(mac, 0x0800, &body)
    }

    #[test]
    fn the_dump_says_which_mac_each_address_was_seen_with() {
        let a = [0x02, 0x42, 0xc0, 0xa8, 0x4d, 0x34];
        let b = [0x02, 0x42, 0xc0, 0xa8, 0x4d, 0x35];
        let dump = pcap(&[
            arp(a, [192, 168, 77, 50]),
            ipv4(a, [192, 168, 77, 50]),
            // A probe says no address.
            arp(b, [0, 0, 0, 0]),
            arp(b, [192, 168, 77, 50]),
            // A short frame is skipped.
            vec![1, 2, 3],
        ]);
        let seen = senders(&dump);
        assert_eq!(seen.len(), 3);
        assert_eq!(
            macs_of(&seen, "192.168.77.50"),
            ["02:42:c0:a8:4d:34".to_string(), "02:42:c0:a8:4d:35".to_string()]
        );
        assert!(macs_of(&seen, "192.168.77.51").is_empty());
        assert_eq!(seen.last().unwrap().0, NEW_MAC);
    }

    #[test]
    fn a_made_up_mac_is_local_and_unicast() {
        assert!(is_made_up("02:42:c0:a8:4d:34") && is_made_up("52:54:00:12:34:77"));
        assert!(!is_made_up("03:42:c0:a8:4d:34") && !is_made_up("00:42:c0:a8:4d:34"));
        assert!(is_made_up(STATIC_MAC) && is_made_up(NEW_MAC));
    }

    #[test]
    fn the_hub_joins_the_user_network_and_the_card_whose_traffic_is_dumped() {
        assert!(QEMU.contains(&"hubport,id=port0,hubid=0,netdev=lan"));
        assert!(QEMU.contains(&"hubport,id=hub0,hubid=0"));
        assert!(QEMU.contains(&format!("e1000e,netdev=hub0,mac={CARD_MAC}").as_str()));
        assert!(QEMU.contains(&HUB_DUMP));
        // The dump's netdev is the card's port, which test.rs names.
        let harness = include_str!("../../test.rs");
        assert!(harness.contains("filter-dump,id=dump,netdev=hub0,file={dump}"));
        assert_eq!((CASE.cpus, CASE.memory), (2, "2G"));
    }

    #[test]
    fn every_call_of_podman_is_bounded_by_timeout() {
        assert_eq!(unbounded_calls(&script_body()), Vec::<String>::new());
    }

    #[test]
    fn the_script_has_a_phase_for_each_part_the_test_runs() {
        for phase in ["bridge)", "ipvlan)", "ipv6)", "refusals)", "restart)", "dhcp)"] {
            assert!(SCRIPT.contains(&format!("\n{phase}\n")), "no phase {phase}");
        }
        let at = |text: &str| SCRIPT.find(text).unwrap_or_else(|| panic!("no {text}"));
        assert!(at("bridge)") < at("ipvlan)") && at("ipvlan)") < at("ipv6)"));
        assert!(at("ipv6)") < at("refusals)") && at("refusals)") < at("restart)"));
        assert!(at("restart)") < at("dhcp)"));
        assert!(SCRIPT.contains("--mac-address 02:42:c0:a8:4d:34"));
        assert!(SCRIPT.contains("--mac-address 02:42:c0:a8:4d:35"));
        assert!(SCRIPT.contains("-o mode=private") && SCRIPT.contains("-o mode=l3"));
        assert!(SCRIPT.contains("the macvlan mode passthru is not available"));
        assert!(SCRIPT.contains("the ipvlan mode l3s is not available"));
        assert!(SCRIPT.contains("--ipam-driver dhcp"));
    }

    #[test]
    fn every_loop_and_wait_is_bounded() {
        assert!(!SCRIPT.contains("while ") && !SCRIPT.contains("until "));
        for wait in SCRIPT.lines().map(str::trim).filter(|line| line.starts_with("waits ")) {
            let seconds: u64 = wait.split(' ').nth(2).unwrap().parse().unwrap();
            assert!((1..=60).contains(&seconds), "{wait}");
        }
        const { assert!(PHASE_SECONDS < 3600) };
        assert_eq!(ARCHIVES, "/volumes/vdc");
    }

    #[test]
    fn the_refusals_are_the_words_hull_network_has() {
        let options = include_str!("../../../../../userspace/programs/systools/src/hull_network/options.rs");
        assert!(options.contains("the macvlan mode passthru is not available"));
        assert!(options.contains("the ipvlan mode l3s is not available"));
    }

    #[test]
    fn the_page_is_served_to_a_connection() {
        let port = serve_page().unwrap();
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(b"GET / HTTP/1.0\r\n\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        assert!(answer.starts_with("HTTP/1.0 200 OK") && answer.ends_with(PAGE), "{answer}");
    }
}
