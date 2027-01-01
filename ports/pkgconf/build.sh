#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds pkgconf for Radix (ob(1), PORTS) into the bundle's folder
# ($PORT_BUNDLE, ADR 0370): bin/pkgconf, its manual pages, which the
# release archive holds ready made, and pkg.m4, its macros for configure
# scripts, in share/aclocal. libpkgconf is built static into the
# command, and bomtool, spdxtool and pccritic are not built.
#
# configure is given the folders a Dukovo system keeps .pc files,
# libraries and headers in, which pkgconf searches and leaves out of the
# flags it prints. If the Makefile does not hold them exactly, configure
# took others, such as the build machine's, and the build stops.
set -eu

cd "$PORT_BUILD"
x86_64-radix-configure "$PORT_SRC" --disable-shared --enable-static \
	--with-pkg-config-dir=/system/libraries/pkgconfig:/system/resources/pkgconfig \
	--with-system-libdir=/system/libraries \
	--with-system-includedir=/system/include \
	>configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
for setting in \
	'pkg_default_dir = /system/libraries/pkgconfig:/system/resources/pkgconfig' \
	'SYSTEM_LIBDIR = /system/libraries' \
	'SYSTEM_INCLUDEDIR = /system/include'; do
	if ! grep -qx "$setting" Makefile; then
		echo "pkgconf: configure did not set $setting" >&2
		exit 1
	fi
done
make -j"$JOBS" pkgconf >make.log 2>&1 || {
	tail -n 60 make.log >&2
	exit 1
}

mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man1" "$PORT_BUNDLE/man/man5"
$STRIP -o "$PORT_BUNDLE/bin/pkgconf" pkgconf
install -m 0644 "$PORT_SRC/man/pkgconf.1" "$PORT_BUNDLE/man/man1/pkgconf.1"
install -m 0644 "$PORT_SRC/man/pc.5" "$PORT_BUNDLE/man/man5/pc.5"
install -m 0644 "$PORT_SRC/man/pkgconf-personality.5" "$PORT_BUNDLE/man/man5/pkgconf-personality.5"
mkdir -p "$PORT_BUNDLE/share/aclocal"
install -m 0644 "$PORT_SRC/pkg.m4" "$PORT_BUNDLE/share/aclocal/pkg.m4"
