#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds RE2 for Radix (ob(1), PORTS; ADR 0915) with CMake, as a static
# library of position independent code in C++17 on the Abseil port, and
# installs it, re2.h and re2.pc into the sysroot. Without ICU, whose
# Unicode properties RE2 has its own tables for, and without its tests.
set -eu

cd "$PORT_BUILD"
cmake -G Ninja -S "$PORT_SRC" -B . -Wno-dev \
	-DCMAKE_TOOLCHAIN_FILE="$CMAKE_TOOLCHAIN_FILE" \
	-DCMAKE_BUILD_TYPE=Release \
	-DCMAKE_INSTALL_PREFIX="$PREFIX" \
	-DCMAKE_INSTALL_LIBDIR=libraries -DCMAKE_LIBRARY_PATH=/system/libraries \
	-DCMAKE_POSITION_INDEPENDENT_CODE=ON \
	-DCMAKE_CXX_STANDARD=17 \
	-Dabsl_DIR="$SYSROOT/system/libraries/cmake/absl" \
	-DBUILD_SHARED_LIBS=OFF -DRE2_USE_ICU=OFF -DRE2_BUILD_TESTING=OFF \
	>configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
ninja -j"$JOBS" >build.log 2>&1 || {
	tail -n 60 build.log >&2
	exit 1
}
DESTDIR="$SYSROOT" ninja install >install.log 2>&1
