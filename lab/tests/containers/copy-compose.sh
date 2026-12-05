#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The lab PC's side of the containers/compose test: it copies the folder
# compose-demo, a Compose file and a Containerfile, into the lab account's
# home as `demo`.
#
#   copy-compose.sh MACHINE PORT
#
# MACHINE is the machine's address and PORT the lab PC's port that reaches
# its SSH, as {machine} and {machine-port:22} give them. A copy a run before
# left is replaced.
set -eu

machine="$1"
port="$2"
here=$(cd "$(dirname "$0")" && pwd)
key="${XDG_CONFIG_HOME:-$HOME/.config}/dukovo-lab/lab_ed25519"
options="-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o BatchMode=yes"
# shellcheck disable=SC2086
ssh -q -p "$port" -i "$key" $options "lab@$machine" 'rm -rf demo'
# shellcheck disable=SC2086
scp -q -r -P "$port" -i "$key" $options "$here/compose-demo" "lab@$machine:demo"
echo "copied: the compose project"
