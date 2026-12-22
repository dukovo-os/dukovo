#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The lab PC's side of containers/devcontainer: it copies the Linux base's
# bundle and Node.js 24's, and a sample dev container, into the lab account's
# home. copy-bundle.sh takes the last of the lines of a bundle's ID, which for
# Node.js is not 24, so the file is named here.
#
#   copy-devcontainer.sh MACHINE PORT
#
# MACHINE is the machine's address and PORT the lab PC's port that reaches
# its SSH, as {machine} and {machine-port:22} give them. Without the bundles,
# as when the lab was started with an image of its own, the script exits with
# 77, which skips the test.
set -eu

machine="$1"
port="$2"

bundles="${DUKOVO_LAB_BUNDLES:-}"
base=""
node=""
if [ -n "$bundles" ]; then
	for candidate in "$bundles"/org.dukovo.linux-base-*.dkv; do
		[ -f "$candidate" ] && base="$candidate"
	done
	for candidate in "$bundles"/org.nodejs.node-24.*.dkv; do
		[ -f "$candidate" ] && node="$candidate"
	done
fi
if [ -z "$base" ] || [ -z "$node" ]; then
	echo "no bundle of Node.js 24 or the Linux base: run this test through ./ob lab, which packs them"
	exit 77
fi

sample=$(mktemp -d)
trap 'rm -rf "$sample"' EXIT
mkdir "$sample/.devcontainer"
cat > "$sample/.devcontainer/devcontainer.json" <<'JSON'
{
	"name": "lab",
	"image": "docker.io/library/node:24-alpine"
}
JSON

key="${XDG_CONFIG_HOME:-$HOME/.config}/dukovo-lab/lab_ed25519"
options="-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o BatchMode=yes"
# shellcheck disable=SC2086
ssh -q -p "$port" -i "$key" $options "lab@$machine" 'rm -rf lab-devcontainer'
# shellcheck disable=SC2086
scp -q -P "$port" -i "$key" $options "$base" "lab@$machine:org.dukovo.linux-base.dkv"
# shellcheck disable=SC2086
scp -q -P "$port" -i "$key" $options "$node" "lab@$machine:org.nodejs.node.dkv"
# shellcheck disable=SC2086
scp -q -r -P "$port" -i "$key" $options "$sample" "lab@$machine:lab-devcontainer"
echo "copied: the dev container's bundles and sample"
