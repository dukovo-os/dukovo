#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The lab PC's side of containers/migrate-import: it copies the checkpoints
# that containers/migrate-export left in the lab PC's cache, each with its
# pre-dump, for the machines at the addresses given, onto this machine, into the lab account's home as
# `podman-images`.
#
#   put-export.sh MACHINE PORT SOURCE...
#
# MACHINE is the machine's address and PORT the lab PC's port that reaches
# its SSH, as {machine} and {machine-port:22} give them; each SOURCE is the
# address of a machine whose export to copy, such as 10.77.0.2. A SOURCE
# without a file is passed over, which skips that step of the test, but the
# first must have one: with none, the script exits with 77, which skips the
# test.
set -eu

machine="$1"
port="$2"
shift 2

folder="${DUKOVO_LAB_MIGRATE:-${XDG_CACHE_HOME:-$HOME/.cache}/dukovo-lab/migrate}"
key="${XDG_CONFIG_HOME:-$HOME/.config}/dukovo-lab/lab_ed25519"
options="-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o BatchMode=yes"
if [ ! -f "$folder/export-$1.tar" ] || [ ! -f "$folder/export-$1-pre.tar" ]; then
	echo "no export of $1: run containers/migrate-export on that machine first"
	exit 77
fi
for source in "$@"; do
	if [ -f "$folder/export-$source.tar" ] && [ -f "$folder/export-$source-pre.tar" ]; then
		# shellcheck disable=SC2086
		scp -q -P "$port" -i "$key" $options "$folder/export-$source.tar" "$folder/export-$source-pre.tar" \
			"lab@$machine:podman-images/"
		echo "copied: export-$source.tar"
	fi
done
