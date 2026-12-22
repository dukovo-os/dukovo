#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds libuv for Radix (ob(1), PORTS) with CMake: the static library,
# position independent so that a shared object can link it in, with its
# headers, libuv-static.pc and its CMake package in the sysroot, for the
# ports built on it. Its tests, linked with the library into one program,
# go in /system/tests/libuv with the fixtures they read and run.sh, which
# runs them in the posix boot test. libuv's CMake builds its tests only
# beside a shared library, so the tests have a build folder of their own,
# in which only their program is built.
set -eu

# uv_cmake FOLDER OPTION...: configures libuv in FOLDER.
uv_cmake() {
	folder=$1
	shift
	mkdir -p "$folder"
	cmake -G Ninja -S "$PORT_SRC" -B "$folder" -Wno-dev \
		-DCMAKE_TOOLCHAIN_FILE="$CMAKE_TOOLCHAIN_FILE" \
		-DCMAKE_BUILD_TYPE=Release \
		-DCMAKE_INSTALL_PREFIX="$PREFIX" \
		-DCMAKE_INSTALL_LIBDIR=libraries \
		-DCMAKE_POSITION_INDEPENDENT_CODE=ON \
		"$@" >"$folder/configure.log" 2>&1 || {
		tail -n 40 "$folder/configure.log" >&2
		exit 1
	}
}

library=$PORT_BUILD/library
uv_cmake "$library" -DLIBUV_BUILD_SHARED=OFF -DBUILD_TESTING=OFF
ninja -C "$library" -j"$JOBS" >"$library/build.log" 2>&1 || {
	tail -n 60 "$library/build.log" >&2
	exit 1
}
DESTDIR="$SYSROOT" ninja -C "$library" install >"$library/install.log" 2>&1
# Its license files, which the sysroot has no place for.
rm -rf "$SYSROOT/system/share"

tests=$PORT_BUILD/tests
uv_cmake "$tests" -DLIBUV_BUILD_SHARED=ON -DBUILD_TESTING=ON -DLIBUV_BUILD_BENCH=OFF
ninja -C "$tests" -j"$JOBS" uv_run_tests_a >"$tests/build.log" 2>&1 || {
	tail -n 60 "$tests/build.log" >&2
	exit 1
}
out="$SYSROOT/system/tests/libuv"
rm -rf "$out"
mkdir -p "$out/test"
# The image's copy without symbols; the build's keeps them, for a debugger.
"$STRIP" -o "$out/uv_run_tests_a" "$tests/uv_run_tests_a"
cp -R "$PORT_SRC/test/fixtures" "$out/test/fixtures"
install -m 0755 "$PORT_DIR/run.sh" "$out/run"
