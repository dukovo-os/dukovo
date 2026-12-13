#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The lab PC's side of containers/checkpoint and the two migrate tests: it
# builds the checkpoint probe, a static Linux program, with the PC's own C
# compiler, and copies it with checkpoint.sh, the machine's steps, beside the
# images copy-pull-images.sh put in the lab account's home as `podman-images`.
#
#   copy-checkpoint.sh MACHINE PORT
#
# MACHINE is the machine's address and PORT the lab PC's port that reaches
# its SSH, as {machine} and {machine-port:22} give them.
set -eu

machine="$1"
port="$2"

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cc -std=c11 -D_GNU_SOURCE -O2 -pthread -static -o "$work/checkpoint-probe" \
	"$here/../../../userspace/posix/linux/checkpoint-probe.c"
key="${XDG_CONFIG_HOME:-$HOME/.config}/dukovo-lab/lab_ed25519"
options="-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o BatchMode=yes"
# shellcheck disable=SC2086
scp -q -P "$port" -i "$key" $options "$work/checkpoint-probe" "$here/checkpoint.sh" "lab@$machine:podman-images/"
echo "copied: checkpoint-probe and checkpoint.sh"
