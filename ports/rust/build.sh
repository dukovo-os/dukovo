#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds Rust's compiler and tools to run on Dukovo (ob(1), PORTS; ADR
# 1442), with Rust's own build, x.py, offline from the crates its source
# vendors. The pinned toolchain is of the same version, so it builds all of
# them at once (build.local-rebuild): no compiler is built to build the
# compiler. LLVM is ports/llvm's, in the compiler's library.
#
# The bundle is a Rust toolchain as rustup lays one out. rustc finds its
# libraries beside itself, and a program's start files, C library and
# compiler-rt's builtins with the standard library in
# lib/rustlib/x86_64-unknown-radix/lib, so that only the linker is
# another bundle's (rust-lld, ports/llvm).
set -eu

radix=x86_64-unknown-radix
llvm="$PORT_INFO/../llvm/for-rust"

# Lets Cargo take the vendored crate $1, whose files a patch changed: they
# no longer match the checksums it was given for them.
accept_changes() {
	sed -i 's/"files":{[^}]*}/"files":{}/' "$1/.cargo-checksum.json"
}

cd "$PORT_SRC"
# The source holds LLVM's too, which ports/llvm builds from the commit its
# recipe pins. They must be the same: the release's number alone would not
# tell, as Rust adds fixes to it.
sum=$(sh "$PORT_DIR/../llvm/source-sum.sh" src/llvm-project)
if [ "$sum" != "$(cat "$llvm/source.sum")" ]; then
	echo "rust: ports/llvm is not at the commit of this source's src/llvm-project" >&2
	exit 1
fi
rm -rf src/llvm-project

# The crates that know Radix, as every other program in Rust has them, in
# place of those the source vendors (ports/rust-crates, and ports/rust-std
# for libc). Patch 0003 has the locks name three that the source lacks.
for crate in "$TOOLCHAIN"/rust/crates/*; do
	name=$(basename "$crate")
	case $name in
	mio-1.2.4 | rustix-1.1.5) ;;
	*) [ -d "vendor/$name" ] || continue ;;
	esac
	rm -rf "vendor/$name"
	cp -R "$crate" "vendor/$name"
done
cp -R "$TOOLCHAIN/rust/vendor/libc" vendor/libc-0.2.191
# The compiler asks for one getrandom exactly, and other crates for two of
# the versions before the patched ones, which the same patches fit.
for versions in 0.2.17:0.2.16 0.3.4:0.3.3 0.4.3:0.4.2; do
	patch -s -p2 -d "vendor/getrandom-${versions#*:}" \
		<"$PORT_DIR/../rust-crates/patches/getrandom-${versions%:*}.patch"
	accept_changes "vendor/getrandom-${versions#*:}"
done
# Patch 0004.
accept_changes vendor/inventory-0.3.24

# The standard library, as ports/rust-std patches it. It is built from the
# crates of vendor/, and its own copies go to those who build it again.
for patch in "$PORT_DIR"/../rust-std/patches/*.patch; do
	case $patch in
	*-libc-radix.patch) ;;
	*) patch -s -p1 -d library <"$patch" ;;
	esac
done
accept_changes library/vendor/unwinding-0.2.10
rm -rf vendor/unwinding-0.2.10 library/vendor/libc-0.2.189
cp -R library/vendor/unwinding-0.2.10 vendor/
cp -R "$TOOLCHAIN/rust/vendor/libc" library/vendor/libc-0.2.191

# The pinned toolchain, which ob gives a build by the names rustc and cargo.
toolchain=$("${RUSTC:-rustc}" --print sysroot)
host=$("$toolchain/bin/rustc" -vV | sed -n 's/^host: //p')
# It learns of Radix from a file, with two things added that the compiler for
# Radix has in itself: a library may be loaded into a program that holds its
# libraries, as procedural macros are, and a program may say where the
# libraries it loads are, as rustc does.
mkdir -p "$PORT_BUILD/targets" "$PORT_BUILD/bin"
sed 's/^{$/{\n  "crt-static-allows-dylibs": true,\n  "has-rpath": true,/' \
	"$RUST_TARGET_PATH/$radix.json" >"$PORT_BUILD/targets/$radix.json"
export RUST_TARGET_PATH="$PORT_BUILD/targets"
# rustc and the tools that are made of it share librustc_driver.so. The name
# says nothing of the kind of linker: rustc takes one named link for a bare
# linker, where the target's description says that it is a compiler.
#
# LLVM, which that library holds, is in C++: its own library is the system's
# shared one, as every shared library's is. It is found by this name in lib/,
# ahead of the sysroot's static one, by rustdoc too, which names it again.
cat >"$PORT_BUILD/bin/radix-linker" <<END
#!/bin/sh
exec "$TOOLCHAIN/bin/$CXX" -dynamic "-L$PORT_BUILD/lib" "\$@"
END
chmod 755 "$PORT_BUILD/bin/radix-linker"
mkdir -p "$PORT_BUILD/lib"
ln -sf "$SYSROOT/system/libraries/libc++.so.1" "$PORT_BUILD/lib/libc++.so"

# llvm-config runs on the build machine and tells of the libraries beside it,
# which are for Radix: both machines are given it, as Rust's build asks its
# own machine's for either. A compiler takes only libraries of its own
# version, which has the description in it: with none, it is the version of
# the build machine's rustc, of the same source, which builds the standard
# library (ports/rust-std). As there, the builtins are Rust's code alone: the
# C ones would be compiled from LLVM's source, which is gone by now.
cat >"$PORT_BUILD/bootstrap.toml" <<END
change-id = "ignore"

[llvm]
use-libcxx = true
ldflags = "-lz -lzstd"
link-shared = false

[build]
description = ""
build = "$host"
host = ["$radix"]
target = ["$radix"]
rustc = "$toolchain/bin/rustc"
cargo = "$toolchain/bin/cargo"
rustfmt = "$toolchain/bin/rustfmt"
build-dir = "$PORT_BUILD/build"
local-rebuild = true
optimized-compiler-builtins = false
vendor = true
submodules = false
allocator = "system"
docs = false
extended = true
tools = ["cargo", "clippy", "rustdoc", "rustfmt", "rust-analyzer", "rust-analyzer-proc-macro-srv"]

[rust]
channel = "nightly"
deny-warnings = false
rpath = true
lld = false
llvm-tools = false
llvm-bitcode-linker = false
debuginfo-level = 0
strip = true
remap-debuginfo = true

[target.$host]
cc = "cc"
cxx = "c++"
llvm-config = "$llvm/bin/llvm-config"

[target.$radix]
cc = "$TOOLCHAIN/bin/$CC"
cxx = "$TOOLCHAIN/bin/$CXX"
ar = "$TOOLCHAIN/bin/$AR"
ranlib = "$TOOLCHAIN/bin/$RANLIB"
linker = "$PORT_BUILD/bin/radix-linker"
crt-static = false
llvm-config = "$llvm/bin/llvm-config"
llvm-has-rust-patches = true
END

# What ob sets for programs for Radix would reach the build machine's own,
# and the crates of C libraries, which hold the code of the versions they are
# made for, would look for others of ours. Only OpenSSL is ours: the crate
# has no source of it.
unset CC CXX CFLAGS CXXFLAGS CMAKE_TOOLCHAIN_FILE RUSTC_WRAPPER RUSTFLAGS
unset PKG_CONFIG_LIBDIR PKG_CONFIG_SYSROOT_DIR
openssl="$PORT_INFO/../openssl/for-bundles"
export X86_64_UNKNOWN_RADIX_OPENSSL_LIB_DIR="$openssl/libraries"
export X86_64_UNKNOWN_RADIX_OPENSSL_INCLUDE_DIR="$openssl/include"
export X86_64_UNKNOWN_RADIX_OPENSSL_STATIC=1

build() {
	python3 x.py build --config "$PORT_BUILD/bootstrap.toml" --jobs "$JOBS" "$@" \
		>>"$PORT_BUILD/build.log" 2>&1 || {
		grep -A 40 '^error' "$PORT_BUILD/build.log" | head -n 100 >&2
		tail -n 20 "$PORT_BUILD/build.log" >&2
		exit 1
	}
}
build --stage 1 compiler rustdoc cargo clippy rustfmt rust-analyzer
# The libraries for what is not a program of Dukovo's: a boot loader, and a
# kernel for 64-bit Arm.
build --stage 0 --target x86_64-unknown-uefi,aarch64-unknown-none library

# The toolchain, laid out as rustup does.
made="$PORT_BUILD/build"
mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/lib" "$PORT_BUNDLE/libexec" "$PORT_BUNDLE/man/man1"
cp "$made/$radix/stage1/bin/rustc" "$made/$radix/stage1/bin/rustdoc" "$PORT_BUNDLE/bin/"
for tool in cargo clippy-driver cargo-clippy rustfmt cargo-fmt rust-analyzer; do
	cp "$made/$host/stage1-tools-bin/$tool" "$PORT_BUNDLE/bin/"
done
cp "$made/$radix"/stage1/lib/librustc_driver-*.so "$PORT_BUNDLE/lib/"
cp "$made/$radix/stage1/libexec/rust-analyzer-proc-macro-srv" "$PORT_BUNDLE/libexec/"
chmod 755 "$PORT_BUNDLE"/bin/* "$PORT_BUNDLE"/lib/*.so "$PORT_BUNDLE"/libexec/*
install -m 0644 src/doc/man/rustc.1 src/doc/man/rustdoc.1 src/tools/cargo/etc/man/*.1 \
	"$PORT_BUNDLE/man/man1/"

# The standard library for Dukovo is the one Dukovo's own programs are
# built with, and beside it is what rustc links a program with: the C
# library with its start files, and compiler-rt's builtins.
libraries="$PORT_BUNDLE/lib/rustlib"
mkdir -p "$libraries/$radix/lib"
cp "$TOOLCHAIN/rust/lib/rustlib/$radix/lib"/* "$libraries/$radix/lib/"
for file in Scrt1.o crti.o crtn.o libc.a libc.so; do
	cp "$SYSROOT/system/libraries/$file" "$libraries/$radix/lib/"
done
cp "$BUILTINS" "$libraries/$radix/lib/libclang_rt.builtins.a"
for target in x86_64-unknown-uefi aarch64-unknown-none; do
	mkdir -p "$libraries/$target/lib"
	cp "$made/$host/stage0-sysroot/lib/rustlib/$target/lib"/*.r* "$libraries/$target/lib/"
done

# The crates of crates.io that Dukovo has changed copies of, for programs
# that use them: with --config, Cargo takes these in place of crates.io's,
# as it does for Dukovo's own programs. It reads the paths in such a file
# from the folder above the file's.
crates="$libraries/$radix/crates"
mkdir -p "$crates"
for patch in "$TOOLCHAIN"/rust/patches/*.toml; do
	crate=$(basename "$patch" .toml)
	cp -R "$(sed -n 's/^path = "\(.*\)"$/\1/p' "$patch")" "$crates/$crate"
	sed -e '/^#/d' -e "s|^path = .*|path = \"crates/$crate\"|" "$patch"
	echo
done >"$crates/crates.toml"

# The library's source, patched as it was built, where rust-analyzer and
# Cargo's build-std look for it.
mkdir -p "$libraries/src/rust"
cp -R library "$libraries/src/rust/"
rm -rf "$libraries/src/rust/library/backtrace/crates"

# The crates the programs link, for the bundle's SBOM and licenses (ADR
# 0021), and the locks that have their checksums. The compiler's own crates
# are under Rust's license and do not each say so.
for workspace in . src/tools/cargo src/tools/rust-analyzer; do
	(
		cd "$workspace"
		case $workspace in
		.) set -- rustc-main rustdoc rustdoc-tool clippy rustfmt-nightly ;;
		*/cargo) set -- cargo ;;
		*) set -- rust-analyzer proc-macro-srv-cli ;;
		esac
		RUSTC_BOOTSTRAP=1 RUSTFLAGS=-Zunstable-options "$toolchain/bin/cargo" tree \
			--offline --locked --target "$radix" -e normal,no-proc-macro \
			--prefix none --format '{p}|{l}' $(printf ' -p %s' "$@")
	)
done | sed -e 's/ (\*)$//' -e 's/|$/|Apache-2.0 OR MIT/' | sort -u >"$PORT_INFO/crates.txt"
{
	cat Cargo.lock
	for workspace in src/tools/cargo src/tools/rust-analyzer; do
		sed '/^version = [0-9]*$/d' "$workspace/Cargo.lock"
	done
} >"$PORT_INFO/Cargo.lock"

# Nothing may name the folders it was built in.
if grep -rlF -e "$PORT_BUILD" -e "$PORT_SRC" "$PORT_BUNDLE"; then
	echo "rust: the files above name the build's folders" >&2
	exit 1
fi
