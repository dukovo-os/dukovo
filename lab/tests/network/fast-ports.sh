#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The lab PC's end of the tests of a machine's fast ports, as root:
#
#	fast-ports.sh one PORT    one port, for network/fast-port
#	fast-ports.sh bond PORT   two ports in a bond with LACP, for
#	                          network/bond-lacp
#
# It takes the lab PC's Ethernet ports of 10 Gb/s and more that have a link
# and no address: those are cabled to the machine under test and nothing
# else. They get 198.18.0.1/24, of the range kept for measurements (RFC
# 2544), and iperf3 listens there on PORT. It says "fast ports ready", keeps
# the ports' names in the file `ports`, and runs until the lab ends it, which
# puts the ports back as they were. A lab PC without such ports ends with 77,
# as `fast-ports.sh look 1` or `look 2` does, which changes nothing.
set -eu

bond="dlab$$"
taken=

# The names of the ports it may take.
free_ports() {
	for card in /sys/class/net/*; do
		name=${card##*/}
		[ -e "$card/device" ] && [ ! -e "$card/master" ] || continue
		[ "$(cat "$card/carrier" 2> /dev/null || echo 0)" = 1 ] || continue
		[ "$(cat "$card/speed" 2> /dev/null || echo 0)" -ge 10000 ] || continue
		[ -z "$(ip -4 -o address show dev "$name")" ] || continue
		echo "$name"
	done
}

# Keeps NetworkManager, where it has the port $1, from setting it up itself,
# and notes that it had it, for the end.
from_manager() {
	command -v nmcli > /dev/null || return 0
	[ "$(nmcli -g GENERAL.NM-MANAGED device show "$1" 2> /dev/null)" = yes ] || return 0
	nmcli device set "$1" managed no
	echo "$1" >> managed
}

take_away() {
	trap - EXIT TERM INT
	ip link del "$bond" 2> /dev/null || true
	for name in $taken; do
		ip address flush dev "$name" 2> /dev/null || true
		ip link set "$name" mtu 1500 up 2> /dev/null || true
	done
	for name in $(cat managed); do
		nmcli device set "$name" managed yes || true
	done
}

mode=$1
case $mode in
look) wanted=$2 ;;
one) wanted=1 ;;
bond) wanted=2 ;;
*)
	echo "fast-ports.sh: $mode is not look, one or bond"
	exit 1
	;;
esac
free_ports | head -n "$wanted" > ports
if [ "$(wc -l < ports)" -lt "$wanted" ]; then
	echo "the lab PC has fewer than $wanted free ports of 10 Gb/s with a link"
	exit 77
fi
[ "$mode" != look ] || exit 0

taken=$(cat ports)
: > managed
trap take_away EXIT
trap 'exit 0' TERM INT
for name in $taken; do
	from_manager "$name"
done
if [ "$mode" = bond ]; then
	ip link add "$bond" type bond mode 802.3ad miimon 100 lacp_rate fast \
		xmit_hash_policy layer3+4
	for name in $taken; do
		ip link set "$name" down
		ip link set "$name" master "$bond"
	done
	card=$bond
else
	card=$taken
fi
ip link set "$card" mtu 9000 up
ip address add 198.18.0.1/24 dev "$card"
iperf3 --server --bind 198.18.0.1 --port "$2" > iperf3.log 2>&1 &
sleep 1
kill -0 $! || { cat iperf3.log; exit 1; }
echo "fast ports ready: $(tr '\n' ' ' < ports)"
while :; do
	sleep 1
done
