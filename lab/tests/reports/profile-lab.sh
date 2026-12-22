#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The machine's end of the hardware-profile lab test, run there as root.
#
#   profile-lab.sh leaks FILE
#   profile-lab.sh send
#   profile-lab.sh read FILE
#   profile-lab.sh delete
#
# leaks gathers this machine's serial numbers, from hwinfo, lsblk and the
# kernel's files, its MAC addresses and its host name, unless it is the one
# every machine starts with, and says whether FILE has any of them. It never prints one: a lab run's log
# is sent on. send drafts a profile and sends it. read compares the text of
# the profile sent last with FILE, and delete takes that profile away.
set -eu

# The letters and digits of the input, in lowercase: a serial number is the
# same with and without its spaces, dashes and colons.
squeezed() {
	tr -cd '[:alnum:]' | tr '[:upper:]' '[:lower:]'
}

# The value of the member $1 in the JSON of the file $2.
member() {
	sed -n "s/.*\"$1\":\"\([^\"]*\)\".*/\1/p" "$2"
}

# The ID of the profile sent last, which the list has first.
last_sent() {
	hardware share list --json | grep -o '"sent":\[{"id":"[0-9a-f]*' | grep -o '[0-9a-f]\{32\}'
}

# Serial numbers and MAC addresses, one a line. A machine need not have
# each of these files.
numbers() {
	hwinfo --serials > hwinfo.txt || echo "hwinfo gives no serial number" >&2
	sed -nE 's/^ *(Serial number|UUID): *//p; s/.*, serial number ([^,]*).*/\1/p' hwinfo.txt
	rm -f hwinfo.txt
	lsblk -dn -o SERIAL
	for file in /kernel/block/*/device/serial /kernel/bus/usb/devices/*/serial \
		/kernel/class/dmi/id/*serial* /kernel/class/dmi/id/product_uuid \
		/kernel/class/net/*/address /etc/machine-id; do
		if [ -f "$file" ]; then
			cat "$file"
		fi
	done
}

case "$1" in
leaks)
	text=$(squeezed < "$2")
	looked=0
	found=0
	numbers > numbers.txt
	while read -r value; do
		value=$(printf '%s' "$value" | squeezed)
		# A shorter one is in too many texts, and a loopback's address
		# is all zeros.
		case $value in
		?????*) ;;
		*) continue ;;
		esac
		case $value in
		*[!0]*) ;;
		*) continue ;;
		esac
		looked=$((looked + 1))
		case $text in
		*"$value"*) found=$((found + 1)) ;;
		esac
	done < numbers.txt
	rm -f numbers.txt
	if [ "$looked" = 0 ]; then
		echo "no serial number or address was found to look for"
		exit 1
	fi
	name=$(hostname)
	if [ "$name" != dukovo ] && grep -qiwF -e "$name" "$2"; then
		echo "the host name is in the text"
		exit 1
	fi
	if [ "$found" != 0 ]; then
		echo "$found of $looked serial numbers and addresses are in the text"
		exit 1
	fi
	echo "$looked serial numbers and addresses and the host name: none in the text"
	;;
send)
	hardware share draft --json > draft.json
	hardware share send "$(member draft draft.json)" --sha256 "$(member sha256 draft.json)" --json
	;;
read)
	hardware share text "$(last_sent)" | cmp - "$2"
	echo "the machine kept the same bytes"
	;;
delete)
	hardware share delete "$(last_sent)"
	;;
*)
	echo "usage: profile-lab.sh leaks FILE | send | read FILE | delete"
	exit 2
	;;
esac
