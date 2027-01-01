#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds GNU xorriso for Radix (ob(1), PORTS) into the bundle's folder
# ($PORT_BUNDLE, ADR 0370): bin/xorriso, which the recipe's aliases run as
# xorrisofs, xorrecord and osirrox, and the manual pages of the four. It
# is built with libiconv for the names in an image, which are kept in an
# encoding of their own beside the plain ones, with zlib for compressed
# files in an image, with bzip2 for the templates jigdo downloads an image
# by, and with libedit for the lines typed to it. Radix has neither ACLs as
# Linux stores them nor Linux's file flags and project numbers, so that it
# is built without them.
# libtinfo is for libedit, a static library that its check links alone.
set -eu

cd "$PORT_BUILD"
x86_64-radix-configure "$PORT_SRC" CPPFLAGS="-I$SYSROOT/system/include/libiconv" LIBS=-ltinfo \
	--disable-shared --disable-libacl --disable-xattr --disable-lfa-flags --disable-projid \
	--disable-libreadline --enable-libedit \
	>configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
for has in Xorriso_with_editlinE Libisofs_with_zliB LIBJTE_WITH_LIBBZ2; do
	if ! grep -q -e "-D$has" Makefile && ! grep -q "^#define $has" config.h; then
		echo "xorriso: configure did not set $has" >&2
		exit 1
	fi
done
make -j"$JOBS" xorriso/xorriso >make.log 2>&1 || {
	tail -n 60 make.log >&2
	exit 1
}

mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man1"
$STRIP -o "$PORT_BUNDLE/bin/xorriso" xorriso/xorriso
for page in xorriso xorrisofs xorrecord; do
	install -m 0644 "$PORT_SRC/xorriso/$page.1" "$PORT_BUNDLE/man/man1/$page.1"
done
