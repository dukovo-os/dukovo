#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds mdBook for Radix with Cargo for Radix ($CARGO_RADIX, ob(1),
# PORTS) into the bundle's folder ($PORT_BUNDLE, ADR 0370): bin/mdbook.
# Lists the crates it links for the bundle's SBOM and licenses.
set -eu

cd "$PORT_SRC"
"$CARGO_RADIX" build --release --bin mdbook --target-dir "$PORT_BUILD/radix" \
	--jobs "$JOBS"
mkdir -p "$PORT_BUNDLE/bin"
$STRIP -o "$PORT_BUNDLE/bin/mdbook" "$PORT_BUILD/radix/x86_64-unknown-radix/release/mdbook"

# What the program links, for the bundle's licenses (ADR 0021): not the
# procedural macros, which run while it builds and are not in it.
"$CARGO_RADIX" tree -e normal,no-proc-macro --prefix none --format '{p}|{l}' \
	>"$PORT_INFO/crates.txt"
cp Cargo.lock "$PORT_INFO/Cargo.lock"
