#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds maturin (ADR 0914) for the build machine and installs it into
# $TOOLCHAIN/maturin/bin. Cargo fetches the crates maturin's Cargo.lock
# names, each pinned there by its checksum, except target-lexicon, which
# is the patched crate of the rust-crates port (ADR 0080), so that maturin
# parses x86_64-unknown-radix. Only the features a wheel's build needs: no
# Zig and no Windows cross compiler, no uploading, no scaffolding.
# maturin builds a wheel with the program that runs it: the wheel builder
# gives it CARGO=x86_64-radix-cargo and --target x86_64-unknown-radix.
set -eu

cd "$PORT_SRC/maturin-1.16.0"
unset CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_TARGET RUSTFLAGS
crate="$TOOLCHAIN/rust/crates/target-lexicon-0.13.5"
[ -d "$crate" ] || {
	echo "maturin: the rust-crates port has no target-lexicon 0.13.5" >&2
	exit 1
}
cargo build --release --no-default-features \
	--config "patch.crates-io.target-lexicon.path=\"$crate\"" \
	--target-dir "$PORT_BUILD/target" --jobs "$JOBS"

rm -rf "$TOOLCHAIN/maturin"
mkdir -p "$TOOLCHAIN/maturin/bin"
install -m 755 "$PORT_BUILD/target/release/maturin" "$TOOLCHAIN/maturin/bin/maturin"
