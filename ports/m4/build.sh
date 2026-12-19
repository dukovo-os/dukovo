#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds m4 for Radix (ob(1), PORTS) into the bundle's folder
# ($PORT_BUNDLE, ADR 0370): bin/m4 and its manual page, which the release
# archive holds ready made. It is built without translations, and only
# its lib and src folders: not the info manual, examples or gnulib's
# tests.
#
# syscmd and esyscmd run commands through the shell configure is given:
# /bin/sh, the one the C library's system and popen run. If configure
# took another, the build stops.
set -eu

cd "$PORT_BUILD"
x86_64-radix-configure "$PORT_SRC" --disable-nls --with-syscmd-shell=/bin/sh \
	>configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
if ! grep -qx '#define SYSCMD_SHELL "/bin/sh"' lib/config.h; then
	echo "m4: configure did not set SYSCMD_SHELL to /bin/sh" >&2
	exit 1
fi
make -j"$JOBS" SUBDIRS="lib src" >make.log 2>&1 || {
	tail -n 60 make.log >&2
	exit 1
}

mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man1"
$STRIP -o "$PORT_BUNDLE/bin/m4" src/m4
install -m 0644 "$PORT_SRC/doc/m4.1" "$PORT_BUNDLE/man/man1/m4.1"
