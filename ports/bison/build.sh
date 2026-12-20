#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds GNU Bison for Radix (ob(1), PORTS) into the bundle's folder
# ($PORT_BUNDLE, ADR 0370): bin/bison, its manual page, which the release
# archive holds ready made, and its data folder, share/bison: the
# skeletons and m4sugar files it writes parsers from, and the XSLT files
# that turn its XML reports into HTML, text or Graphviz. It is built
# without translations. configure is given the bundle's folders as the
# program's own, which relocation starts from, and the answer for GNU m4
# to whether m4 takes --gnu, which it cannot ask an m4 for Radix; LEX=:
# leaves out two examples whose scanners make would otherwise write with
# the build machine's flex. Only the lib and src folders are built: not
# the info manual, examples or test folders. make install is not used:
# for a system it does not know, --enable-relocatable has it put a
# wrapper script in place of the program.
set -eu

cd "$PORT_BUILD"
ac_cv_prog_gnu_m4_gnu=yes PREFIX=/applications/bison \
	x86_64-radix-configure "$PORT_SRC" --bindir=/applications/bison/bin \
	--datarootdir=/applications/bison/share --disable-nls --disable-yacc \
	--enable-relocatable M4=m4 LEX=: >configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
if ! grep -qx '#define M4 "m4"' lib/config.h; then
	echo "bison: configure did not set M4 to \"m4\"" >&2
	exit 1
fi
if ! grep -qx '#define M4_GNU_OPTION "--gnu"' lib/config.h; then
	echo "bison: configure did not set M4_GNU_OPTION to \"--gnu\"" >&2
	exit 1
fi
make -j"$JOBS" >make.log 2>&1 || {
	tail -n 60 make.log >&2
	exit 1
}

mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man1"
$STRIP -o "$PORT_BUNDLE/bin/bison" src/bison
install -m 0644 "$PORT_SRC/doc/bison.1" "$PORT_BUNDLE/man/man1/bison.1"
make pkgdatadir="$PORT_BUNDLE/share/bison" install-dist_pkgdataDATA \
	install-dist_skeletonsDATA install-dist_m4sugarDATA \
	install-dist_xsltDATA >make-install.log 2>&1 || {
	tail -n 60 make-install.log >&2
	exit 1
}
