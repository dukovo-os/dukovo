#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Makes package-lock.json again, from Open WebUI's package.json and its own
# lock at the recipe's release, as patch 0001 leaves package.json, when the
# port moves to a new release of Open WebUI (ADR 0935). It is the one step
# of the port that needs the network, so a person runs it, with curl, tar
# and npm, and the build then fetches what the lock pins. Each package is
# on npm's registry, by the address and SHA-512 npm writes. Upstream's lock
# is the start: npm keeps the version it pins for each package that stays,
# and prune-lock.js takes out what no package asks for.
set -eu

port=$(cd "$(dirname "$0")" && pwd)
# The value of the key $1 of the recipe's [source] table, whatever the order
# of the tables.
field() {
	sed -n "/^\[source\]\$/,/^\[/s/^$1 = \"\(.*\)\"\$/\1/p" "$port/recipe.toml" | head -n 1
}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT INT TERM

curl --proto =https --tlsv1.2 -fsSL -o "$work/source.tar.gz" "$(field url)"
echo "$(field sha256)  $work/source.tar.gz" | sha256sum -c --quiet -
mkdir "$work/src"
tar -xzf "$work/source.tar.gz" -C "$work/src" --strip-components=1 --no-same-owner
set -- "$port"/patches/0001-*.patch
patch -s -p1 -d "$work/src" <"$1"
(cd "$work/src" && npm install --package-lock-only --ignore-scripts \
	--no-audit --no-fund)
node "$port/prune-lock.js" "$work/src/package-lock.json"
cp "$work/src/package-lock.json" "$port/package-lock.json"
echo "update-lock.sh: wrote $port/package-lock.json"
