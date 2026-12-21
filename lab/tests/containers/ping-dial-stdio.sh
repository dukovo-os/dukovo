#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The lab PC's side of containers/devcontainer: it asks the Docker API of the
# machine /_ping over `docker system dial-stdio` through SSH, as a Docker
# client given DOCKER_HOST=ssh:// does, and prints the answer's body.
#
#   ping-dial-stdio.sh MACHINE PORT
#
# MACHINE is the machine's address and PORT the lab PC's port that reaches
# its SSH, as {machine} and {machine-port:22} give them.
set -eu

machine="$1"
port="$2"
key="${XDG_CONFIG_HOME:-$HOME/.config}/dukovo-lab/lab_ed25519"
options="-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o BatchMode=yes"

# The input stays open while the answer comes, as dial-stdio ends with it.
# shellcheck disable=SC2086
answer=$({
	printf 'GET /_ping HTTP/1.1\r\nHost: d\r\n\r\n'
	sleep 30
} | ssh -q -p "$port" -i "$key" $options "lab@$machine" docker system dial-stdio)
echo "ping: $(printf '%s\n' "$answer" | tail -n 1)"
