#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Installs GNU Libtool into the bundle's folder ($PORT_BUNDLE, ADR 0370):
# libtoolize in bin, the files it puts into a program's source in
# share/libtool, Libtool's macros in share/aclocal, and libtoolize's
# manual page, which the release archive holds ready made. Nothing of it
# is compiled; configure asks for a compiler, for the libtool script of
# its own that is not installed.
#
# configure is given the folder of bundles for everyone. libtoolize then
# names its files in that folder, and each of those names is replaced by
# one that starts from where it is. ob's own configure script is not
# used: it puts a script of ob's in place of config.sub, which is one of
# the files libtoolize puts into programs.
set -eu

prefix=/applications/libtool
stage="$PORT_BUILD/stage"
cd "$PORT_BUILD"
"$PORT_SRC/configure" --build=x86_64-pc-linux-gnu --host=x86_64-pc-radix --prefix="$prefix" \
	>configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
make SED=sed GREP=grep EGREP='grep -E' FGREP='grep -F' libtoolize >make.log 2>&1 || {
	tail -n 60 make.log >&2
	exit 1
}
make install-data-local DESTDIR="$stage" >install.log 2>&1 || {
	tail -n 60 install.log >&2
	exit 1
}

mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man1" "$PORT_BUNDLE/share"
sed "s|\"$prefix|\"\${0%/*}/..|" "$stage$prefix/bin/libtoolize" >"$PORT_BUNDLE/bin/libtoolize"
chmod 0755 "$PORT_BUNDLE/bin/libtoolize"
install -m 0644 "$PORT_SRC/doc/libtoolize.1" "$PORT_BUNDLE/man/man1/libtoolize.1"
cp -R "$stage$prefix/share/libtool" "$stage$prefix/share/aclocal" "$PORT_BUNDLE/share/"
if grep -rn -e "$prefix" -e "$PORT_BUILD" -e "$PORT_SRC" "$PORT_BUNDLE" >&2; then
	echo "libtool: the files above name a folder the bundle may not be in" >&2
	exit 1
fi
