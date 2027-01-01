#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds Ninja for Radix (ob(1), PORTS) with CMake into the bundle's
# folder ($PORT_BUNDLE, ADR 0370): bin/ninja. The scanners come from the
# repository, which has them as re2c wrote them: CMake is told that there
# is no re2c, so that a build machine that has one builds the same
# program. The tests are left out, as GoogleTest would be fetched for
# them.
set -eu

cmake -G Ninja -S "$PORT_SRC" -B "$PORT_BUILD" -Wno-dev \
	-DCMAKE_TOOLCHAIN_FILE="$CMAKE_TOOLCHAIN_FILE" \
	-DCMAKE_BUILD_TYPE=Release \
	-DRE2C=RE2C-NOTFOUND \
	-DNINJA_PYTHON=python3 \
	-DBUILD_TESTING=OFF >"$PORT_BUILD/configure.log" 2>&1 || {
	tail -n 40 "$PORT_BUILD/configure.log" >&2
	exit 1
}
ninja -C "$PORT_BUILD" -j"$JOBS" ninja >"$PORT_BUILD/build.log" 2>&1 || {
	tail -n 60 "$PORT_BUILD/build.log" >&2
	exit 1
}
# ppoll(2) and the browse tool are left out quietly when CMake does not
# find what they need.
for needed in USE_PPOLL=1 NINJA_HAVE_BROWSE; do
	if ! grep -q -e "-D$needed" "$PORT_BUILD/build.ninja"; then
		echo "ninja: CMake did not set $needed" >&2
		exit 1
	fi
done

mkdir -p "$PORT_BUNDLE/bin"
$STRIP -o "$PORT_BUNDLE/bin/ninja" "$PORT_BUILD/ninja"
