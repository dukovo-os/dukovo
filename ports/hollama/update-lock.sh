#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Makes package-lock.json again, from Hollama's package.json at the
# recipe's commit as patch 0001 leaves it, when the port moves to a new
# release of Hollama (ADR 0904). It is the one step of the port that
# needs the network, so a person runs it, with git and npm, and the build
# then fetches what the lock pins. Each package is on npm's registry, by
# the address and SHA-512 npm writes.
set -eu

port=$(cd "$(dirname "$0")" && pwd)
field() {
	sed -n "s/^$1 = \"\(.*\)\"\$/\1/p" "$port/recipe.toml" | head -n 1
}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT INT TERM

git init -q "$work/src"
git -C "$work/src" fetch -q --depth 1 "$(field git)" "$(field commit)"
git -C "$work/src" checkout -q FETCH_HEAD
set -- "$port"/patches/0001-*.patch
patch -s -p1 -d "$work/src" <"$1"
# The peers npm would add are the packages the lock already has; without
# --legacy-peer-deps an offline npm ci asks the registry about them.
(cd "$work/src" && npm install --package-lock-only --ignore-scripts \
	--legacy-peer-deps --no-audit --no-fund)
cp "$work/src/package-lock.json" "$port/package-lock.json"
echo "update-lock.sh: wrote $port/package-lock.json"
