#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The lab PC's side of the container tests that pull images: it copies the
# images NAME... as OCI archives, with pull-or-load.sh, onto the machine,
# into the lab account's home as `podman-images`. A machine on the lab
# network has no way to Docker Hub (ADR 0429), and loads them from there in
# place of a pull.
#
#   copy-pull-images.sh MACHINE PORT NAME...
#
# MACHINE is the machine's address and PORT the lab PC's port that reaches
# its SSH, as {machine} and {machine-port:22} give them. NAME is a test
# fixture, such as alpine, whose archive `ob lab` puts in the folder it names
# in DUKOVO_LAB_IMAGES as NAME.tar. Without it, as when the lab was started
# without `ob lab`, the script exits with 77, which skips the test.
set -eu

machine="$1"
port="$2"
shift 2

images="${DUKOVO_LAB_IMAGES:-}"
for name in "$@"; do
	if [ -z "$images" ] || [ ! -f "$images/$name.tar" ]; then
		echo "no image $name: run the container tests through ./ob lab, which makes them"
		exit 77
	fi
done
key="${XDG_CONFIG_HOME:-$HOME/.config}/dukovo-lab/lab_ed25519"
options="-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o BatchMode=yes"
# shellcheck disable=SC2086
ssh -p "$port" -i "$key" $options "lab@$machine" 'rm -rf podman-images && mkdir podman-images'
files=$(dirname "$0")/pull-or-load.sh
for name in "$@"; do
	files="$files $images/$name.tar"
done
# shellcheck disable=SC2086
scp -q -P "$port" -i "$key" $options $files "lab@$machine:podman-images/"
echo "copied: the images $*"
