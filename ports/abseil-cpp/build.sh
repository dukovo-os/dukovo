#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds Abseil for Radix (ob(1), PORTS; ADR 0915) with CMake, as static
# libraries of position independent code in C++17, on LLVM's libc++, and
# installs them, their headers and their CMake and pkg-config files into the
# sysroot, for RE2. Without its tests.
set -eu

cd "$PORT_BUILD"
cmake -G Ninja -S "$PORT_SRC" -B . -Wno-dev \
	-DCMAKE_TOOLCHAIN_FILE="$CMAKE_TOOLCHAIN_FILE" \
	-DCMAKE_BUILD_TYPE=Release \
	-DCMAKE_INSTALL_PREFIX="$PREFIX" \
	-DCMAKE_INSTALL_LIBDIR=libraries -DCMAKE_LIBRARY_PATH=/system/libraries \
	-DCMAKE_POSITION_INDEPENDENT_CODE=ON \
	-DCMAKE_CXX_STANDARD=17 -DABSL_PROPAGATE_CXX_STD=ON \
	-DBUILD_SHARED_LIBS=OFF -DABSL_BUILD_TESTING=OFF -DBUILD_TESTING=OFF \
	-DABSL_ENABLE_INSTALL=ON \
	>configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
ninja -j"$JOBS" >build.log 2>&1 || {
	tail -n 60 build.log >&2
	exit 1
}
DESTDIR="$SYSROOT" ninja install >install.log 2>&1
