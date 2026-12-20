#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds flex for Radix (ob(1), PORTS) into the bundle's folder
# ($PORT_BUNDLE, ADR 0370): bin/flex and its manual page, which the
# release archive holds ready made. It is built without translations and
# without libfl. --disable-bootstrap compiles the scanner flex is built
# from as the archive holds it, src/scan.c, which flex 2.7.24 wrote,
# rather than first building a flex for the build machine to write it
# again. M4=m4 makes the program run m4 by its name, from PATH; make also
# runs that name, on the build machine, to turn the skeletons into C.
# configure cannot try malloc(0) in a cross build and guesses that it may
# return a null pointer, so flex builds in its two small wrappers that ask
# for a byte instead, which are right on any C library. Only the program
# in src is built: not the doc, examples, po or tests folders. make
# install is not used: the bundle takes the program and its page alone,
# not the flex++ link and the C++ header it would add.
set -eu

cd "$PORT_BUILD"
x86_64-radix-configure "$PORT_SRC" --disable-nls --disable-libfl \
	--disable-bootstrap M4=m4 >configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
if ! grep -qx '#define M4 "m4"' src/config.h; then
	echo "flex: configure did not set M4 to \"m4\"" >&2
	exit 1
fi
make -j"$JOBS" -C src flex >make.log 2>&1 || {
	tail -n 60 make.log >&2
	exit 1
}

mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man1"
$STRIP -o "$PORT_BUNDLE/bin/flex" src/flex
install -m 0644 "$PORT_SRC/doc/flex.1" "$PORT_BUNDLE/man/man1/flex.1"
