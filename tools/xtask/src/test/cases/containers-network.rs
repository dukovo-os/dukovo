// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A container of Hull's has a network of its own on the machine's sockets
//! (Phase 18, ADR 0638): a network space, on the segment `default`
//! (10.88.0.0/16, the gateway .1) as Podman's default network is. The
//! second disk of containers-runtime holds busybox as an OCI image layout, a
//! test fixture (credits/oci-fixtures.md), with the scripts, and alice runs
//! them as the first person; bob, whom she makes, runs the seventh step.
//!
//! Two containers, `one` and `two`, each answer on TCP 80 and UDP 5300 with
//! their name, the address they have as their own and the peer's (busybox's
//! tcpsvd and udpsvd). First, each reaches the other by address, by TCP and
//! by UDP, and itself by its own address. Second, both answer on port 80,
//! each its own. Third, a server on 127.0.0.1:9 of one is the loopback of
//! one, which two does not reach. Fourth, a server of the machine at the
//! card's address sees the machine's address as its peer for a connection
//! out of a container, and the container's socket has its address on the
//! segment. Fifth, the gateway: busybox's nslookup is answered through the
//! resolver at the gateway, a machine server on the card's address is
//! reached at the gateway, and one on 127.0.0.1 alone is refused.
//!
//! Sixth, `hull network publish` gives the machine 8080 for TCP port 80 of one
//! and 8053 for UDP port 5300: a program of the machine reaches both at
//! 127.0.0.1, and the container's server sees 127.0.0.1 as its peer. QEMU
//! forwards a port of the host to each, so that the client of this test, on the
//! host, comes in by the card as another machine: it is not answered until
//! alice, elevated, allows the port with `firewall allow` (ADR 0334), and then
//! the container's server sees 10.0.2.2, which is QEMU's, as the peer. Seventh,
//! bob, signed in on the second console, makes a container of his own on the
//! segment default that gets a segment of his own: his first address is the
//! first of alice's, and his server answers there, not hers, while the second
//! of alice's addresses reaches nothing. Eighth, in a container a network
//! made by `unshare --net` has lo alone, down, until `ip link set lo up`, and
//! the container's `ip addr` shows lo and eth0 with its address. Ninth,
//! /proc/net/tcp of each container lists its own listeners only. Tenth, a
//! publish below the person's ports is refused. Eleventh, a program of the
//! machine serves the names of the segment at its gateway, as aardvark-dns does
//! for Podman (ADR 0643, podman-steps' `names`): one's nslookup of its name at
//! the gateway's IPv4 address and at its IPv6 one is answered from the
//! gateway's address, a name it does not have gets its NXDOMAIN, a TCP
//! connection to the gateway's port 53 reaches it, a datagram and a connection
//! from port 80 of the gateway's to one are refused as unreachable, as the
//! program is on the segment at port 53 alone, and another port of the gateway
//! is still carried to the machine; once the program is gone, the machine's
//! resolver answers at the gateway again at the first ask. Twelfth, a port is
//! published for each address of the machine's on its own (ADR 0638): 8081
//! is two's at 127.0.0.1 and one's at the card's address, a second publisher
//! at the same address is refused as occupied, `unpublish` by address leaves
//! the other its own, and 0.0.0.0 does not take what comes to ::1; and a
//! program of a container at a published UDP port reaches no server on the
//! machine's 127.0.0.1. Last, a container that joined the network of one by
//! the path /proc/PID/ns/net is refused the commands `hull network
//! connect`, `disconnect`, `publish` and `unpublish`, which are the maker's of that
//! network to say.
//!
//! Each wait is bounded by 30 seconds, and each command that may not end by
//! 30 as well: a server of the machine is waited for until ss says it
//! listens, asked every 0.2 seconds, and the eleventh step asks the
//! machine's resolver at most ten times. The script says a line for each
//! step that failed, with what it measured, and the eleventh step what it
//! measured in any case, and then that every step passed or how many did
//! not; every step's line is in /tmp/containers-network.txt, and what each
//! command printed is in /tmp/containers-network.
//!
//! Then Podman, installed for everyone from the third disk, runs the
//! script of the fourth as alice, with containers-podman's checks (ADR
//! 0943). A container x on the networks a and b has eth0 and eth1, and
//! reaches y of a and z of b by name and address, while y does not reach z.
//! It has a default route of the metric 100 through each gateway, and
//! eth0's carries its connection to a server of the machine, as ns-probe
//! says from inside. A network made with `--route` gives its container that
//! route with its metric. y resolves x at its address on a and not z, and x
//! resolves both; `podman network connect` and `disconnect` give y eth1 and
//! take it away while it runs, and the machine reaches the port y publishes
//! before, between and after them. On an internal network two containers reach
//! each other by name, and the machine's server, an address beyond and the
//! gateway's port 22 are unreachable. A network of MTU 1400 gives its
//! container that MTU. A VLAN on a bridge network is refused, and so is a
//! container on nine networks, as a network space has eight places. After x
//! fetches 1 MiB from y, `podman stats` and the container's /proc/net/dev
//! each count at least 1 MiB received, within 64 KiB of each other. These
//! steps may take 1800 seconds; without KVM run the case with `--timeout
//! 4500`.

use super::super::console_client::elevated;
use super::super::*;
use super::containers_podman::{
    ARCHIVES_KIB, ARCHIVES_LABEL, BUNDLES_KIB, BUNDLES_LABEL, PODMAN_FILE, ROOM_KIB,
    first_run, install_at, power_off, ready_at, run_script_at,
};
use super::containers_runtime::{VOLUME, run_steps};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};

/// The script the test runs, from the disk, and the programs the containers
/// run, which `containers_runtime::make_disk` puts there.
pub(super) const SCRIPT_FILE: &str = "run-network.sh";
const SERVE_FILE: &str = "net-serve.sh";
const REPLY_FILE: &str = "net-reply.sh";
const HOLD_FILE: &str = "net-hold.sh";
const LISTENERS_FILE: &str = "net-listeners.sh";

/// The files of this test for the disk, each with its text.
pub(super) const FILES: &[(&str, &str)] = &[
    (SCRIPT_FILE, SCRIPT),
    (SERVE_FILE, SERVE),
    (REPLY_FILE, REPLY),
    (HOLD_FILE, HOLD),
    (LISTENERS_FILE, LISTENERS),
];

/// The disk's label: the second virtio disk of containers-runtime.
const LABEL: &str = "IMAGES";

/// The script of the steps of Podman, on the disk of archives.
const PODMAN_FILE_NAME: &str = "run-network-podman.sh";

/// How long each phase of the script may take, in seconds: the first
/// unpacks busybox and starts two containers, and each of the steps in all
/// of them runs a program in a container, which takes a few seconds under
/// emulation.
const START_SECONDS: u64 = 600;
const PUBLISH_SECONDS: u64 = 300;
const BOB_SECONDS: u64 = 600;
const REST_SECONDS: u64 = 600;

/// The ports of the sixth step: the machine's, which the host's are
/// forwarded to by the machine's card, and the containers'.
const TCP_HOST: u16 = 8080;
const UDP_HOST: u16 = 8053;

/// Alice's first container's address on `default`, and the answer of its
/// server to a client that QEMU brings in: the address of QEMU's side of
/// the card as the peer.
const FIRST: &str = "10.88.0.2";
const SECOND: &str = "10.88.0.3";
const QEMU_PEER: &str = "10.0.2.2";

/// How long a client on the host waits for an answer, in seconds, when it
/// should have one, and when it should have none.
const ANSWER_SECONDS: u64 = 30;
const SILENCE_SECONDS: u64 = 4;

/// The password of bob, whom alice makes.
const BOB_PASSWORD: &str = "white-rabbit";

/// The script, `run-network.sh PHASE [ADDRESS...]`, from its own folder on
/// the disk.
const SCRIPT: &str = r#"#!/bin/sh
phase=$1
disk=$(cd "$(dirname "$0")" && pwd)
store=$HOME/containers
bundles=$HOME/bundles
out=/tmp/containers-network
summary=/tmp/containers-network.txt
own=$(id -u)
group=$(id -g)
card=10.0.2.15
gateway=10.88.0.1
gateway6=fd00:88::1
first_ip=10.88.0.2
second_ip=10.88.0.3
mkdir -p "$out" "$bundles" "$store"
failed=0
pass() { echo "containers-network: $1 ok" >> "$summary"; }
fail() {
	failed=$((failed + 1))
	echo "containers-network: $1 FAILED: $2" >> "$summary"
	# The measured value is on the screen, in as many lines as it needs, up
	# to three, without the dollar signs of a pattern, which the test takes
	# for the prompt that ends the script.
	echo "$1 FAILED: $2" | tr -d '$' | tr '\n' ' ' | fold -w 56 | head -n 3 | sed 's/^/containers-network: /'
}
# check STEP PATTERN FILE: a line of FILE matches PATTERN; if not, the
# measured value is the last two lines of FILE.
check() {
	if grep -q -E -e "$2" "$3"; then pass "$1"; else fail "$1" "/$2/ not in: $(tail -n 2 "$3" 2>&1 | tr '\n' ' ')"; fi
}
# status ID WANT: within 30 s, hull state says WANT.
status() {
	i=0
	while [ $i -lt 30 ]; do
		hull state "$1" 2>/dev/null | grep -q "\"status\": \"$2\"" && return 0
		sleep 1
		i=$((i + 1))
	done
	return 1
}
# written FILE TEXT: within 30 s, FILE holds TEXT.
written() {
	i=0
	while [ $i -lt 30 ]; do
		grep -q -e "$2" "$1" 2>/dev/null && return 0
		sleep 1
		i=$((i + 1))
	done
	return 1
}
# listening STEP ADDRESS PORT: within 30 s, a TCP socket of the machine
# listens at ADDRESS:PORT, as ss says, asked every 0.2 s; if not, the
# measured value is what listens.
listening() {
	i=0
	while [ $i -lt 150 ]; do
		listeners | grep -q -F -x "$2:$3" && { pass "$1"; return 0; }
		sleep 0.2
		i=$((i + 1))
	done
	fail "$1" "nothing at $2:$3 after 30 s, only $(listeners | tr '\n' ' ')"
	return 1
}
# listeners: the machine's TCP sockets that listen, ADDRESS:PORT a line.
listeners() {
	ss -t -l -n -H | awk '$1 == "LISTEN" { print $4 }'
}
# measured TEXT: what a step measured, whether it passed or not, in the
# summary and on the screen in one line without dollar signs.
measured() {
	echo "containers-network: measured $1" >> "$summary"
	echo "containers-network: measured $1" | tr -d '$' | cut -c 1-78
}
# answered FILE: the last IPv4 address busybox's nslookup gave in FILE.
answered() {
	sed -n 's/^Address.*[[:blank:]]\([0-9.]*\)$/\1/p' "$1" | tail -n 1
}
# step NAME COMMAND...: the command succeeds.
step() {
	name=$1
	shift
	if timeout -k 2 30 "$@" > "$out/$name.out" 2>&1; then pass "$name"; else fail "$name" "$(tail -n 1 "$out/$name.out")"; fi
}
# inside ID COMMAND...: the command in the container, for at most 30
# seconds.
inside() {
	id=$1
	shift
	timeout -k 2 30 hull exec "$id" "$@" 2>&1
}
# addr ID: the container's address on the default network.
addr() {
	sed -n "/\"id\": \"$1\"/{n;s/.*\"ipv4\": \"\([^\"]*\)\".*/\1/p;q;}" "$out/inspect.json"
}
# addr6 ID: the container's IPv6 address on the default network, the line
# after its IPv4 one.
addr6() {
	sed -n "/\"id\": \"$1\"/{n;n;s/.*\"ipv6\": \"\([^\"]*\)\".*/\1/p;q;}" "$out/inspect.json"
}
# pid ID: the process 1 of the container, as hull state says.
pid() {
	hull state "$1" | sed -n 's/.*"pid": *\([0-9][0-9]*\).*/\1/p'
}
every='{"type": "pid"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}, {"type": "cgroup"}, {"type": "user"}'
space="$every, {\"type\": \"network\"}"
# config NAME ARGS NAMESPACES: a bundle of busybox's layer, read-only, with
# /proc, a /dev and a /tmp of its own and the disk at /probe, that runs sh
# ARGS (the items of a JSON list) as the root of a map of the person's id
# alone, in NAMESPACES (the items of linux.namespaces).
config() {
	mkdir -p "$bundles/$1"
	cat > "$bundles/$1/config.json" <<EOF
{
	"ociVersion": "1.2.0",
	"process": {
		"args": ["sh", $2],
		"env": ["PATH=/usr/sbin:/usr/bin:/sbin:/bin"],
		"cwd": "/",
		"user": {"uid": 0, "gid": 0},
		"noNewPrivileges": true
	},
	"root": {"path": "$store/layers/$busybox", "readonly": true},
	"hostname": "box",
	"mounts": [
		{"destination": "/proc", "type": "proc", "source": "proc"},
		{"destination": "/dev", "type": "tmpfs", "source": "tmpfs"},
		{"destination": "/tmp", "type": "tmpfs", "source": "tmpfs"},
		{"destination": "/probe", "type": "bind", "source": "$disk", "options": ["rbind", "ro"]}
	],
	"linux": {
		"namespaces": [$3],
		"uidMappings": [{"containerID": 0, "hostID": $own, "size": 1}],
		"gidMappings": [{"containerID": 0, "hostID": $group, "size": 1}]
	}
}
EOF
}
# unpack: busybox's layer in the person's store.
unpack() {
	busybox=$(hull image unpack "$disk/busybox" "$store" 2> "$out/unpack.err")
	if [ -n "$busybox" ] && [ -x "$store/layers/$busybox/bin/busybox" ]; then pass unpack; else fail unpack "$(tail -n 1 "$out/unpack.err")"; fi
	echo "$busybox" > "$out/busybox"
}
# serving NAME: a container on its own network, started, whose servers are
# up.
serving() {
	config "$1" "\"/probe/net-serve.sh\", \"$1\"" "$space"
	hull create --bundle "$bundles/$1" "$1" > "$out/$1.log" 2>&1 < /dev/null
	if status "$1" created; then pass "created-$1"; else fail "created-$1" "$(tail -n 1 "$out/$1.log")"; fi
	step "start-$1" hull start "$1"
	if written "$out/$1.log" "^serve: $1 ready"; then pass "serving-$1"; else fail "serving-$1" "$(tail -n 1 "$out/$1.log")"; fi
}
# stopped ID: the container ends at TERM and is deleted.
stopped() {
	step "kill-$1" hull kill "$1" TERM
	if status "$1" stopped; then pass "stopped-$1"; else fail "stopped-$1" "hull state $1 says not stopped"; fi
	step "delete-$1" hull delete "$1"
}
# inspect: the default network and the containers on it, as JSON.
inspect() {
	hull network inspect default > "$out/inspect.json" 2>&1
}

# setup: busybox unpacked, two containers on the default network, started,
# with their addresses.
setup() {
	: > "$summary"
	rm -rf "$out" "$bundles/one" "$bundles/two" "$bundles/joined"
	mkdir -p "$out"
	unpack
	serving one
	serving two
	inspect
	one=$(addr one)
	two=$(addr two)
	if [ "$one" = "$first_ip" ] && [ "$two" = "$second_ip" ]; then pass addresses; else fail addresses "one '$one' two '$two', not $first_ip and $second_ip"; fi
}

# 1. Each reaches the other by address, by TCP and by UDP, and each server
# shows its peer's address, and the TCP server the address it answers at
# (getsockname of the connection). The UDP server's socket is bound to
# any address, which is what it says: recvmsg gives no IP_PKTINFO to name
# the address a datagram came to (docs/deferred.md).
first() {
	inside two sh -c "sleep 1 | nc -w 3 $one 80" > "$out/1-tcp-one"
	inside one sh -c "sleep 1 | nc -w 3 $two 80" > "$out/1-tcp-two"
	inside two sh -c "echo hi | nc -u -w 2 $one 5300" > "$out/1-udp-one"
	inside one sh -c "echo hi | nc -u -w 2 $two 5300" > "$out/1-udp-two"
	check 1-tcp-to-one "^one $one $two\$" "$out/1-tcp-one"
	check 1-tcp-to-two "^two $two $one\$" "$out/1-tcp-two"
	check 1-udp-to-one "^one [0-9.]+ $two\$" "$out/1-udp-one"
	check 1-udp-to-two "^two [0-9.]+ $one\$" "$out/1-udp-two"
}

# 2. Each listens on 80, and both answer, each its own: one reaches its own
# server by its own address and two's by two's.
second() {
	inside one sh -c "sleep 1 | nc -w 3 $one 80" > "$out/2-own"
	check 2-own "^one $one $one\$" "$out/2-own"
	check 2-other "^two $two $one\$" "$out/1-tcp-two"
}

# 3. Each one's loopback is its own: the server on 127.0.0.1:9 of one
# answers one and is not reached from two. busybox's nc does not say why it
# could not connect, so ns-probe connects and says.
third() {
	inside one sh -c "sleep 1 | nc -w 3 127.0.0.1 9" > "$out/3-own"
	inside two /probe/ns-probe name 127.0.0.1 9 > "$out/3-other" 2>&1
	check 3-own "^one-loopback 127.0.0.1 127.0.0.1\$" "$out/3-own"
	check 3-other-refused "^connect: Connection refused\$" "$out/3-other"
}

# 4. Out of a container: a server of the machine at the card's address sees
# the machine's address as its peer, and the container's socket has its
# address on the segment as its own (getsockname, which ns-probe says).
fourth() {
	( echo machine; sleep 4 ) | timeout -k 2 25 nc -nvl "$card" 7000 > /dev/null 2> "$out/4-server" &
	server=$!
	listening 4-listening "$card" 7000
	inside one /probe/ns-probe name "$card" 7000 > "$out/4-client"
	wait $server
	check 4-answered "^read machine\$" "$out/4-client"
	check 4-own-address "^name $one\$" "$out/4-client"
	check 4-peer "^Connection received on $card " "$out/4-server"
}

# 5. The gateway: busybox's nslookup is answered through the resolver at
# the gateway; a machine server on the card's address answers at the
# gateway; one on 127.0.0.1 alone does not.
fifth() {
	( echo gateway; sleep 4 ) | timeout -k 2 25 nc -nvl "$card" 7001 > /dev/null 2> "$out/5-server" &
	card_server=$!
	( echo hidden; sleep 4 ) | timeout -k 2 25 nc -nvl 127.0.0.1 7002 > /dev/null 2> "$out/5-hidden" &
	hidden_server=$!
	listening 5-listening-card "$card" 7001
	listening 5-listening-loopback 127.0.0.1 7002
	inside one nslookup localhost "$gateway" > "$out/5-lookup"
	inside one sh -c "sleep 2 | nc -w 5 $gateway 7001" > "$out/5-card"
	inside one /probe/ns-probe name "$gateway" 7002 > "$out/5-loopback" 2>&1
	wait $card_server
	kill $hidden_server 2> /dev/null
	check 5-resolver "^Address.*127\\.0\\.0\\.1" "$out/5-lookup"
	check 5-card-service "^gateway\$" "$out/5-card"
	check 5-loopback-refused "^connect: Connection refused\$" "$out/5-loopback"
}

# down: the two containers end and are deleted, and the network is empty.
down() {
	stopped one
	stopped two
	inspect
	check no-containers '"containers": \[\]' "$out/inspect.json"
}

case "$phase" in
start)
	setup
	first
	second
	third
	fourth
	fifth
	;;

lab)
	# What a machine of the lab runs: steps 1, 2 and 4.
	setup
	first
	second
	fourth
	;;

publish)
	inspect
	one=$(addr one)
	# 6. The machine's ports for the container's, and a program of the
	# machine reaches them at 127.0.0.1, where the server sees that address
	# as its peer, and its answer comes back. The UDP server says it is
	# bound to any address, as in the first step. The test's client on the
	# host comes after.
	step publish-tcp hull network publish one 8080:80/tcp
	step publish-udp hull network publish one 8053:5300/udp
	sleep 1 | timeout -k 2 20 nc -w 3 127.0.0.1 8080 > "$out/6-tcp" 2>&1
	echo hi | timeout -k 2 20 nc -u -w 2 127.0.0.1 8053 > "$out/6-udp" 2>&1
	check 6-machine-tcp "^one $one 127\\.0\\.0\\.1\$" "$out/6-tcp"
	check 6-machine-udp "^one [0-9.]+ 127\\.0\\.0\\.1\$" "$out/6-udp"
	;;

bob)
	# 7. Bob's container on `default` is on a segment of his own: his first
	# address is the first of alice's, where his server answers with his
	# name, and alice's second address, which is on her segment, reaches
	# nothing.
	: > "$summary"
	rm -rf "$out"
	mkdir -p "$out"
	unpack
	serving bob
	inspect
	check 7-own-address "\"ipv4\": \"$2\"" "$out/inspect.json"
	if [ "$(grep -c '"id"' "$out/inspect.json")" = 1 ]; then pass 7-own-segment; else fail 7-own-segment "$(grep -c '"id"' "$out/inspect.json") containers on his segment"; fi
	inside bob sh -c "sleep 1 | nc -w 3 $2 80" > "$out/7-first"
	inside bob sh -c "sleep 1 | nc -v -w 3 $3 80 2>&1; echo exit \$?" > "$out/7-second"
	check 7-his-server "^bob $2 $2\$" "$out/7-first"
	if grep -q -E -e '^[a-z]+ [0-9.]+ [0-9.]+$' -e '^exit 0$' "$out/7-second"; then fail 7-no-second "$(tr '\n' ' ' < "$out/7-second")"; else pass 7-no-second; fi
	stopped bob
	;;

rest)
	busybox=$(cat "$out/busybox")
	inspect
	one=$(addr one)
	one6=$(addr6 one)
	two=$(addr two)
	# 8. A network made by unshare --net in a container has lo alone, down;
	# ip link set lo up brings it up; ip addr in the container shows lo and
	# eth0 with its address.
	inside one unshare -n sh -c "ip -o link; echo --; ip link set lo up; ip -o link" > "$out/8-unshare"
	inside one ip -o addr > "$out/8-addr"
	check 8-only-lo "^1: lo: <LOOPBACK> " "$out/8-unshare"
	before=$(sed -n '/^--$/q;p' "$out/8-unshare")
	if [ "$(echo "$before" | wc -l)" = 1 ] && echo "$before" | grep -q '^1: lo: '; then pass 8-one-link; else fail 8-one-link "$(tr '\n' ' ' < "$out/8-unshare")"; fi
	if [ "$(sed -n '1,/^--$/!p' "$out/8-unshare" | grep -c '^1: lo: <LOOPBACK,UP')" = 1 ]; then pass 8-lo-up; else fail 8-lo-up "$(tail -n 1 "$out/8-unshare")"; fi
	check 8-addr-lo "lo +inet 127\\.0\\.0\\.1/8" "$out/8-addr"
	check 8-addr-eth0 "eth0 +inet $one/16" "$out/8-addr"

	# 9. /proc/net/tcp of a container lists its own sockets only: the
	# listeners are those of its own servers.
	inside one sh /probe/net-listeners.sh > "$out/9-one"
	inside two sh /probe/net-listeners.sh > "$out/9-two"
	check 9-one "^00000000:0050 0100007F:0009 *\$" "$out/9-one"
	check 9-two "^00000000:0050 00000000:1E61 *\$" "$out/9-two"

	# 10. A publish below the person's ports is refused.
	if timeout -k 2 30 hull network publish one 80:80/tcp > "$out/10-low" 2>&1; then fail 10-low-refused "was accepted"; else check 10-low-refused "missing_rights" "$out/10-low"; fi

	# 11. A program of the machine serves the names of the segment at its
	# gateway, as aardvark-dns does for Podman (ADR 0643): its space's place
	# has the gateway's address; one's nslookup of its name at the gateway,
	# at its IPv4 address and at its IPv6 one, is answered from that
	# address, which nslookup's connected socket takes, and a name it does
	# not have gets NXDOMAIN from it, not the machine's resolver; a TCP
	# connection to the gateway's port 53 reaches it, from one's address to
	# the gateway's; a datagram and a connection from its port 80 of the
	# gateway's to one are unreachable, as it is on the segment at port 53
	# alone; another port of the gateway is still carried to the machine.
	# Once the program is gone, the machine's resolver answers at the
	# gateway again at the first ask: it is asked at most ten times, to say
	# at which.
	/system/tests/posix/podman-steps names default named.test 192.0.2.53 120 > "$out/11-names" 2>&1 &
	names=$!
	if written "$out/11-names" "^names: serving default at $gateway\$"; then pass 11-serving; else fail 11-serving "$(tail -n 1 "$out/11-names")"; fi
	( echo carried; sleep 4 ) | timeout -k 2 25 nc -nvl "$card" 7003 > /dev/null 2> "$out/11-server" &
	card_server=$!
	listening 11-listening "$card" 7003
	inside one sh -c "sleep 2 | nc -w 5 $gateway 7003" > "$out/11-card"
	wait $card_server
	inside one nslookup named.test "$gateway" > "$out/11-lookup"
	inside one nslookup named.test "$gateway6" > "$out/11-lookup6"
	inside one nslookup localhost "$gateway" > "$out/11-other"
	inside one sh -c "sleep 1 | nc -w 3 $gateway 53" > "$out/11-tcp"
	kill $names 2> /dev/null
	wait $names
	check 11-card-service "^carried\$" "$out/11-card"
	check 11-answered "^Address.*192\\.0\\.2\\.53" "$out/11-lookup"
	check 11-asked "^names: udp $one asked A named\\.test: 192\\.0\\.2\\.53\$" "$out/11-names"
	check 11-answered-v6 "^Address.*192\\.0\\.2\\.53" "$out/11-lookup6"
	check 11-asked-v6 "^names: udp $one6 asked A named\\.test: 192\\.0\\.2\\.53\$" "$out/11-names"
	if grep -q -e '^Address.*127\.0\.0\.1' "$out/11-other"; then fail 11-not-the-resolver "$(tr '\n' ' ' < "$out/11-other")"; else check 11-not-the-resolver "^names: udp $one asked A localhost: NXDOMAIN\$" "$out/11-names"; fi
	check 11-tcp "^names $one $gateway\$" "$out/11-tcp"
	check 11-tcp-seen "^names: tcp $one at $gateway\$" "$out/11-names"
	check 11-port-80 "^names: from port 80 of the gateway to $first_ip: udp unreachable, tcp unreachable\$" "$out/11-names"
	asked=0
	while [ $asked -lt 10 ]; do
		asked=$((asked + 1))
		inside one nslookup localhost "$gateway" > "$out/11-again"
		grep -q -e '^Address.*127\.0\.0\.1' "$out/11-again" && break
		sleep 1
	done
	check 11-resolver-again "^Address.*127\\.0\\.0\\.1" "$out/11-again"
	if [ "$asked" = 1 ]; then pass 11-resolver-first-ask; else fail 11-resolver-first-ask "answered at ask $asked of 10"; fi
	measured "11 place $(sed -n 's/^names: serving default at //p' "$out/11-names")"
	measured "11 named.test $(answered "$out/11-lookup"), v6 $(answered "$out/11-lookup6")"
	measured "11 tcp $(head -n 1 "$out/11-tcp")"
	measured "11 port 80 $(sed -n 's/^names: from port 80 of the gateway to [^:]*: //p' "$out/11-names")"
	measured "11 resolver again $(answered "$out/11-again") at ask $asked of 10"

	# 12. Each address of the machine's has a port of its own: 8081 is two's
	# at 127.0.0.1 and one's at the card's address, another container is
	# refused where it is taken, and unpublish by address leaves the other
	# its own. 0.0.0.0 is every IPv4 address and no IPv6 one. A published
	# UDP port answers whom it heard from, and reaches nothing else on the
	# machine's loopback: a server there hears the machine's own datagram
	# as its first, and not the container's before it.
	step 12-publish-loopback hull network publish two 127.0.0.1:8081 80
	step 12-publish-card hull network publish one "$card:8081" 80
	timeout -k 2 30 hull network publish one 127.0.0.1:8081 80 > "$out/12-taken" 2>&1
	check 12-taken "occupied" "$out/12-taken"
	sleep 1 | timeout -k 2 20 nc -w 3 127.0.0.1 8081 > "$out/12-loopback" 2>&1
	sleep 1 | timeout -k 2 20 nc -w 3 "$card" 8081 > "$out/12-card" 2>&1
	check 12-loopback "^two $two 127\\.0\\.0\\.1\$" "$out/12-loopback"
	check 12-card "^one $one " "$out/12-card"
	step 12-unpublish hull network unpublish two 127.0.0.1:8081
	sleep 1 | timeout -k 2 20 nc -w 3 127.0.0.1 8081 > "$out/12-loopback-gone" 2>&1
	sleep 1 | timeout -k 2 20 nc -w 3 "$card" 8081 > "$out/12-card-still" 2>&1
	if grep -q -e '^two ' "$out/12-loopback-gone"; then fail 12-loopback-gone "$(tail -n 1 "$out/12-loopback-gone")"; else pass 12-loopback-gone; fi
	check 12-card-still "^one $one " "$out/12-card-still"
	step 12-publish-all-v4 hull network publish one 0.0.0.0:8082 80
	sleep 1 | timeout -k 2 20 nc -w 3 127.0.0.1 8082 > "$out/12-v4" 2>&1
	sleep 1 | timeout -k 2 20 nc -w 3 ::1 8082 > "$out/12-v6" 2>&1
	check 12-v4 "^one $one 127\\.0\\.0\\.1\$" "$out/12-v4"
	if grep -q -e '^one ' "$out/12-v6"; then fail 12-not-v6 "$(tail -n 1 "$out/12-v6")"; else pass 12-not-v6; fi
	step 12-publish-udp hull network publish one 8054:5301/udp
	timeout -k 2 20 nc -u -l 127.0.0.1 7004 < /dev/null > "$out/12-server" 2>&1 &
	udp_server=$!
	sleep 1
	inside one sh -c "echo stolen | nc -u -p 5301 -w 2 127.0.0.1 7004" > /dev/null
	echo own | timeout -k 2 20 nc -u -w 1 127.0.0.1 7004 > /dev/null 2>&1
	if written "$out/12-server" "^own\$" && ! grep -q stolen "$out/12-server"; then pass 12-machine-loopback; else fail 12-machine-loopback "the server at 127.0.0.1 heard '$(tr '\n' ' ' < "$out/12-server")'"; fi
	kill $udp_server 2> /dev/null

	# A container that joined the network of one by its path may not change
	# it: it is one's to change.
	first=$(pid one)
	config joined '"/probe/net-hold.sh", "joined"' "$(echo "$every, {\"type\": \"network\", \"path\": \"/proc/$first/ns/net\"}")"
	hull create --bundle "$bundles/joined" joined > "$out/joined.log" 2>&1 < /dev/null
	if status joined created; then pass created-joined; else fail created-joined "$(tail -n 1 "$out/joined.log")"; fi
	step start-joined hull start joined
	if written "$out/joined.log" '^serve: joined ready'; then pass serving-joined; else fail serving-joined "$(tail -n 1 "$out/joined.log")"; fi
	for command in "connect default joined" "disconnect default joined" "publish joined 9090:80/tcp" "unpublish joined 9090"; do
		word=${command%% *}
		timeout -k 2 30 hull network $command > "$out/joined-$word" 2>&1
		check "joined-$word" "shares the network of process $first" "$out/joined-$word"
	done
	stopped joined
	down
	;;

down)
	down
	;;
esac

if [ "$failed" -eq 0 ]; then
	echo "containers-network: every step passed"
else
	echo "containers-network: $failed steps FAILED"
fi
"#;

/// What each container runs: the servers that answer, then it waits for
/// TERM, which a process 1 takes only with a handler. `one` has one on its
/// loopback, and `two` one on a port that only it listens on.
const SERVE: &str = r#"#!/bin/sh
trap 'exit 0' TERM
name=$1
tcpsvd 0.0.0.0 80 sh /probe/net-reply.sh "$name" &
udpsvd 0.0.0.0 5300 sh /probe/net-reply.sh "$name" &
case "$name" in
one) tcpsvd 127.0.0.1 9 sh /probe/net-reply.sh "$name-loopback" & ;;
two) tcpsvd 0.0.0.0 7777 sh /probe/net-reply.sh "$name" & ;;
esac
sleep 3
echo "serve: $name ready"
sleep 3600 &
wait
"#;

/// What a server says for one connection or datagram: its container's name,
/// the address its socket has as its own, and the peer's. tcpsvd and udpsvd
/// give the two with their ports in the variables.
const REPLY: &str = r#"#!/bin/sh
local=${TCPLOCALADDR:-$UDPLOCALADDR}
remote=${TCPREMOTEADDR:-$UDPREMOTEADDR}
echo "$1 ${local%:*} ${remote%:*}"
"#;

/// What the container that joined another's network runs: nothing but
/// waiting for TERM.
const HOLD: &str = r#"#!/bin/sh
trap 'exit 0' TERM
echo "serve: $1 ready"
sleep 3600 &
wait
"#;

/// The local addresses of a container's listening sockets, from the table
/// of its own `/proc/net/tcp` (state 0A is LISTEN), sorted, on one line.
const LISTENERS: &str = r#"#!/bin/sh
awk '$4 == "0A" { print $2 }' /proc/net/tcp | sort | tr '\n' ' '
echo
"#;

/// Dukovo's root on Btrfs with room for Podman's bundle and images, the disk
/// `containers-runtime` uses, and the disks of bundles and of archives the
/// Podman cases use: the third and fourth virtio disks.
const DISKS: &[Disk] = &[
    Disk {
        label: image::ROOT_LABEL,
        kib: ROOM_KIB,
        ..btrfs_disk(Bus::Virtio, 512, ROOT_ROOM, root_checked)
    },
    container_images_disk(64 * 1024, LABEL),
    podman_files_disk(BUNDLES_KIB, BUNDLES_LABEL),
    container_archives_disk(ARCHIVES_KIB, ARCHIVES_LABEL),
];

/// Where Spark mounts the disks of bundles and of archives.
const PODMAN_BUNDLES: &str = "/volumes/vdc";
const PODMAN_ARCHIVES: &str = "/volumes/vdd";

/// How long the steps of Podman may take, in seconds.
const PODMAN_SECONDS: u64 = 1800;

/// The steps of Podman on the networks, as alice: `run-network-podman.sh`.
/// Podman's networks are Hull's (ADR 0644), so the checks are of what
/// `podman network` makes: addresses, routes, names, counters and what is
/// refused. The container `x` has the disk of [`FILES`] at /probe, for
/// ns-probe to say which address a connection of its goes out from.
const PODMAN_SCRIPT: &str = r#"seconds=300
card=10.0.2.15
port=7004
probe=/volumes/vdb
run load podman load -i "$disk/busybox.tar"
check load "^Loaded image: $busybox\$" "$out/load.out"
# up NAME NETWORK[,NETWORK] [OPTION...]: a container that serves its name.
up() {
	up_name=$1
	up_network=$2
	shift 2
	run "up-$up_name" podman run -d --name "$up_name" --network "$up_network" "$@" $busybox sh -c "mkdir -p /www && echo page-$up_name > /www/index.html && exec httpd -f -p 80 -h /www"
	exits "up-$up_name" 0
}
# addr CONTAINER INTERFACE: the IPv4 address the container has on the interface.
addr() {
	timeout -k 2 60 podman exec "$1" ip -o -4 addr show "$2" 2> /dev/null | awk '{ print $4 }' | cut -d/ -f1 | head -n 1
}
# gets STEP CONTAINER URL WANT: the container fetches WANT from URL.
gets() {
	waits "$1" 60 podman exec "$2" wget -q -T 5 -O - "$3"
	check "$1-page" "^$4\$" "$out/$1.out"
}
# cut_off STEP CONTAINER URL: the container fetches nothing from URL, and
# says so within the seconds it was given plus the time of an exec.
cut_off() {
	cut_start=$(date +%s)
	run "$1" podman exec "$2" wget -q -T 2 -O - "$3"
	cut_taken=$(($(date +%s) - cut_start))
	if [ "$code" != 0 ]; then pass "$1" "exit $code after $cut_taken s: $(grep -v '^exit-status' "$out/$1.out" | tail -n 1)"; else fail "$1" "fetched $(head -n 1 "$out/$1.out")"; fi
	atmost "$1-time" 30 "$cut_taken"
}
# unreachable STEP CONTAINER URL: the container's wget of URL fails at once
# with ENETUNREACH, as nothing routes it.
unreachable() {
	cut_start=$(date +%s)
	run "$1" podman exec "$2" wget -q -T 2 -O - "$3"
	cut_taken=$(($(date +%s) - cut_start))
	check "$1" "Network is unreachable" "$out/$1.out"
	atmost "$1-time" 30 "$cut_taken"
}
# listening STEP ADDRESS PORT: within 30 s, a TCP socket of the machine
# listens at ADDRESS:PORT, as ss says, asked every 0.2 s.
listening() {
	i=0
	while [ $i -lt 150 ]; do
		if ss -t -l -n -H | awk '$1 == "LISTEN" { print $4 }' | grep -q -F -x "$2:$3"; then pass "$1" "after $i looks"; return 0; fi
		sleep 0.2
		i=$((i + 1))
	done
	fail "$1" "nothing listens at $2:$3 after 30 s"
	return 1
}
# 13. Two networks: x is on both, y on a, z on b.
run net-a podman network create a
exits net-a 0
run net-b podman network create b
exits net-b 0
up y a -p 18080:80
up z b
up x a,b -v "$probe:/probe:ro"
run x-addr podman exec x ip -o -4 addr
check x-eth0 " eth0 +inet 10\.89\." "$out/x-addr.out"
check x-eth1 " eth1 +inet 10\.89\." "$out/x-addr.out"
y_ip=$(addr y eth0)
z_ip=$(addr z eth0)
x_a=$(addr x eth0)
x_b=$(addr x eth1)
matches addresses '^10\.89\.[0-9.]+ 10\.89\.[0-9.]+ 10\.89\.[0-9.]+ 10\.89\.[0-9.]+$' "$y_ip $z_ip $x_a $x_b"
gets x-y-name x http://y/ page-y
gets x-z-name x http://z/ page-z
gets x-y-address x "http://$y_ip/" page-y
gets x-z-address x "http://$z_ip/" page-z
cut_off y-not-z y "http://$z_ip/"
# 14. Routes: a default route through each network's gateway, both of
# netavark's metric for a bridge network, 100; of two of one metric, eth0's,
# first by name, carries what leaves. The machine's server sees the
# machine's address as the peer (ADR 0638), and the container's socket has
# eth0's address as its own, as ns-probe says. A route of --route is set on
# the network's containers with its metric.
run x-route podman exec x ip route
equals x-defaults 2 "$(grep -c -E '^default via .* metric 100( |$)' "$out/x-route.out")"
check x-default-eth0 '^default via [0-9.]+ dev eth0 .*metric 100( |$)' "$out/x-route.out"
check x-default-eth1 '^default via [0-9.]+ dev eth1 .*metric 100( |$)' "$out/x-route.out"
( echo carried; sleep 4 ) | timeout -k 2 25 nc -nvl "$card" "$port" > /dev/null 2> "$out/server.log" &
server=$!
listening x-listening "$card" "$port"
run x-machine podman exec x /probe/ns-probe name "$card" "$port"
wait $server
check x-machine-answered '^read carried$' "$out/x-machine.out"
check x-source "^name $x_a\$" "$out/x-machine.out"
check x-machine-peer "^Connection received on $card " "$out/server.log"
run net-d podman network create --subnet 10.99.0.0/24 --route 198.51.100.0/24,10.99.0.1,50 d
exits net-d 0
up w d
run w-route podman exec w ip route
check w-static-route '^198\.51\.100\.0/24 via 10\.99\.0\.1 dev eth0 .*metric 50( |$)' "$out/w-route.out"
# 15. Names are the network's: y resolves x at its address on a, not z; x
# resolves both.
run y-x podman exec y nslookup x
check y-resolves-x "^Address.*$x_a" "$out/y-x.out"
lacks y-x-not-b "$x_b" "$out/y-x.out"
run y-z podman exec y nslookup z
check y-not-z "NXDOMAIN|can't find|not found" "$out/y-z.out"
run x-z podman exec x nslookup z
check x-resolves-z "^Address.*$z_ip" "$out/x-z.out"
# 16. Connect and disconnect with y running. The port y publishes is its
# network space's, and stays the machine's through both, as netavark
# leaves a network's ports alone when another comes or goes.
# serves STEP: the machine reaches y's server at the port y publishes.
serves() {
	waits "$1" 60 curl -s -m 5 http://127.0.0.1:18080/
	check "$1-page" '^page-y$' "$out/$1.out"
}
serves y-published
run connect podman network connect b y
exits connect 0
run y-addr podman exec y ip -o -4 addr
check y-eth1 " eth1 +inet 10\.89\." "$out/y-addr.out"
gets y-z-connected y "http://$z_ip/" page-z
serves y-published-connected
run disconnect podman network disconnect b y
exits disconnect 0
run y-addr2 podman exec y ip -o -4 addr
lacks y-no-eth1 " eth1 " "$out/y-addr2.out"
cut_off y-z-disconnected y "http://$z_ip/"
serves y-published-disconnected
# 17. Internal: p and q reach each other and the names; nothing outside the
# network is routed, the machine's server and the gateway's port 22 among
# it, as the gateway of an internal network is its name server's port 53
# alone.
run net-c podman network create --internal c
exits net-c 0
up p c
up q c
gets p-q-name p http://q/ page-q
( echo carried; sleep 6 ) | timeout -k 2 40 nc -nvl "$card" "$port" > /dev/null 2> "$out/internal.log" &
server=$!
listening p-listening "$card" "$port"
unreachable p-machine p "http://$card:$port/"
unreachable p-outside p http://192.0.2.7/
run c-gateway podman network inspect c --format '{{range .Subnets}}{{.Gateway}} {{end}}'
c_gateway=$(sed -n 1p "$out/c-gateway.out" | awk '{ print $1 }')
matches c-gateway '^10\.89\.[0-9]+\.1$' "$c_gateway"
unreachable p-gateway-22 p "http://$c_gateway:22/"
kill $server 2> /dev/null
wait $server 2> /dev/null
# 18. MTU.
run net-mtu podman network create -o mtu=1400 m
exits net-mtu 0
up t m
run t-link podman exec t ip link show eth0
check mtu-1400 "mtu 1400" "$out/t-link.out"
# 19. Refusals: a VLAN on a bridge network, and a container on a ninth
# network, as a network space has eight places: the kernel refuses the
# ninth, eth8.
run vlan podman network create -o vlan=7 v7
check vlan-refused "use a macvlan network on a VLAN interface" "$out/vlan.out"
for n in 1 2 3 4 5 6 7 8 9; do
	run "more$n" podman network create "more$n"
	exits "more$n" 0
done
run ninth podman run --rm --network more1,more2,more3,more4,more5,more6,more7,more8,more9 $busybox true
if [ "$code" != 0 ]; then check ninth-refused "joining the network as eth8: no_room" "$out/ninth.out"; else fail ninth-refused "a container on nine networks ran"; fi
# 20. Counters: x fetches 1 MiB from y. podman stats' NET IO and the
# container's /proc/net/dev each count at least 1 MiB received, within 64
# KiB of each other; NET IO has three digits (1.09MB), 5 kB at most off.
run big podman exec y dd if=/dev/zero of=/www/big bs=1024 count=1024
exits big 0
run fetch-big podman exec x wget -q -O /dev/null http://y/big
exits fetch-big 0
run x-dev podman exec x cat /proc/net/dev
dev_rx=$(awk '{ sub(/^ +/, "") } /^eth[0-9]+:/ { sub(/:/, " "); sum += $2 } END { print sum + 0 }' "$out/x-dev.out")
run x-stats podman stats --no-stream --format '{{.NetIO}}' x
stats_rx=$(awk '/B \/ / { n = $1; unit = $1; sub(/[A-Za-z]+$/, "", n); sub(/^[0-9.]+/, "", unit); scale = 1; if (unit == "kB") scale = 1000; if (unit == "MB") scale = 1000000; if (unit == "GB") scale = 1000000000; printf "%d\n", n * scale; exit }' "$out/x-stats.out")
atleast dev-received 1048576 "$dev_rx"
atleast stats-received 1048576 "$stats_rx"
apart=$((stats_rx - dev_rx))
atmost counters-agree 65536 "${apart#-}"
run clean-containers podman rm -f -i x y z w p q t
run clean-networks podman network rm -f a b c d m more1 more2 more3 more4 more5 more6 more7 more8 more9
"#;

/// The script of the steps of Podman, for the disk of archives.
fn podman_script() -> Result<String, String> {
    super::containers_podman::script("containers-network-podman", PODMAN_SCRIPT)
}

/// Writes the script of the steps of Podman into `staged`, the folder of the
/// disk of archives.
pub(super) fn stage_podman(staged: &Path) -> Result<(), String> {
    let file = staged.join(PODMAN_FILE_NAME);
    std::fs::write(&file, podman_script()?)
        .map_err(|err| format!("writing {}: {err}", file.display()))
}

/// The steps of Podman, on the third and fourth disks: installs the bundle
/// for everyone, runs the script and says what failed.
fn podman_steps(vm: &mut Vm) -> Result<Option<String>, String> {
    ready_at(vm, PODMAN_BUNDLES, PODMAN_ARCHIVES)?;
    install_at(vm, PODMAN_BUNDLES, PODMAN_FILE, true)?;
    first_run(vm, "podman --version", "podman version 6.2.1")?;
    match run_script_at(
        vm,
        PODMAN_ARCHIVES,
        PODMAN_FILE_NAME,
        "containers-network-podman",
        PODMAN_SECONDS,
    ) {
        Ok(()) => Ok(None),
        Err(err) if err.contains("not every step passed") => Ok(Some(err)),
        Err(err) => Err(err),
    }
}

/// The test.
pub const CASE: Case = Case {
    name: "containers-network",
    about: "A container of Hull's has a network of its own on the machine's sockets (ADR 0638): two containers on the segment default reach each other by address, by TCP and by UDP, each seeing its own address, and each answers on port 80, each its own; a server on 127.0.0.1 of one is not reached from the other; a server of the machine at the card's address sees the machine's address as the peer of a container's connection, and the container's socket has its address on the segment; the gateway carries port 53 to the resolver, other ports to the card's address, and a server on 127.0.0.1 alone is refused; hull network publish gives 8080 and 8053 on the machine, which a program of the machine reaches at 127.0.0.1 and a client on the host reaches through the card only once firewall allow lets it, the container's server seeing QEMU's 10.0.2.2 as the peer; bob's container gets a segment of his own and reaches none of alice's; unshare --net in a container has lo alone, down, and ip link set lo up brings it up; ip addr shows lo and eth0; /proc/net/tcp lists a container's own sockets; a publish below the person's ports is refused with missing_rights; a program of the machine that serves the names of the segment answers a container's nslookup at the gateway's IPv4 and IPv6 addresses from the gateway's address and takes TCP at its port 53, while it sends from no other port of the gateway's to a container and the gateway's other ports are still carried, and once it is gone the machine's resolver answers there again at the first ask; a port is published for each address of the machine's on its own, and a container's program at a published UDP port reaches no server on the machine's loopback; and a container that joined a network by path may not connect, disconnect, publish or unpublish it; and with Podman, two networks a and b hold a container on both with two addresses and two default routes of metric 100, of which eth0's carries what leaves, a route of --route has its metric, names are answered on their own network only, connect and disconnect work while the container runs and leave the port it publishes, an internal network routes nothing beyond it, an MTU is set, a VLAN on a bridge network and a ninth network for a container are refused, and podman stats and /proc/net/dev count a fetch of 1 MiB",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "",
    cpus: 4,
    memory: "4G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    // The card, whose address is 10.0.2.15 and which QEMU forwards the host's
    // ports to.
    qemu: &["-netdev", "user,id=n0", "-device", "virtio-net-pci,netdev=n0"],
    script: containers_network,
    disks: DISKS,
    second: None,
};

/// A free port on the host's loopback, for QEMU to forward to the guest.
fn free_port() -> Result<u16, String> {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .map(|address| address.port())
        .map_err(|err| format!("no free port: {err}"))
}

/// What the TCP server of the container at the machine's `port` answers
/// within `seconds`: the text it sent, which is empty if the connection
/// ended with none.
///
/// # Errors
///
/// A connection that never came or an answer that never ended, with the
/// seconds it took.
fn ask_tcp(port: u16, seconds: u64) -> Result<String, String> {
    let started = Instant::now();
    let seconds = Duration::from_secs(seconds);
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&address, seconds)
        .map_err(|err| format!("no connection to {address} in {:?}: {err}", started.elapsed()))?;
    stream.set_read_timeout(Some(seconds)).map_err(|err| err.to_string())?;
    // tcpsvd's program answers at once; this only starts the connection.
    let _ = stream.write_all(b"\n");
    let mut text = Vec::new();
    match stream.read_to_end(&mut text) {
        Ok(_) => Ok(String::from_utf8_lossy(&text).trim().to_string()),
        Err(err) if !text.is_empty() => {
            Ok(format!("{} ({err})", String::from_utf8_lossy(&text).trim()))
        }
        Err(err) => Err(format!("no answer from {address} in {:?}: {err}", started.elapsed())),
    }
}

/// What the UDP server answers to one datagram sent to the machine's
/// `port` on the host's loopback, within `seconds`.
///
/// # Errors
///
/// A datagram that was not answered, with the seconds it took.
fn ask_udp(port: u16, seconds: u64) -> Result<String, String> {
    let started = Instant::now();
    let socket = UdpSocket::bind("127.0.0.1:0").map_err(|err| err.to_string())?;
    socket.set_read_timeout(Some(Duration::from_secs(seconds))).map_err(|err| err.to_string())?;
    socket.send_to(b"hi\n", ("127.0.0.1", port)).map_err(|err| err.to_string())?;
    let mut buffer = [0u8; 256];
    let length = socket
        .recv(&mut buffer)
        .map_err(|err| format!("no answer on UDP {port} in {:?}: {err}", started.elapsed()))?;
    Ok(String::from_utf8_lossy(&buffer[..length]).trim().to_string())
}

/// Asks `ask` again, every two seconds, until its answer `fits` or
/// `seconds` have gone, and says what it last measured if not, beside
/// `want`, what fits.
fn answers(
    what: &str,
    want: &str,
    fits: impl Fn(&str) -> bool,
    seconds: u64,
    ask: impl Fn() -> Result<String, String>,
) -> Result<(), String> {
    let started = Instant::now();
    let deadline = started + Duration::from_secs(seconds);
    loop {
        let measured = ask();
        if measured.as_deref().is_ok_and(&fits) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            let said = measured.unwrap_or_else(|err| err);
            return Err(format!(
                "{what}: wanted \"{want}\", measured \"{said}\" after {:?}",
                started.elapsed()
            ));
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// The sixth step's client on the host: QEMU forwards its port to the
/// machine's card, so the machine takes the connection as another machine's,
/// and the firewall decides. Before the rule, nothing answers; after it,
/// each server says QEMU's address was its peer.
fn the_host_reaches_the_published_ports(vm: &mut Vm) -> Result<(), String> {
    let tcp = free_port()?;
    let udp = free_port()?;
    vm.monitor(&format!("hostfwd_add n0 tcp:127.0.0.1:{tcp}-:{TCP_HOST}"))?;
    vm.monitor(&format!("hostfwd_add n0 udp:127.0.0.1:{udp}-:{UDP_HOST}"))?;
    let before = ask_tcp(tcp, SILENCE_SECONDS);
    if let Ok(text) = &before
        && text.contains("one ")
    {
        return Err(format!("the client on the host was answered before the rule: \"{text}\""));
    }
    elevated(vm)?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; elevate firewall allow tcp {TCP_HOST} && elevate firewall allow udp \
             {UDP_HOST} && echo \"allowed $((6 * 7))\""
        ),
    )?;
    vm.expect_screen(&["allowed 42"])?;
    let want = format!("one {FIRST} {QEMU_PEER}");
    let exactly = |text: &str| text == want;
    answers("TCP through the card", &want, exactly, ANSWER_SECONDS, || {
        ask_tcp(tcp, SILENCE_SECONDS)
    })?;
    // The UDP server cannot name the address a datagram came to (no
    // IP_PKTINFO yet, docs/deferred.md): any address before the peer.
    let want = format!("one ADDRESS {QEMU_PEER}");
    let peer = format!(" {QEMU_PEER}");
    let from_qemu = |text: &str| {
        text.strip_prefix("one ")
            .and_then(|rest| rest.strip_suffix(&peer))
            .is_some_and(|address| address.parse::<std::net::Ipv4Addr>().is_ok())
    };
    answers("UDP through the card", &want, from_qemu, ANSWER_SECONDS, || {
        ask_udp(udp, SILENCE_SECONDS)
    })
}

/// The seventh step: alice makes bob, who signs in on the second console
/// and runs the phase `bob` of the script, and the first console is shown
/// again.
fn bob_runs_his_container(vm: &mut Vm) -> Result<(), String> {
    elevated(vm)?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; elevate sh -c 'echo {BOB_PASSWORD} | user add bob'"),
    )?;
    vm.expect_screen(&["Made bob"])?;
    vm.press(&["alt-f2"])?;
    vm.expect_anywhere("consoled: started /system/commands/login on tty2 as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION}")])?;
    answer_prompt(vm, "Name:", "bob")?;
    answer_prompt(vm, "Password:", BOB_PASSWORD)?;
    vm.expect_anywhere("authd: bob signed in on pts/")?;
    let ran = run_steps(
        vm,
        &format!("{SCRIPT_FILE} bob {FIRST} {SECOND}"),
        "containers-network",
        BOB_SECONDS,
    );
    // Alice's console is shown again whatever bob's steps said, and not
    // typed at before it is.
    vm.press(&["alt-f1"])?;
    vm.expect_screen(&["alice@dukovo"])?;
    ran
}

/// Runs the phase `phase` of the script and says which of its steps
/// failed, if any: a phase that does not end stops the test.
fn phase(vm: &mut Vm, phase: &str, seconds: u64) -> Result<Option<String>, String> {
    run_within(vm, &format!("clear; sh {VOLUME}/{SCRIPT_FILE} {phase}"), seconds)?;
    let screen = vm.screen()?;
    if screen.iter().any(|line| line.trim() == "containers-network: every step passed") {
        return Ok(None);
    }
    let failed: Vec<&str> = screen
        .iter()
        .map(|line| line.trim())
        .filter(|line| line.starts_with("containers-network: "))
        .collect();
    Ok(Some(format!("{phase}: {}", failed.join("; "))))
}

/// Each part runs whatever the parts before it said, so that one run shows
/// every step that failed; a part that stops the machine's console stops
/// the test.
fn containers_network(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    vm.expect_anywhere("netd: net0 has 10.0.2.15/24")?;
    let mut failed = Vec::new();
    failed.extend(phase(vm, "start", START_SECONDS)?);
    failed.extend(phase(vm, "publish", PUBLISH_SECONDS)?);
    failed.extend(the_host_reaches_the_published_ports(vm).err());
    failed.extend(bob_runs_his_container(vm).err());
    failed.extend(phase(vm, "rest", REST_SECONDS)?);
    failed.extend(podman_steps(vm)?);
    if !failed.is_empty() {
        return Err(format!("containers-network: not every step passed: {}", failed.join(" | ")));
    }
    power_off(vm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_has_a_phase_for_each_part_the_test_runs() {
        for phase in ["start)", "publish)", "bob)", "rest)"] {
            assert!(SCRIPT.contains(&format!("\n{phase}\n")), "no phase {phase}");
        }
    }

    #[test]
    fn each_step_of_the_design_has_its_checks_in_order() {
        let mut at = 0;
        let steps = [
            "# 1. ", "# 2. ", "# 3. ", "# 4. ", "# 5. ", "# 6. ", "# 7. ", "# 8. ", "# 9. ",
            "# 10. ", "# 11. ", "# 12. ",
        ];
        for step in steps {
            let found =
                SCRIPT[at..].find(step).unwrap_or_else(|| panic!("no step {step} in order"));
            at += found + step.len();
        }
    }

    #[test]
    fn each_wait_and_each_command_is_bounded() {
        assert_eq!(SCRIPT.matches("while [ $i -lt 30 ]").count(), 2);
        assert_eq!(SCRIPT.matches("while [ $i -lt 150 ]").count(), 1);
        assert!(SCRIPT.contains("\t\tsleep 0.2\n"));
        assert!(!SCRIPT.contains("\tsleep 2\n"), "a server is waited for until it listens");
        assert_eq!(SCRIPT.matches("while [ $asked -lt 10 ]").count(), 1);
        assert!(SCRIPT.contains("timeout -k 2 30 hull exec"));
    }

    #[test]
    fn the_name_server_is_podman_steps_and_ends_before_the_resolver_is_asked_again() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../userspace/posix/podman-steps.c");
        let source = std::fs::read_to_string(&source).expect("userspace/posix/podman-steps.c");
        assert!(source.contains("strcmp(argv[1], \"names\")"));
        assert!(source.contains("printf(\"names: serving %s at %s\\n\", segment, at)"));
        let serving = SCRIPT.find("podman-steps names default named.test 192.0.2.53 ").unwrap();
        let gone = SCRIPT.find("kill $names").unwrap();
        let again = SCRIPT.find("check 11-resolver-again").unwrap();
        assert!(serving < gone && gone < again);
        assert!(SCRIPT.contains("^names: serving default at $gateway\\$"));
    }

    #[test]
    fn the_name_server_is_asked_at_both_addresses_and_says_what_its_port_80_did() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../userspace/posix/podman-steps.c");
        let source = std::fs::read_to_string(&source).expect("userspace/posix/podman-steps.c");
        assert!(source.contains("#define PROBE_PORT 80\n"));
        assert!(source.contains("\"names: from port %d of the gateway to %s: udp %s, tcp %s\\n\""));
        assert!(SCRIPT.contains(
            "^names: from port 80 of the gateway to $first_ip: udp unreachable, tcp unreachable\\$"
        ));
        assert!(SCRIPT.contains("gateway6=fd00:88::1\n"));
        assert!(SCRIPT.contains("nslookup named.test \"$gateway6\""));
        assert!(SCRIPT.contains("check 11-asked-v6 \"^names: udp $one6 asked A "));
    }

    #[test]
    fn the_programs_the_script_runs_are_on_the_disk() {
        for (file, _) in FILES.iter().skip(1) {
            let named = format!("/probe/{file}");
            assert!(SCRIPT.contains(&named) || SERVE.contains(&named), "{file}");
        }
        assert_eq!(FILES.len(), 5);
    }

    #[test]
    fn the_published_ports_are_the_ones_the_script_publishes() {
        assert!(SCRIPT.contains(&format!("publish one {TCP_HOST}:80/tcp")));
        assert!(SCRIPT.contains(&format!("publish one {UDP_HOST}:5300/udp")));
    }

    #[test]
    fn the_addresses_are_the_first_two_of_the_segment() {
        assert_eq!((FIRST, SECOND), ("10.88.0.2", "10.88.0.3"));
        assert!(SCRIPT.contains("gateway=10.88.0.1"));
    }

    #[test]
    fn the_disk_is_the_one_containers_runtime_makes() {
        assert_eq!(DISKS[1].fat, CONTAINER_IMAGES);
        assert_eq!(DISKS.len(), 4);
    }

    #[test]
    fn the_steps_of_podman_follow_the_design_in_order() {
        let mut at = 0;
        for step in ["# 13. ", "# 14. ", "# 15. ", "# 16. ", "# 17. ", "# 18. ", "# 19. ", "# 20. "] {
            let found = PODMAN_SCRIPT[at..].find(step).unwrap_or_else(|| panic!("no {step}"));
            at += found + step.len();
        }
        assert!(PODMAN_SCRIPT.contains("-o mtu=1400") && PODMAN_SCRIPT.contains("--internal c"));
        // netavark's metric of a bridge network is 100 for every network.
        assert!(PODMAN_SCRIPT.contains("equals x-defaults 2"));
        assert!(!PODMAN_SCRIPT.contains("metric 101"));
    }

    #[test]
    fn the_refusals_are_the_words_hull_network_and_the_kernel_give() {
        let options = include_str!("../../../../../userspace/programs/systools/src/hull_network/options.rs");
        let kernel = include_str!("../../../../../userspace/programs/systools/src/hull/assemble/kernel.rs");
        let errors = include_str!("../../../../../abi/errors.ridl");
        assert!(options.contains("\"use a macvlan network on a VLAN interface\""));
        assert!(PODMAN_SCRIPT.contains("check vlan-refused \"use a macvlan network on a VLAN interface\""));
        // A ninth place is refused by join_place, which Hull names so.
        assert!(kernel.contains("failed(&format!(\"joining the network as {}\", place.name))"));
        assert!(errors.contains("no_room = 13"));
        assert!(PODMAN_SCRIPT.contains("\"joining the network as eth8: no_room\""));
        // The gateway of a route on a bridge network is the network's own.
        assert!(PODMAN_SCRIPT.contains("--subnet 10.99.0.0/24 --route 198.51.100.0/24,10.99.0.1,50"));
    }

    #[test]
    fn the_probe_is_the_disk_of_containers_runtime_with_ns_probe() {
        // The disk containers-runtime makes holds the helper beside these
        // scripts, and it is mounted at VOLUME.
        assert!(PODMAN_SCRIPT.contains(&format!("probe={VOLUME}\n")));
        let helper = super::super::containers_runtime::HELPER_FILE;
        assert!(PODMAN_SCRIPT.contains(&format!("/probe/{helper} name \"$card\" \"$port\"")));
    }

    #[test]
    fn the_calls_of_podman_are_bounded() {
        let script = podman_script().unwrap();
        assert_eq!(super::super::containers_podman::unbounded_calls(&script), Vec::<String>::new());
        for line in PODMAN_SCRIPT.lines().filter(|line| line.trim_start().starts_with("while ")) {
            assert!(line.contains("-lt "), "{line}");
        }
        assert!(!PODMAN_SCRIPT.contains("until "));
        assert_eq!((CASE.cpus, CASE.memory), (4, "4G"));
        assert_eq!((PODMAN_BUNDLES, PODMAN_ARCHIVES), ("/volumes/vdc", "/volumes/vdd"));
    }
}
