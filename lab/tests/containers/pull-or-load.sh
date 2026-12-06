#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The machine's side of copy-pull-images.sh: gives Podman the image REF,
# pulled from Docker Hub where the machine reaches it, and otherwise loaded
# from the archive NAME.tar the lab PC copied beside this script, as on the
# lab network, which has no way out (ADR 0429). It says which it did, and the
# image has its full name either way.
#
#   sh pull-or-load.sh [--leave] NAME REF [OPTION...]
#
# With --leave, an image the machine can pull is left for the command that
# needs it to pull, as Compose's `up` does. Each OPTION goes to Podman before
# its command, such as `--root` for a service's own storage.
set -eu

leave=0
if [ "$1" = --leave ]; then
	leave=1
	shift
fi
name="$1"
ref="$2"
shift 2
podman=/applications/io.podman.podman/bin/podman

if host registry-1.docker.io > /dev/null 2>&1; then
	if [ "$leave" = 1 ]; then
		echo "$ref from Docker Hub, left to be pulled"
	else
		"$podman" "$@" pull --quiet "$ref" > /dev/null
		echo "pulled $ref from Docker Hub"
	fi
else
	"$podman" "$@" load --quiet --input "$(dirname "$0")/$name.tar" > /dev/null
	echo "loaded $ref from the lab PC"
fi
