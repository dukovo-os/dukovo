#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds mtools for Radix (ob(1), PORTS) into the bundle's folder
# ($PORT_BUNDLE, ADR 0370): bin/mtools, which the recipe's aliases run by
# the name of each command, and the manual pages of mtools, of its
# settings file and of each of those commands. Each name the Makefile
# links to the program must be one of the aliases, and the other way
# round, so that a new release's command is not left out.
set -eu

cd "$PORT_BUILD"
x86_64-radix-configure "$PORT_SRC" --disable-floppyd --without-x >configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
make -j"$JOBS" mtools mtools.1 mtools.5 >make.log 2>&1 || {
	tail -n 60 make.log >&2
	exit 1
}

printf 'print-links:\n\t@printf "%%s\\n" $(LINKS)\n' >links.mk
make -s -f Makefile -f links.mk print-links | sort >links
sed -n 's/^\([a-z]*\) = "mtools"$/\1/p' "$PORT_DIR/recipe.toml" | grep -v '^name$' | sort >aliases
if ! diff -u aliases links >&2; then
	echo "mtools: the recipe's aliases (-) are not the commands the Makefile links (+)" >&2
	exit 1
fi

mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man1" "$PORT_BUNDLE/man/man5"
$STRIP -o "$PORT_BUNDLE/bin/mtools" mtools
install -m 0644 mtools.1 "$PORT_BUNDLE/man/man1/mtools.1"
install -m 0644 mtools.5 "$PORT_BUNDLE/man/man5/mtools.5"
while read -r command; do
	install -m 0644 "$PORT_SRC/$command.1" "$PORT_BUNDLE/man/man1/$command.1"
done <aliases
