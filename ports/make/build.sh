#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds GNU Make for Radix (ob(1), PORTS) into the bundle's folder
# ($PORT_BUNDLE, ADR 0370): bin/make and its manual page, which the
# release archive holds ready made. It is built without translations or
# Guile, and only its lib folder and the program: not the po or doc
# folders. The program is a goal of the top Makefile, so it is named as
# one there; SUBDIRS given to make would reach lib's Makefile as well,
# which would then look for a lib folder inside lib.
set -eu

cd "$PORT_BUILD"
x86_64-radix-configure "$PORT_SRC" --disable-nls --without-guile \
	>configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
make -j"$JOBS" -C lib >make-lib.log 2>&1 || {
	tail -n 60 make-lib.log >&2
	exit 1
}
make -j"$JOBS" make >make.log 2>&1 || {
	tail -n 60 make.log >&2
	exit 1
}

mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man1"
$STRIP -o "$PORT_BUNDLE/bin/make" make
install -m 0644 "$PORT_SRC/doc/make.1" "$PORT_BUNDLE/man/man1/make.1"
