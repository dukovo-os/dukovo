#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds libjpeg-turbo for Radix (ob(1), PORTS; ADR 0915) with CMake, as a
# static libjpeg of position independent code, and installs it, its headers
# and libjpeg.pc into the sysroot. The size of a pointer is given, as the
# compiler check that CMake would read it from does not run for Radix.
# Without SIMD, which needs NASM that the build container lacks
# (docs/deferred.md), without TurboJPEG, which Pillow does not use, and
# without the command-line tools and the tests.
set -eu

cd "$PORT_BUILD"
cmake -G Ninja -S "$PORT_SRC" -B . -Wno-dev \
	-DCMAKE_TOOLCHAIN_FILE="$CMAKE_TOOLCHAIN_FILE" \
	-DCMAKE_BUILD_TYPE=Release \
	-DCMAKE_INSTALL_PREFIX="$PREFIX" \
	-DCMAKE_INSTALL_LIBDIR=libraries -DCMAKE_LIBRARY_PATH=/system/libraries \
	-DCMAKE_POSITION_INDEPENDENT_CODE=ON \
	-DCMAKE_SIZEOF_VOID_P=8 \
	-DENABLE_SHARED=OFF -DENABLE_STATIC=ON \
	-DWITH_SIMD=OFF -DWITH_TURBOJPEG=OFF -DWITH_TOOLS=OFF -DWITH_TESTS=OFF \
	>configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
ninja -j"$JOBS" >build.log 2>&1 || {
	tail -n 60 build.log >&2
	exit 1
}
DESTDIR="$SYSROOT" ninja install >install.log 2>&1
# Its documentation and licenses, which the notices are read from the source.
rm -rf "$SYSROOT/system/share" "$SYSROOT/system/doc"
