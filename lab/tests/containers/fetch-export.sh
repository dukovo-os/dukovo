#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The lab PC's side of containers/migrate-export: it copies the checkpoint
# the machine exported, and the pre-dump it was taken after, to the lab PC's
# cache, named for the machine's address, where containers/migrate-import
# finds them. The lab's runner has no
# test that spans two machines, so the PC carries the file between the two
# tests, which run one after the other.
#
#   fetch-export.sh MACHINE PORT
#
# MACHINE is the machine's address and PORT the lab PC's port that reaches
# its SSH, as {machine} and {machine-port:22} give them. The cache is
# DUKOVO_LAB_MIGRATE, or dukovo-lab/migrate under the user's cache folder.
set -eu

machine="$1"
port="$2"

folder="${DUKOVO_LAB_MIGRATE:-${XDG_CACHE_HOME:-$HOME/.cache}/dukovo-lab/migrate}"
mkdir -p "$folder"
key="${XDG_CONFIG_HOME:-$HOME/.config}/dukovo-lab/lab_ed25519"
options="-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o BatchMode=yes"
# shellcheck disable=SC2086
scp -q -P "$port" -i "$key" $options "lab@$machine:ck-export.tar" "$folder/export-$machine.tar"
# shellcheck disable=SC2086
scp -q -P "$port" -i "$key" $options "lab@$machine:ck-export-pre.tar" "$folder/export-$machine-pre.tar"
echo "fetched: export-$machine.tar $(wc -c < "$folder/export-$machine.tar") bytes"
