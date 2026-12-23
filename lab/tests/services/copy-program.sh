#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The lab PC's side of the tests that run a test program the image does not
# hold (ADR 1039): it copies one program, built for Dukovo, or a folder of
# them, onto the machine, into the lab account's home.
#
#   copy-program.sh NAME MACHINE PORT
#
# NAME is the program's or the folder's name, such as dukui-speed, which
# `ob lab` builds into the folder DUKOVO_LAB_PROGRAMS names; MACHINE is the
# machine's address and PORT the lab PC's port that reaches its SSH, as
# {machine} and {machine-port:22} give them. It goes to /users/lab/NAME,
# where no folder of that name is to be. Without the programs, as when the
# lab was started with an image of its own, the script exits with 77, which
# skips the test.
set -eu

name="$1"
machine="$2"
port="$3"

programs="${DUKOVO_LAB_PROGRAMS:-}"
file=""
if [ -n "$programs" ] && [ -e "$programs/$name" ]; then
	file="$programs/$name"
fi
if [ -z "$file" ]; then
	echo "no program $name: run the test through ./ob lab, which builds the test programs"
	exit 77
fi
key="${XDG_CONFIG_HOME:-$HOME/.config}/dukovo-lab/lab_ed25519"

scp -q -r -P "$port" -i "$key" \
	-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o BatchMode=yes \
	"$file" "lab@$machine:$name"
echo "copied: $name"
