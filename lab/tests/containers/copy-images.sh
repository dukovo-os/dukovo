#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The lab PC's side of the containers tests: it copies the files of the
# containers-runtime boot test's disk, busybox and alpine as OCI image
# layouts and the scripts of hull's and hull-monitor's steps, onto the
# machine, into the lab account's home as `containers-disk`.
#
#   copy-images.sh MACHINE PORT
#
# MACHINE is the machine's address and PORT the lab PC's port that reaches
# its SSH, as {machine} and {machine-port:22} give them. The files are
# those `./ob test boot containers-runtime` stages in
# target/containers-runtime/disk; without them the script exits with 77,
# which skips the test.
set -eu

machine="$1"
port="$2"
root=$(cd "$(dirname "$0")/../../.." && pwd)
staged="$root/target/containers-runtime/disk"
key="${XDG_CONFIG_HOME:-$HOME/.config}/dukovo-lab/lab_ed25519"

if [ ! -f "$staged/run-runtime.sh" ]; then
	echo "no images: run ./ob test boot containers-runtime once, which fetches and stages them"
	exit 77
fi
options="-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o BatchMode=yes"
# shellcheck disable=SC2086
ssh -p "$port" -i "$key" $options "lab@$machine" 'rm -rf containers-disk'
# shellcheck disable=SC2086
scp -q -r -P "$port" -i "$key" $options "$staged" "lab@$machine:containers-disk"
echo "copied: images"
