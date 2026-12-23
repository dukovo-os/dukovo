#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds Zenith Zappers for Radix with Cargo for Radix ($CARGO_RADIX,
# ob(1), PORTS) from the programs' workspace of this repository, where
# it lies, into the bundle's folder ($PORT_BUNDLE, ADR 0370):
# bin/zappers, its icon and its manual page. The build's own files go
# to $PORT_BUILD, so nothing is written into the repository. Lists the
# crates the program links for the bundle's SBOM and licenses, and for
# ob to hold against the recipe's tree.
set -eu

programs="$PORT_DIR/../../userspace/programs"
manifest="$programs/Cargo.toml"
"$CARGO_RADIX" build --manifest-path "$manifest" --release --locked -p zappers \
	--target-dir "$PORT_BUILD/radix" --jobs "$JOBS"
mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man6" "$PORT_BUNDLE/icons"
cp "$PORT_DIR/zappers.svg" "$PORT_BUNDLE/icons/zappers.svg"
$STRIP -o "$PORT_BUNDLE/bin/zappers" "$PORT_BUILD/radix/x86_64-unknown-radix/release/zappers"
scdoc <"$PORT_DIR/zappers.6.scd" >"$PORT_BUNDLE/man/man6/zappers.6"

# What the program links, for the bundle's licenses (ADR 0021): not the
# procedural macros, which run while it builds and are not in it.
"$CARGO_RADIX" tree --manifest-path "$manifest" --locked -p zappers -e normal,no-proc-macro \
	--prefix none --format '{p}|{l}' >"$PORT_INFO/crates.txt"
cp "$programs/Cargo.lock" "$PORT_INFO/Cargo.lock"
