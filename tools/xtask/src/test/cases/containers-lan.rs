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
//! In a macvlan network with `--ipam-driver dhcp` and no subnet, a container
//! has an address from QEMU's DHCP server, one of 192.168.77.16 to .30,
//! reaches the router, and gives it back when it stops: the hub's dump holds
//! its DHCPRELEASE for the address its DHCPACK gave. QEMU's server takes no
//! release, so a second container would not be given the same address.
//!
//! Podman runs as root through elevate, which runs it in alice's resource
//! domain, `people/alice`, and gives it that domain to make each container's
//! below (ADR 0946): the first step checks an elevated command's domain.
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
    about: "A container has an address of its own on the LAN (ADR 0944), on QEMU's hub joining an e1000e and a user network: in a macvlan network two containers fetch the host's page through the router, reach each other, and the machine reaches them; a network of the mode private has containers that fetch the page and not each other; a given MAC address is the one the LAN sees; ipvlan l2 containers reach the router and each other and the LAN sees the card's MAC address for them, and one of l3 reaches the router through the machine; a container with an IPv6 address reaches the user network's fd77::2; the modes passthru and l3s are refused with their reasons and a network made by alice is refused with missing_rights; a container made again with another MAC address is seen with it; with --ipam-driver dhcp a container takes an address of QEMU's DHCP server, reaches the router and sends a DHCPRELEASE for it when it stops; Podman runs as root through elevate, in alice's resource domain, below which each container's is (ADR 0946)",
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
# unreachable STEP CONTAINER URL: the container fetches nothing from URL:
# wget runs in it and fails, with a status below timeout's 124 and
# Podman's own from 125, so that a container that is not running does not
# pass for one that is cut off.
unreachable() {
	run "$1" $rp exec "$2" wget -q -T 3 -O - "$3"
	if [ "$code" = 0 ]; then
		fail "$1" "fetched $(head -n 1 "$out/$1.out")"
	elif [ "$code" -lt 124 ]; then
		pass "$1" "exit $code: $(grep -v '^exit-status' "$out/$1.out" | tail -n 1)"
	else
		fail "$1" "wget did not run, exit $code: $(grep -v '^exit-status' "$out/$1.out" | tail -n 1)"
	fi
}
case "$phase" in
bridge)
	# 0. An elevated command runs in alice's domain, which it holds to make
	# each container's below.
	run elevated-domain elevate sh -c 'grep "^domain:" /processes/$$/status'
	check elevated-domain '^domain: people/alice$' "$out/elevated-domain.out"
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
	# Podman writes the network as netavark would; the kernel refuses its
	# segment when the first container joins, as a segment on the
	# machine's LAN needs the control right of the machine's network.
	run alice-net podman network create -d macvlan -o parent=$card --subnet $subnet --gateway $gateway lanalice
	exits alice-net 0
	run alice-run podman run --rm --network lanalice $busybox true
	refused alice-run "making the network lan[0-9a-f]{12}: missing_rights"
	run alice-net-rm podman network rm lanalice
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
	# 10. The address of a container comes from the LAN's DHCP server, which
	# gives the machine 192.168.77.15 and the next of its 16 to each new
	# MAC address, and the container gives it back when it stops: the test
	# finds the DHCPRELEASE in the hub's dump, since QEMU's server takes
	# no release and keeps each address for its MAC address. The network
	# names no subnet: the lease gives the prefix and the router.
	run net-landhcp $rp network create -d macvlan -o parent=$card --ipam-driver dhcp landhcp
	exits net-landhcp 0
	run dhcp-start $rp run -d --name dhcp1 --network landhcp $busybox sh -c "mkdir -p /www && echo page-dhcp1 > /www/index.html && exec httpd -f -p 80 -h /www"
	exits dhcp-start 0
	waits dhcp-address 60 sh -c "$rp exec dhcp1 ip -o -4 addr show eth0 | awk '{ print \$4 }' | cut -d/ -f1 | grep -E '^192[.]168[.]77[.]'"
	matches dhcp-lease '^192\.168\.77\.(1[6-9]|2[0-9]|30)$' "$(sed -n 1p "$out/dhcp-address.out")"
	fetch dhcp-host dhcp1 "$page" "$page_text"
	run dhcp-stop $rp stop -t 3 dhcp1
	exits dhcp-stop 0
	run clean-containers $rp rm -f -i a b c d e f g h i dhcp1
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

/// The hub's dump, `<case>.pcap` in the test's folder, which QEMU writes as
/// the frames pass.
fn dump(vm: &Vm) -> Result<Vec<u8>, String> {
    let path = vm.dir().join(format!("{}.pcap", CASE.name));
    std::fs::read(&path).map_err(|err| format!("reading {}: {err}", path.display()))
}

/// The frames of a pcap file: a 24-byte header, then each frame after a
/// 16-byte one whose third word is its length.
fn frames(dump: &[u8]) -> Vec<&[u8]> {
    let mut frames = Vec::new();
    let mut at = 24;
    while at + 16 <= dump.len() {
        let length =
            u32::from_le_bytes([dump[at + 8], dump[at + 9], dump[at + 10], dump[at + 11]]) as usize;
        frames.push(&dump[at + 16..(at + 16 + length).min(dump.len())]);
        at += 16 + length;
    }
    frames
}

/// `bytes` as a MAC address is written, `02:42:c0:a8:4d:34`.
fn mac(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(":")
}

/// `bytes` as an IPv4 address is written.
fn ipv4(bytes: &[u8]) -> String {
    bytes.iter().map(u8::to_string).collect::<Vec<_>>().join(".")
}

/// The IPv4 addresses and MAC addresses of the frames in the hub's dump, in
/// the order they were seen: the sender of an ARP message with the address it
/// says, and the source of an IPv4 packet.
fn senders(dump: &[u8]) -> Vec<(String, String)> {
    let mut seen = Vec::new();
    for frame in frames(dump).into_iter().filter(|frame| frame.len() >= 14) {
        match u16::from_be_bytes([frame[12], frame[13]]) {
            // ARP: the sender's hardware and protocol addresses, unless it
            // is a probe, whose sender address is 0.0.0.0.
            0x0806 if frame.len() >= 42 && frame[28..32] != [0, 0, 0, 0] => {
                seen.push((mac(&frame[22..28]), ipv4(&frame[28..32])));
            }
            0x0800 if frame.len() >= 34 => seen.push((mac(&frame[6..12]), ipv4(&frame[26..30]))),
            _ => {}
        }
    }
    seen
}

/// A DHCP message of the hub's dump (RFC 2131): its type (option 53), the
/// client's hardware address, `ciaddr` and `yiaddr`.
#[derive(Debug, PartialEq)]
struct Dhcp {
    kind: u8,
    client: String,
    ciaddr: String,
    yiaddr: String,
}

/// DHCP's message types of the leases the test reads.
const DHCPACK: u8 = 5;
const DHCPRELEASE: u8 = 7;

/// The names of DHCP's message types, from 1 (RFC 2132, option 53).
const DHCP_KINDS: [&str; 8] =
    ["DISCOVER", "OFFER", "REQUEST", "DECLINE", "ACK", "NAK", "RELEASE", "INFORM"];

/// The most DHCP messages a failure lists.
const DHCP_LISTED: usize = 16;

impl std::fmt::Display for Dhcp {
    /// `DISCOVER 02:42:c0:a8:4d:34`, with the client's address and the one
    /// it is given where they are not 0.0.0.0: `ACK 02:42:c0:a8:4d:34 for
    /// 192.168.77.16`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match DHCP_KINDS.get(usize::from(self.kind).wrapping_sub(1)) {
            Some(name) => write!(f, "{name} {}", self.client)?,
            None => write!(f, "type {} {}", self.kind, self.client)?,
        }
        if self.ciaddr != "0.0.0.0" {
            write!(f, " from {}", self.ciaddr)?;
        }
        if self.yiaddr != "0.0.0.0" {
            write!(f, " for {}", self.yiaddr)?;
        }
        Ok(())
    }
}

/// The DHCP messages `messages` holds, as a failure lists them: the first
/// [`DHCP_LISTED`], and how many more there were.
fn listed(messages: &[Dhcp]) -> String {
    if messages.is_empty() {
        return "none".into();
    }
    let mut said: Vec<String> = messages.iter().take(DHCP_LISTED).map(Dhcp::to_string).collect();
    if messages.len() > DHCP_LISTED {
        said.push(format!("and {} more", messages.len() - DHCP_LISTED));
    }
    said.join(", ")
}

/// The DHCP messages of the hub's dump, in the order they were seen: the
/// UDP datagrams to or from port 67 in IPv4 frames, whose BOOTP message has
/// the magic cookie and a message type.
fn dhcp_messages(dump: &[u8]) -> Vec<Dhcp> {
    let mut messages = Vec::new();
    for frame in frames(dump) {
        if frame.len() < 34 || frame[12..14] != [0x08, 0x00] || frame[23] != 17 {
            continue;
        }
        let udp = 14 + usize::from(frame[14] & 0x0f) * 4;
        let Some(ports) = frame.get(udp..udp + 4) else { continue };
        if ports[..2] != [0, 67] && ports[2..] != [0, 67] {
            continue;
        }
        let Some(bootp) = frame.get(udp + 8..) else { continue };
        if bootp.len() < 240 || bootp[236..240] != [99, 130, 83, 99] {
            continue;
        }
        let mut at = 240;
        let mut kind = None;
        while at < bootp.len() && bootp[at] != 255 {
            if bootp[at] == 0 {
                at += 1;
                continue;
            }
            let Some(&length) = bootp.get(at + 1) else { break };
            if bootp[at] == 53 && length == 1 {
                kind = bootp.get(at + 2).copied();
            }
            at += 2 + usize::from(length);
        }
        if let Some(kind) = kind {
            messages.push(Dhcp {
                kind,
                client: mac(&bootp[28..34]),
                ciaddr: ipv4(&bootp[12..16]),
                yiaddr: ipv4(&bootp[16..20]),
            });
        }
    }
    messages
}

/// The first lease the LAN's server gave a container, the client's MAC
/// address and the address, was given back: the dump holds a DHCPRELEASE
/// from that client for that address.
fn the_lease_was_given_back(dump: &[u8]) -> Result<(), String> {
    let messages = dhcp_messages(dump);
    let Some(lease) = messages.iter().find(|m| m.kind == DHCPACK && m.client != CARD_MAC) else {
        return Err(format!(
            "the hub's dump has no DHCPACK for a container; its DHCP messages: {}",
            listed(&messages)
        ));
    };
    let released = messages.iter().any(|m| {
        m.kind == DHCPRELEASE && m.client == lease.client && m.ciaddr == lease.yiaddr
    });
    if released {
        Ok(())
    } else {
        Err(format!(
            "no DHCPRELEASE from {} for {}, which the server gave it",
            lease.client, lease.yiaddr
        ))
    }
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
    let seen = senders(&dump(vm)?);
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
    let macs = macs_of(&senders(&dump(vm)?), "192.168.77.50");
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
    failed.extend(dump(vm).and_then(|dump| the_lease_was_given_back(&dump)).err());
    if !failed.is_empty() {
        return Err(format!("containers-lan: not every step passed: {}", failed.join(" | ")));
    }
    power_off(vm)
}

/// After the container is made again, the last MAC address the LAN saw for
/// its address is the new one: its first frames, the gratuitous ARP, say it.
fn last_mac_of_a_is_new(vm: &Vm) -> Result<(), String> {
    let seen = senders(&dump(vm)?);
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

    /// A DHCP message of `kind` between `client`, at `ciaddr`, and the
    /// server, which gives `yiaddr`, in a frame from `from`: IPv4 and UDP
    /// with a header of `options` words, then BOOTP with its magic cookie, a
    /// pad and option 53.
    fn dhcp(from: [u8; 6], client: [u8; 6], kind: u8, ciaddr: [u8; 4], yiaddr: [u8; 4], options: u8) -> Vec<u8> {
        let mut body = vec![0x45 + options, 0, 0, 0, 0, 0, 0, 0, 64, 17, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255];
        body.extend(vec![0u8; usize::from(options) * 4]);
        body.extend([0, 68, 0, 67, 0, 0, 0, 0]);
        let mut bootp = vec![0u8; 240];
        bootp[0] = 1;
        bootp[12..16].copy_from_slice(&ciaddr);
        bootp[16..20].copy_from_slice(&yiaddr);
        bootp[28..34].copy_from_slice(&client);
        bootp[236..240].copy_from_slice(&[99, 130, 83, 99]);
        bootp.extend([0, 53, 1, kind, 255]);
        body.extend(bootp);
        frame(from, 0x0800, &body)
    }

    #[test]
    fn the_dump_says_whether_the_first_lease_of_a_container_was_given_back() {
        let card = [0x52, 0x54, 0x00, 0x12, 0x34, 0x77];
        let router = [0x52, 0x55, 0xc0, 0xa8, 0x4d, 0x01];
        let one = [0x02, 0x42, 0xc0, 0xa8, 0x4d, 0x40];
        let none = [0; 4];
        let card_ack = dhcp(router, card, DHCPACK, none, [192, 168, 77, 15], 0);
        let ack = dhcp(router, one, DHCPACK, none, [192, 168, 77, 16], 0);
        // A header with options moves the UDP header along.
        let release = dhcp(one, one, DHCPRELEASE, [192, 168, 77, 16], none, 1);
        let messages = dhcp_messages(&pcap(&[card_ack.clone(), ack.clone(), release.clone()]));
        assert_eq!(messages.len(), 3);
        assert_eq!(
            messages[2],
            Dhcp {
                kind: DHCPRELEASE,
                client: "02:42:c0:a8:4d:40".into(),
                ciaddr: "192.168.77.16".into(),
                yiaddr: "0.0.0.0".into(),
            }
        );
        assert_eq!(the_lease_was_given_back(&pcap(&[card_ack.clone(), ack.clone(), release])), Ok(()));
        // The card's lease is the machine's, and a release of another address
        // is not this one's.
        let wrong = dhcp(one, one, DHCPRELEASE, [192, 168, 77, 17], none, 0);
        let err = the_lease_was_given_back(&pcap(&[card_ack.clone(), ack, wrong])).unwrap_err();
        assert!(err.contains("02:42:c0:a8:4d:40") && err.contains("192.168.77.16"), "{err}");
        // With none for a container, the failure lists what the dump holds.
        let discover = dhcp(one, one, 1, none, none, 0);
        let err = the_lease_was_given_back(&pcap(&[card_ack, discover])).unwrap_err();
        assert_eq!(
            err,
            "the hub's dump has no DHCPACK for a container; its DHCP messages: ACK \
             52:54:00:12:34:77 for 192.168.77.15, DISCOVER 02:42:c0:a8:4d:40"
        );
        assert!(the_lease_was_given_back(&pcap(&[])).unwrap_err().ends_with("messages: none"));
        let any = || "0.0.0.0".to_string();
        let odd = || Dhcp { kind: 9, client: "02".into(), ciaddr: any(), yiaddr: any() };
        let many: Vec<Dhcp> = (0..20).map(|_| odd()).collect();
        assert!(listed(&many).ends_with("type 9 02, and 4 more"), "{}", listed(&many));
        // Other UDP and other frames are no DHCP messages.
        let mut dns = dhcp(one, one, DHCPRELEASE, none, none, 0);
        dns[14 + 20..14 + 24].copy_from_slice(&[0, 53, 0, 53]);
        assert!(dhcp_messages(&pcap(&[dns, arp(one, [192, 168, 77, 16]), vec![0; 20]])).is_empty());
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
        // hull-network refuses a DHCP network that names a subnet.
        let dhcp = SCRIPT.lines().find(|line| line.contains("--ipam-driver dhcp")).unwrap();
        assert!(!dhcp.contains("--subnet") && !dhcp.contains("lan landhcp"), "{dhcp}");
        let create = include_str!("../../../../../userspace/programs/systools/src/hull_network/create.rs");
        assert!(create.contains("ipam driver dhcp set but subnets are"));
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
        // alice's container: the kernel's refusal of the segment, named by
        // the network's first 12 hexadecimal digits, in hull's words.
        let kernel = include_str!("../../../../../userspace/programs/systools/src/hull/assemble/kernel.rs");
        assert!(kernel.contains(r#"format!("making the network {}", spec.name)"#));
        let setup = include_str!("../../../../../userspace/programs/systools/src/hull_network/setup.rs");
        assert!(setup.contains(r#"format!("lan{}", &id[..id.len().min(12)])"#));
        assert!(SCRIPT.contains(r#"refused alice-run "making the network lan[0-9a-f]{12}: missing_rights""#));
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
