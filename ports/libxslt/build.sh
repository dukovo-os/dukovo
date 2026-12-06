#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds libxslt and libexslt for Radix (ob(1), PORTS; ADR 0915) with CMake,
# as static libraries of position independent code so that a Python module
# can link them in, and installs them, their headers and their pkg-config
# files into the sysroot. Without the crypto functions of EXSLT (they need
# libgcrypt), modules loaded at run time, the debugger and the profiler's
# programs, and without the programs, the Python bindings and the tests.
set -eu

cd "$PORT_BUILD"
cmake -G Ninja -S "$PORT_SRC" -B . -Wno-dev \
	-DCMAKE_TOOLCHAIN_FILE="$CMAKE_TOOLCHAIN_FILE" \
	-DCMAKE_BUILD_TYPE=Release \
	-DCMAKE_INSTALL_PREFIX="$PREFIX" \
	-DCMAKE_INSTALL_LIBDIR=libraries -DCMAKE_LIBRARY_PATH=/system/libraries \
	-DCMAKE_POSITION_INDEPENDENT_CODE=ON \
	-DBUILD_SHARED_LIBS=OFF -DLibXml2_DIR="$SYSROOT/system/libraries/cmake/libxml2" \
	-DLIBXSLT_WITH_CRYPTO=OFF -DLIBXSLT_WITH_MODULES=OFF -DLIBXSLT_WITH_DEBUGGER=OFF \
	-DLIBXSLT_WITH_PROGRAMS=OFF -DLIBXSLT_WITH_PYTHON=OFF -DLIBXSLT_WITH_TESTS=OFF \
	-DLIBXSLT_WITH_THREADS=ON \
	>configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
ninja -j"$JOBS" >build.log 2>&1 || {
	tail -n 60 build.log >&2
	exit 1
}
DESTDIR="$SYSROOT" ninja install >install.log 2>&1
# Its configuration scripts, and its documentation and manual pages.
rm -rf "$SYSROOT/system/bin" "$SYSROOT/system/libraries/xsltConf.sh" "$SYSROOT/system/share"
