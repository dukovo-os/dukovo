#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The machine's side of containers/lan: containers with addresses of their
# own on the machine's network (ADR 0944), as root, with Podman's own
# storage and network configuration under /system/state/containers-lan.
#
#   sh lan.sh kind
#   sh lan.sh LAB-PC-ADDRESS PHASE
#
# `kind` says `machine ok: KIND` on the machines the test is for: QEMU, the
# first OptiPlex (10.77.0.2), the Lenovo M75q and the R740 on its fourth
# port, which is where the lab's cable goes; the card is the one that has the
# lab network's address, so another port or another OptiPlex is not taken.
# The Lenovo's product name is its machine type, 11JN..., and its version
# the model's name, ThinkCentre M75q Gen 2.
# The phases take spare addresses of the card's network, which the lab
# leaves free (its DHCP server's range is static), with the router the lab
# PC has, or QEMU's own 10.0.2.2. Machines on the lab network run the test
# at the same time, so each takes a block of ten of its own from its
# address's last number N: .(100 + 10N) to .(109 + 10N), so .120 for the
# OptiPlex at .2, .130 for the Lenovo at .3 and .170 for the R740 at .7.
# QEMU, alone on its own network, takes .120. Phases: `bridge` (macvlan, two
# containers that reach the router and each other), `ipvlan` (two of mode
# l2), `dhcpnet` (a macvlan network whose addresses come from the network's
# DHCP server, which names no subnet, as Podman and hull-network require),
# `dhcp` (a container on it, which has an address if the server has a pool
# for unknown clients, and else fails to start saying that no server
# answered), `down`, which removes what the others made, networks included,
# and `leased`, which says what `dhcp` found: `dhcp lease: ADDRESS`, or why
# there is none. `dhcp` keeps that for `leased` because a machine whose
# network gives no lease skips the test there, which ends it, and `down` is
# to run on every machine first.
set -u

folder=/system/state/containers-lan
live=/system/live/containers-lan
podman="timeout -k 2 120 /applications/io.podman.podman/bin/podman --root $folder/storage --runroot $live/storage --tmpdir $live/libpod --network-config-dir $folder/networks"
# Alpine's BusyBox ping falls back to an ICMP datagram socket, which Podman
# lets a container's root open; upstream BusyBox's opens a raw socket only,
# which needs CAP_NET_RAW, not in Podman's default set on Linux either.
image=docker.io/library/alpine:3.24.4
failed=0

kind() {
	vendor=$(cat /kernel/class/dmi/id/sys_vendor 2> /dev/null)
	product=$(cat /kernel/class/dmi/id/product_name 2> /dev/null)
	version=$(cat /kernel/class/dmi/id/product_version 2> /dev/null)
	card=$(ip -4 -br addr show | awk '$3 ~ /^10\.77\.0\./ { print $1; exit }')
	address=$(ip -4 -br addr show | awk '$3 ~ /^10\.77\.0\./ { print $3; exit }')
	case "$vendor/$product/$version" in
	QEMU*) echo "machine ok: QEMU" ;;
	*OptiPlex*)
		# The first OptiPlex is the lab's 10.77.0.2.
		case "$address" in
		10.77.0.2/*) echo "machine ok: OptiPlex 1" ;;
		*) echo "machine skipped: an OptiPlex that is not the first, $product at $address" ;;
		esac
		;;
	LENOVO/11JN* | *M75q*) echo "machine ok: Lenovo M75q" ;;
	*R740*) echo "machine ok: R740 on $card" ;;
	*) echo "machine skipped: $vendor $product $version" ;;
	esac
}

# The card, its network's first three numbers, and the router.
setup() {
	lab_pc=$1
	card=$(ip -4 -br addr show | awk '$3 ~ /^(10\.77\.0|10\.0\.2)\./ { print $1; exit }')
	address=$(ip -4 -br addr show "$card" | awk '{ print $3 }' | cut -d/ -f1)
	prefix=${address%.*}
	subnet=$prefix.0/24
	if [ "$prefix" = 10.0.2 ]; then
		router=10.0.2.2
		first=120
	else
		router=$lab_pc
		first=$((100 + 10 * ${address##*.}))
	fi
	if [ "$first" -gt 245 ]; then
		echo "containers-lan: FAILED block: $address has no block of ten spare addresses after it"
		exit 1
	fi
	echo "card $card at $address, network $subnet, router $router, containers from $prefix.$first"
}

# at OFFSET: the address OFFSET past the first of the machine's block.
at() {
	echo "$prefix.$((first + $1))"
}

pass() { echo "containers-lan: ok $1: $2"; }
fail() {
	failed=$((failed + 1))
	echo "containers-lan: FAILED $1: $2"
}

# counts NAME: the packets the container NAME's link received and sent,
# from its /proc/net/dev, as "received R sent S".
counts() {
	$podman exec "$1" cat /proc/net/dev 2> /dev/null | awk '/^ *eth0:/ { sub(/^ *eth0:/, ""); printf "received %s sent %s", $2, $10 }'
}

# pings NAME ADDRESS [OTHER]: the container NAME pings ADDRESS, which every
# router and container here answers; OTHER is the container at ADDRESS. A
# failure says what NAME's link, and OTHER's, counted while the ping ran,
# which tells where the packets stopped, and whether four more got through
# after it, which tells a first exchange's loss from a lasting one; the
# step fails either way.
pings() {
	from=$(counts "$1")
	to=${3:+$(counts "$3")}
	if $podman exec "$1" ping -c 2 -W 3 "$2" > /tmp/lan-ping 2>&1; then
		pass "$1-pings-$2" "$(tail -n 1 /tmp/lan-ping)"
		return
	fi
	said="$(tail -n 2 /tmp/lan-ping | tr '\n' ' '); $1 was at $from, then $(counts "$1")"
	if [ -n "${3:-}" ]; then said="$said; $3 was at $to, then $(counts "$3")"; fi
	$podman exec "$1" ping -c 4 -W 2 "$2" > /tmp/lan-ping 2>&1
	fail "$1-pings-$2" "$said; four more: $(grep -F 'packets transmitted' /tmp/lan-ping | tail -n 1)"
}

# serve NAME NETWORK ADDRESS: a container that sleeps, at ADDRESS on
# NETWORK.
serve() {
	$podman run -d --name "$1" --network "$2" --ip "$3" $image sleep 3600 > /tmp/lan-run 2>&1 || fail "start-$1" "$(tail -n 2 /tmp/lan-run | tr '\n' ' ')"
}

mkdir -p "$folder" "$live"
case "$1" in
kind)
	kind
	exit 0
	;;
esac
setup "$1"
case "$2" in
bridge)
	# From nothing: a run that ended early may have left its containers
	# and networks in the state folder.
	$podman rm -f -i a b c d e > /dev/null 2>&1
	$podman network rm -f lanlab lanlabv lanlabd > /dev/null 2>&1
	sh "$(dirname "$0")/pull-or-load.sh" alpine "$image" --root "$folder/storage" --runroot "$live/storage" --tmpdir "$live/libpod" --network-config-dir "$folder/networks"
	$podman network create -d macvlan -o parent="$card" --subnet "$subnet" --gateway "$router" lanlab > /tmp/lan-net 2>&1 && pass net-macvlan "$(tail -n 1 /tmp/lan-net)" || fail net-macvlan "$(tail -n 2 /tmp/lan-net | tr '\n' ' ')"
	serve a lanlab "$(at 0)"
	serve b lanlab "$(at 1)"
	pings a "$router"
	pings a "$(at 1)" b
	pings b "$(at 0)" a
	;;
ipvlan)
	$podman network create -d ipvlan -o parent="$card" --subnet "$subnet" --gateway "$router" lanlabv > /tmp/lan-net 2>&1 && pass net-ipvlan "$(tail -n 1 /tmp/lan-net)" || fail net-ipvlan "$(tail -n 2 /tmp/lan-net | tr '\n' ' ')"
	serve c lanlabv "$(at 2)"
	serve d lanlabv "$(at 3)"
	pings c "$router"
	pings c "$(at 3)" d
	;;
dhcpnet)
	$podman network create -d macvlan -o parent="$card" --ipam-driver dhcp lanlabd > /tmp/lan-net 2>&1 && pass net-dhcp "$(tail -n 1 /tmp/lan-net)" || fail net-dhcp "$(tail -n 2 /tmp/lan-net | tr '\n' ' ')"
	;;
dhcp)
	rm -f "$folder/dhcp"
	if timeout -k 2 90 /applications/io.podman.podman/bin/podman --root "$folder/storage" --runroot "$live/storage" --tmpdir "$live/libpod" --network-config-dir "$folder/networks" run -d --name e --network lanlabd $image sleep 600 > /tmp/lan-run 2>&1; then
		leased=$($podman exec e ip -o -4 addr show eth0 | awk '{ print $4 }' | cut -d/ -f1)
		pass dhcp-lease "$leased"
		echo "dhcp lease: $leased" > "$folder/dhcp"
	elif unanswered=$(grep -E -m 1 'no DHCP lease for .* sent, ' /tmp/lan-run); then
		# Hull's start says how many requests went and that no answer
		# gave a lease; any other failure to start is the test's.
		pass dhcp-asked "${unanswered#*hull: }"
		echo "dhcp no lease: ${unanswered#*hull: }" > "$folder/dhcp"
	else
		fail dhcp-start "$(tail -n 3 /tmp/lan-run | tr '\n' ' ')"
	fi
	;;
down)
	$podman rm -f -i a b c d e > /dev/null 2>&1
	$podman network rm -f lanlab lanlabv lanlabd > /dev/null 2>&1
	remaining=$($podman network ls -q 2> /dev/null | grep -c lanlab)
	if [ "$remaining" = 0 ]; then pass networks-removed "none of ours remain"; else fail networks-removed "$remaining remain"; fi
	;;
leased)
	if [ -f "$folder/dhcp" ]; then cat "$folder/dhcp"; else echo "dhcp unknown: the dhcp phase did not run"; fi
	rm -f "$folder/dhcp"
	exit 0
	;;
esac
if [ "$failed" = 0 ]; then echo "containers-lan: every step passed"; else echo "containers-lan: $failed steps FAILED"; fi
