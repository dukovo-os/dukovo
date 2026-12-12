#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The machine's side of the lab test console/graphical-sign-in: turns the
# graphical sign-in on or off as the Desktop edition's installer does,
# with copies of the service files in /system/settings/spark/services
# that enable sessiond and start consoled with `--graphical 7`. With it
# on, the sign-in hides the people (`show-people = false`), so that the
# test types the account's name whatever accounts the machine has.
#
#   graphical-sign-in.sh on|off
#
# Run as root; the change takes effect at the next start.
set -eu

defaults=/system/resources/default-settings/spark/services
settings=/system/settings/spark/services

case "${1:-}" in
on)
	mkdir -p "$settings"
	while IFS= read -r line; do
		printf '%s\n' "$line"
		case "$line" in
		"program = "*) printf '%s\n' 'arguments = ["--graphical", "7"]' ;;
		esac
	done <"$defaults/consoled.toml" >"$settings/consoled.toml"
	while IFS= read -r line; do
		case "$line" in
		"enabled = false") line="enabled = true" ;;
		esac
		printf '%s\n' "$line"
	done <"$defaults/sessiond.toml" >"$settings/sessiond.toml"
	printf 'show-people = false\n' >/system/settings/session.toml
	service check sessiond consoled
	;;
off)
	rm -f "$settings/consoled.toml" "$settings/sessiond.toml" /system/settings/session.toml
	;;
*)
	echo "graphical-sign-in.sh: say on or off" >&2
	exit 2
	;;
esac
echo "graphical sign-in: $1"
