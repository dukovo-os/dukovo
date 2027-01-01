#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The machine's side of the lab test console/desktop-hardware, run as the
# lab account while its desktop shows.
#
#   desktop-hardware.sh ready         keeps the account's settings aside, and
#                                     has the desktop begin with none
#   desktop-hardware.sh turn DEGREES  has the first screen turned, as Settings
#                                     writes it: the file is replaced whole
#   desktop-hardware.sh turned        says what the file has of the turn now
#   desktop-hardware.sh back          puts the account's settings back
set -eu

file=$HOME/.config/windowd.json
aside=$HOME/.config/windowd.json.before-the-test

case "${1:-}" in
ready)
	mkdir -p "$HOME/.config"
	[ ! -e "$file" ] || mv "$file" "$aside"
	rm -rf "$HOME/pictures/screenshots"
	;;
turn)
	card=$(hardware screens --json | sed 's/.*"cards":\[{"name":"\([^"]*\)".*/\1/')
	printf '{"screens":{"%s/0":{"turn":%s}}}\n' "$card" "$2" >"$file.next"
	mv "$file.next" "$file"
	echo "asked for a turn of $2 on $card/0"
	;;
turned)
	if grep -q '"turn":[ ]*[1-9]' "$file" 2>/dev/null; then echo "it is turned"; else echo "it is not turned"; fi
	exit 0
	;;
back)
	rm -f "$file"
	[ ! -e "$aside" ] || mv "$aside" "$file"
	;;
*)
	echo "desktop-hardware.sh: say ready, turn DEGREES, turned or back" >&2
	exit 2
	;;
esac
echo "desktop-hardware: $1"
