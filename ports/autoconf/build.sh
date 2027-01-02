#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Installs GNU Autoconf into the bundle's folder ($PORT_BUNDLE, ADR 0370):
# its scripts in bin, its library of macros and Perl modules in
# share/autoconf, and its manual pages, which the release archive holds
# ready made. Nothing of it is compiled: the build machine's Perl and m4
# write the macros' frozen files, which m4 loads faster than the macros.
#
# configure is told to run Perl through env and m4 by its name, and the
# folder of bundles for everyone. The scripts then name their files in
# that folder, and each of those names is replaced by one that starts
# from where the script is (bundle.pl); autom4te.cfg's, by the name that
# patch 0001 has autom4te replace. It is built in its source folder, as
# the frozen files name the files of the macros by their path from there.
set -eu

prefix=/applications/autoconf
stage="$PORT_BUILD/stage"
# make would write the manual pages of the scripts patched since the
# release anew, with help2man.
cd "$PORT_SRC"
touch man/*.1
./configure --prefix="$prefix" PERL='/usr/bin/env perl' M4=m4 EMACS=no \
	>"$PORT_BUILD/configure.log" 2>&1 || {
	tail -n 40 "$PORT_BUILD/configure.log" >&2
	exit 1
}
make -j"$JOBS" M4=m4 >"$PORT_BUILD/make.log" 2>&1 || {
	tail -n 60 "$PORT_BUILD/make.log" >&2
	exit 1
}
make install M4=m4 DESTDIR="$stage" >"$PORT_BUILD/install.log" 2>&1 || {
	tail -n 60 "$PORT_BUILD/install.log" >&2
	exit 1
}

mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man1" "$PORT_BUNDLE/share"
for script in "$stage$prefix"/bin/*; do
	sed -e "s|'$prefix/|\$bundle . '/|g" -e "/^use 5\.006;\$/r $PORT_DIR/bundle.pl" \
		"$script" >"$PORT_BUNDLE/bin/${script##*/}"
	chmod 0755 "$PORT_BUNDLE/bin/${script##*/}"
done
install -m 0644 man/*.1 "$PORT_BUNDLE/man/man1/"
cp -R "$stage$prefix/share/autoconf" "$PORT_BUNDLE/share/autoconf"
sed "s|'$prefix/share/autoconf'|'@pkgdatadir@'|" "$stage$prefix/share/autoconf/autom4te.cfg" \
	>"$PORT_BUNDLE/share/autoconf/autom4te.cfg"
if grep -rn -e "$prefix" -e "$PORT_BUILD" -e "$PORT_SRC" "$PORT_BUNDLE" >&2; then
	echo "autoconf: the files above name a folder the bundle may not be in" >&2
	exit 1
fi
