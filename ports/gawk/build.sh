#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds GNU Awk for Radix (ob(1), PORTS) into the bundle's folder
# ($PORT_BUNDLE, ADR 0370): bin/gawk and its manual page, which the
# release archive holds ready made. It is built without translations,
# and without GMP and MPFR (-M) or readline (the debugger's line
# editing), named so that the bundle links the C library alone whatever
# else the sysroot holds; and without extensions, shared libraries that
# a statically linked program cannot load. Only the support folder and
# the program are built: not the extension, extras, doc, awklib, po or
# test folders.
set -eu

cd "$PORT_BUILD"
x86_64-radix-configure "$PORT_SRC" --disable-nls --disable-mpfr \
	--without-readline --disable-extensions >configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
make -j"$JOBS" -C support >make-support.log 2>&1 || {
	tail -n 60 make-support.log >&2
	exit 1
}
make -j"$JOBS" gawk >make.log 2>&1 || {
	tail -n 60 make.log >&2
	exit 1
}

mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man1"
$STRIP -o "$PORT_BUNDLE/bin/gawk" gawk
install -m 0644 "$PORT_SRC/doc/gawk.1" "$PORT_BUNDLE/man/man1/gawk.1"
