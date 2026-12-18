#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds tig for Radix (ob(1), PORTS) into the bundle's folder
# ($PORT_BUNDLE, ADR 0370): bin/tig and its manual pages, which the
# release archive holds ready made. tig's Makefile builds in its source.
#
# configure is told to use the wide-character ncurses and neither
# readline nor PCRE, which Dukovo has no port of. If it finds one anyway,
# it has found the build machine's, which tig would then link to: the
# build stops instead. It stops too when it does not find the
# wide-character ncurses, as tig would then draw UTF-8 wrongly.
set -eu

cd "$PORT_SRC"
x86_64-radix-configure "$PORT_SRC" --with-ncursesw --without-readline --without-pcre \
	>"$PORT_BUILD/configure.log" 2>&1 || {
	tail -n 40 "$PORT_BUILD/configure.log" >&2
	exit 1
}
if grep -q '^#define HAVE_\(READLINE\|PCRE\)' config.h; then
	echo "tig: configure found readline or PCRE, which Dukovo has no port of" >&2
	exit 1
fi
if ! grep -q '^#define HAVE_NCURSESW ' config.h; then
	echo "tig: configure did not find the wide-character ncurses" >&2
	exit 1
fi
make -j"$JOBS" src/tig >"$PORT_BUILD/make.log" 2>&1 || {
	tail -n 60 "$PORT_BUILD/make.log" >&2
	exit 1
}

mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man1" "$PORT_BUNDLE/man/man5" "$PORT_BUNDLE/man/man7"
$STRIP -o "$PORT_BUNDLE/bin/tig" src/tig
install -m 0644 doc/tig.1 "$PORT_BUNDLE/man/man1/tig.1"
install -m 0644 doc/tigrc.5 "$PORT_BUNDLE/man/man5/tigrc.5"
install -m 0644 doc/tigmanual.7 "$PORT_BUNDLE/man/man7/tigmanual.7"
