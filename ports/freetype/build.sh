#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds FreeType for Radix (ob(1), PORTS; ADR 0915) with CMake, as a static
# library of position independent code, with zlib for compressed fonts, and
# installs it, its headers and freetype2.pc into the sysroot. Without
# bzip2, Brotli (WOFF2), HarfBuzz and PNG (color bitmap fonts), which
# Pillow asks of none of its fonts here.
set -eu

cd "$PORT_BUILD"
cmake -G Ninja -S "$PORT_SRC" -B . -Wno-dev \
	-DCMAKE_TOOLCHAIN_FILE="$CMAKE_TOOLCHAIN_FILE" \
	-DCMAKE_BUILD_TYPE=Release \
	-DCMAKE_INSTALL_PREFIX="$PREFIX" \
	-DCMAKE_INSTALL_LIBDIR=libraries -DCMAKE_LIBRARY_PATH=/system/libraries \
	-DCMAKE_POSITION_INDEPENDENT_CODE=ON \
	-DBUILD_SHARED_LIBS=OFF \
	-DFT_REQUIRE_ZLIB=ON -DFT_DISABLE_BZIP2=ON -DFT_DISABLE_BROTLI=ON \
	-DFT_DISABLE_HARFBUZZ=ON -DFT_DISABLE_PNG=ON \
	>configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
ninja -j"$JOBS" >build.log 2>&1 || {
	tail -n 60 build.log >&2
	exit 1
}
DESTDIR="$SYSROOT" ninja install >install.log 2>&1
