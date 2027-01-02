#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds Rust's standard library for Radix (ADR 0070): the patched library
# of rust-src, as Rust's own build makes it (the sysroot crate, with
# backtraces and unwinding), offline from the crates rust-src vendors and
# the libc crate the recipe names. Installs it as a sysroot for the
# x86_64-unknown-radix target in $TOOLCHAIN/rust, which ob builds programs
# in Rust against, with the patched libc crate beside it, which Cargo for
# Radix gives those programs in place of crates.io's, and what the license
# manifest needs to list the crates such a program links. `ob` runs it (ob(1), PORTS) with PORT_SRC, PORT_BUILD,
# TOOLCHAIN, RUST_TARGET and RUST_TARGET_PATH set, and then checks the libc
# crate against the C library's headers.
#
# The target goes by its name, which rustc finds in RUST_TARGET_PATH. Given
# as a file, its description would become a part of each library's target,
# and only a compiler given the same file could use them: the SDK's, whose
# description names Rust's own linker, could not (ADR 1241).
set -eu

cd "$PORT_SRC"
# The libc crate of crates.io that the recipe names, in place of the one
# rust-src vendors: the lock file takes its version and checksum.
old=0.2.189
new=0.2.191
sum=$(sed -n 's/.*"package":"\([0-9a-f]*\)".*/\1/p' "vendor/libc-$new/.cargo-checksum.json")
rm -rf "vendor/libc-$old"
awk -v old="$old" -v new="$new" -v sum="$sum" '
	/^name = / { libc = ($0 == "name = \"libc\"") }
	libc && $0 == "version = \"" old "\"" { $0 = "version = \"" new "\""; found = 1 }
	libc && /^checksum = / { $0 = "checksum = \"" sum "\"" }
	{ print }
	END { if (!found) exit 1 }
' Cargo.lock >Cargo.lock.new || {
	echo "rust-std: rust-src's Cargo.lock has no libc $old" >&2
	exit 1
}
mv Cargo.lock.new Cargo.lock
# Each program holds std. A shared library of it, which std asks for too, is
# of no use to any: Linux's rustc leaves it out, as it reads the target from a
# file, but Dukovo's, which has the target built in, would link one.
grep -q '^crate-type = \["dylib", "rlib"\]$' std/Cargo.toml
sed -i 's/^crate-type = .*/crate-type = ["rlib"]/' std/Cargo.toml
# The patches change vendored crates, whose files no longer match the
# checksums Cargo was given for them.
for crate in "vendor/libc-$new" vendor/unwinding-0.2.10; do
	sed -i 's/"files":{[^}]*}/"files":{}/' "$crate/.cargo-checksum.json"
done

# Flags meant for other builds must not reach this one. The libraries
# carry LLVM's bitcode too, so that programs can link them with LTO. Their
# panics and debug information name the sources by the names ob gives the
# checkout, not by where it is ($REMAP_RUSTFLAGS, ob(1), PORTS): the
# programs that inline them carry those names, and must not differ between
# machines.
unset CARGO_ENCODED_RUSTFLAGS CARGO_BUILD_TARGET CARGO_TARGET_DIR
target=$RUST_TARGET
us=$(printf '\037')
CARGO_ENCODED_RUSTFLAGS="-Zunstable-options${us}-Zforce-unstable-if-unmarked${us}-Cembed-bitcode=yes${us}${REMAP_RUSTFLAGS:?}" \
	"${CARGO:-cargo}" build --offline --release \
	-p sysroot --features backtrace --target "$target" \
	--target-dir "$PORT_BUILD/target" --jobs "$JOBS"

sysroot="$TOOLCHAIN/rust"
lib="$sysroot/lib/rustlib/$target/lib"
rm -rf "$sysroot"
mkdir -p "$lib" "$sysroot/vendor"
# Each crate's library and its metadata, which Cargo keeps apart.
find "$PORT_BUILD/target/$target/release" \( -name '*.rlib' -o -name '*.rmeta' \) \
	-exec cp {} "$lib/" \;
twice=$(ls "$lib" | sed 's/-[0-9a-f]*\.r[a-z]*$//' | sort | uniq -c | awk '$1 > 2')
if [ -n "$twice" ]; then
	echo "rust-std: crates built more than once: $twice" >&2
	exit 1
fi
cp -r "vendor/libc-$new" "$sysroot/vendor/libc"
# The patched libc crate in place of crates.io's for programs, as Cargo
# for Radix takes it (ob(1), PORTS).
mkdir -p "$sysroot/patches"
cat >"$sysroot/patches/libc-$new.toml" <<EOF
# Written by ports/rust-std: the libc crate $new with its Radix module.
[patch.crates-io.libc-$(echo "$new" | tr . _)]
package = "libc"
path = "$sysroot/vendor/libc"
EOF

# The crates a program on it links, one "name vX.Y.Z (source)|license" line
# each, and the notice files of those rust-src vendors, for the license
# manifest (ADR 0021).
RUSTFLAGS="-Zunstable-options -Zforce-unstable-if-unmarked" "${CARGO:-cargo}" tree --offline -p std \
	--features backtrace,panic-unwind -e normal --target "$target" \
	--prefix none --format '{p}|{l}' | sed 's/ (\*)$//' | sort -u >"$sysroot/crates.txt"
sed -n 's/^\([^ ]*\) v\([^ |]*\)|.*/\1-\2/p' "$sysroot/crates.txt" | while read -r crate; do
	[ -d "vendor/$crate" ] || continue
	mkdir -p "$sysroot/notices/$crate"
	find "vendor/$crate" -maxdepth 1 -type f \( -name 'LICENSE*' -o -name 'LICENCE*' \
		-o -name 'COPYING*' -o -name 'COPYRIGHT*' -o -name 'NOTICE*' \) \
		-exec cp {} "$sysroot/notices/$crate/" \;
done
