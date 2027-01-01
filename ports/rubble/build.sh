#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds a game for Radix with Cargo for Radix ($CARGO_RADIX, ob(1), PORTS)
# from its project in this repository, where it lies: its program and its
# manual pages go into the bundle's folder ($PORT_BUNDLE, ADR 0370), and ob
# adds what the project says of the bundle. The build's own files go to
# $PORT_BUILD, so nothing is written into the project. Lists the crates the
# program links for the bundle's SBOM and licenses, and for ob to hold
# against the recipe's tree. The script is the same for each of the games.
set -eu

game=$(basename "$PORT_DIR")
# Cargo finds the tree's DukUI by games/.cargo/config.toml, from here.
cd "$PORT_DIR/../../userspace/programs/games/$game"
# A lock that DukUI has outgrown is refused, and not filled in with the
# newest crates there are.
cargo metadata --locked --format-version 1 >/dev/null
# The build has a lock of its own, in which Cargo puts the crates patched
# for Radix in place of the published ones.
cp Cargo.lock "$PORT_BUILD/Cargo.lock"
lock="resolver.lockfile-path=\"$PORT_BUILD/Cargo.lock\""
"$CARGO_RADIX" build --release --config "$lock" --target-dir "$PORT_BUILD/radix" --jobs "$JOBS"

mkdir -p "$PORT_BUNDLE/bin"
$STRIP -o "$PORT_BUNDLE/bin/$game" "$PORT_BUILD/radix/$RUST_TARGET/release/$game"
for page in "$PORT_DIR"/*.scd; do
	name=$(basename "$page" .scd)
	mkdir -p "$PORT_BUNDLE/man/man${name##*.}"
	scdoc <"$page" >"$PORT_BUNDLE/man/man${name##*.}/$name"
done

# What the program links, for the bundle's licenses (ADR 0021): not the
# procedural macros, which run while it builds and are not in it.
"$CARGO_RADIX" tree --config "$lock" -e normal,no-proc-macro \
	--prefix none --format '{p}|{l}' >"$PORT_INFO/crates.txt"
cp "$PORT_BUILD/Cargo.lock" "$PORT_INFO/Cargo.lock"
