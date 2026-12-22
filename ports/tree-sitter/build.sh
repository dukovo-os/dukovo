#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds tree-sitter for Radix (ob(1), PORTS) with CMake, as a static
# library of position independent code, and installs it, its header and
# tree-sitter.pc into the sysroot. HAVE_ENDIAN_H is the library's own
# switch for a system it doesn't list that has <endian.h>. Its support for
# grammars compiled to WebAssembly is off, as it needs the Wasmtime engine.
# test.c, linked with the library and the JSON grammar, goes in
# /system/tests/tree-sitter.
set -eu

cd "$PORT_BUILD"
CFLAGS="$CFLAGS -DHAVE_ENDIAN_H" cmake -G Ninja -S "$PORT_SRC" -B . -Wno-dev \
	-DCMAKE_TOOLCHAIN_FILE="$CMAKE_TOOLCHAIN_FILE" \
	-DCMAKE_BUILD_TYPE=Release \
	-DCMAKE_INSTALL_PREFIX="$PREFIX" \
	-DCMAKE_INSTALL_LIBDIR=libraries \
	-DBUILD_SHARED_LIBS=OFF -DTREE_SITTER_FEATURE_WASM=OFF \
	>configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
ninja -j"$JOBS" >build.log 2>&1 || {
	tail -n 60 build.log >&2
	exit 1
}
DESTDIR="$SYSROOT" ninja install >install.log 2>&1

out="$SYSROOT/system/tests/tree-sitter"
rm -rf "$out"
mkdir -p "$out"
# shellcheck disable=SC2086 # one word per flag
$CC $CFLAGS -std=c11 -Wall -Wextra -Werror -I "$PORT_SRC/json/src" -I "$PORT_SRC/json/bindings/c" \
	-o test "$PORT_DIR/test.c" "$PORT_SRC/json/src/parser.c" -ltree-sitter
# The image's copy without symbols; the build's keeps them, for a debugger.
$STRIP -o "$out/run" test
