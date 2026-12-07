#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The lab PC's side of containers/lan: it copies lan.sh, the machine's
# steps, beside the images copy-pull-images.sh put in the lab account's
# home as `podman-images`.
#
#   copy-lan.sh MACHINE PORT
#
# MACHINE is the machine's address and PORT the lab PC's port that reaches
# its SSH, as {machine} and {machine-port:22} give them.
set -eu

machine="$1"
port="$2"

key="${XDG_CONFIG_HOME:-$HOME/.config}/dukovo-lab/lab_ed25519"
options="-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o BatchMode=yes"
# shellcheck disable=SC2086
scp -q -P "$port" -i "$key" $options "$(dirname "$0")/lan.sh" "lab@$machine:podman-images/"
echo "copied: lan.sh"
