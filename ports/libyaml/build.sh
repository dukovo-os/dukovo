#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds libyaml for Radix (ob(1), PORTS; ADR 0915) with CMake, as a static
# library of position independent code so that a Python module, a shared
# object, can link it in, and installs it, yaml.h and yaml-0.1.pc into the
# sysroot. Its tests are left out.
set -eu

cd "$PORT_BUILD"
cmake -G Ninja -S "$PORT_SRC" -B . -Wno-dev \
	-DCMAKE_TOOLCHAIN_FILE="$CMAKE_TOOLCHAIN_FILE" \
	-DCMAKE_BUILD_TYPE=Release \
	-DCMAKE_INSTALL_PREFIX="$PREFIX" \
	-DCMAKE_INSTALL_LIBDIR=libraries -DCMAKE_LIBRARY_PATH=/system/libraries \
	-DCMAKE_POSITION_INDEPENDENT_CODE=ON \
	-DINSTALL_LIB_DIR=libraries -DINSTALL_CMAKE_DIR=libraries/cmake/yaml \
	-DBUILD_SHARED_LIBS=OFF -DBUILD_TESTING=OFF \
	>configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
ninja -j"$JOBS" >build.log 2>&1 || {
	tail -n 60 build.log >&2
	exit 1
}
DESTDIR="$SYSROOT" ninja install >install.log 2>&1
# Its manual and the README that comes with it.
rm -rf "$SYSROOT/system/share"
