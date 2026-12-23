#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds less for Radix (ob(1), PORTS), on ncurses' terminal library and
# the C library's regular expressions, and installs it, the two helpers it
# runs, in /system/libraries/less, and the manual pages: lessecho, which
# lists the files a pattern names, and less-osc8-open, a script that opens
# the link of a man page or a file that text holds, when asked to.
set -eu

cd "$PORT_BUILD"
x86_64-radix-configure "$PORT_SRC" --with-regex=posix --with-editor=nano \
	--libexecdir=/system/libraries/less >configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
make -j"$JOBS" >make.log 2>&1 || {
	tail -n 60 make.log >&2
	exit 1
}
make install DESTDIR="$SYSROOT" >/dev/null

$STRIP "$SYSROOT/system/commands/less" "$SYSROOT/system/libraries/less/lessecho"

: >"$PORT_INFO/image"
for file in commands/less libraries/less/lessecho libraries/less/less-osc8-open \
	resources/man/man1/less.1 resources/man/man1/lessecho.1 resources/man/man5/lesskey.5; do
	echo "system/$file" >>"$PORT_INFO/image"
done
