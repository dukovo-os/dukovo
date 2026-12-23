#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds libffi's static library for Radix (ob(1), PORTS), position
# independent so that a shared object such as Python's _ctypes module
# can link it in, and installs it, its headers and its pkg-config file
# into the sysroot. Nothing of it goes in the image by itself.
set -eu

cd "$PORT_BUILD"
# memfd_create and mkostemp are only for the temporary file of closures
# without static trampolines, which Radix never maps (patch 0001).
ac_cv_func_memfd_create=no ac_cv_func_mkostemp=no \
	x86_64-radix-configure "$PORT_SRC" --disable-shared --enable-static --with-pic \
	--disable-docs --disable-multi-os-directory >configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
# Closures must come from static trampolines (patch 0001).
grep -q '^#define FFI_EXEC_STATIC_TRAMP 1' fficonfig.h || {
	echo "libffi's configure did not enable static trampolines" >&2
	exit 1
}
make -j"$JOBS" >make.log 2>&1 || {
	tail -n 60 make.log >&2
	exit 1
}
make install DESTDIR="$SYSROOT" >/dev/null
# libtool's notes on the library name its place without the sysroot.
rm -f "$SYSROOT"/system/libraries/libffi.la

: >"$PORT_INFO/image"
