#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds GNU libiconv for Radix (ob(1), PORTS) and installs libiconv.a and
# its header, libiconv/iconv.h, in the sysroot, for the ports built on it.
#
# libiconv converts to and from wchar_t only on a C library that says its
# wchar_t holds ISO 10646 characters, which mlibc does in stdc-predef.h, a
# header GCC reads before every file and Clang does not: it is read here.
set -eu

cd "$PORT_BUILD"
x86_64-radix-configure "$PORT_SRC" CPPFLAGS="-include stdc-predef.h" --disable-shared \
	--enable-static --disable-nls --disable-rpath >configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
# The library alone: libcharset first, which puts its header beside it.
{
	make lib/localcharset.h
	make -C lib all
} >make.log 2>&1 || {
	tail -n 60 make.log >&2
	exit 1
}

mkdir -p "$SYSROOT/system/headers/libiconv"
install -m 0644 lib/.libs/libiconv.a "$SYSROOT/system/libraries/libiconv.a"
install -m 0644 include/iconv.h.inst "$SYSROOT/system/headers/libiconv/iconv.h"
