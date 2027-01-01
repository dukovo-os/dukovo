#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds CMake for Radix (ob(1), PORTS) with the build machine's CMake
# into the bundle's folder ($PORT_BUNDLE, ADR 0370): bin/cmake, ctest,
# cpack and ccmake, and CMake's modules and reference manual in
# share/cmake-4.5, which the program finds from where it is (patch 0001).
# The manual is the text that cmake --help-manual prints: the manual
# pages are left out, as only Sphinx writes them.
#
# The libraries are the ports' static ones. CMake's own modules know the
# library each names and not what that one needs in turn, which
# pkg-config says: it goes at the end of every link. Nor do they know that
# Dukovo's libraries are in the folder libraries.
set -eu

static=$(pkg-config --static --libs libarchive libcurl)
cmake -G Ninja -S "$PORT_SRC" -B "$PORT_BUILD" -Wno-dev \
	-DCMAKE_TOOLCHAIN_FILE="$CMAKE_TOOLCHAIN_FILE" \
	-DCMAKE_BUILD_TYPE=Release \
	-DCMAKE_INSTALL_PREFIX=/ \
	-DCMAKE_CXX_STANDARD_LIBRARIES="$static" \
	-DCMAKE_BIN_DIR=bin -DCMAKE_DATA_DIR=share/cmake-4.5 \
	-DCMAKE_DOC_DIR=share/doc/cmake-4.5 \
	-DCMAKE_LIBRARY_PATH=/system/libraries \
	-DCMAKE_USE_SYSTEM_LIBARCHIVE=ON \
	-DCMAKE_USE_SYSTEM_CURL=ON -DCURL_NO_CURL_CMAKE=ON \
	-DCMAKE_USE_SYSTEM_LIBUV=ON \
	-DCMAKE_USE_SYSTEM_ZLIB=ON \
	-DBUILD_CursesDialog=ON \
	-DCMake_BUILD_LTO=OFF \
	-DBUILD_TESTING=OFF >"$PORT_BUILD/configure.log" 2>&1 || {
	tail -n 40 "$PORT_BUILD/configure.log" >&2
	exit 1
}
ninja -C "$PORT_BUILD" -j"$JOBS" >"$PORT_BUILD/build.log" 2>&1 || {
	tail -n 60 "$PORT_BUILD/build.log" >&2
	exit 1
}
stage="$PORT_BUILD/stage"
DESTDIR="$stage" ninja -C "$PORT_BUILD" install >"$PORT_BUILD/install.log" 2>&1 || {
	tail -n 40 "$PORT_BUILD/install.log" >&2
	exit 1
}

mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/share"
for program in cmake ctest cpack ccmake; do
	$STRIP -o "$PORT_BUNDLE/bin/$program" "$stage/bin/$program"
done
cp -R "$stage/share/cmake-4.5" "$PORT_BUNDLE/share/cmake-4.5"
