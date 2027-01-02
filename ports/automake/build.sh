#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Installs GNU Automake into the bundle's folder ($PORT_BUNDLE, ADR 0370):
# automake and aclocal in bin, its library in share/automake-VERSION, its
# macros in share/aclocal-VERSION, and its manual pages, which the release
# archive holds ready made. Nothing of it is compiled.
#
# configure is told to run Perl through env, and the folder of bundles
# for everyone. The scripts then name their files in that folder, and
# each of those names is replaced by one that starts from where the
# script is (bundle.pl), or the module Automake::Config.
set -eu

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$PORT_DIR/recipe.toml")
prefix=/applications/automake
stage="$PORT_BUILD/stage"
cd "$PORT_BUILD"
"$PORT_SRC/configure" --prefix="$prefix" PERL='/usr/bin/env perl' \
	>configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
make -j"$JOBS" >make.log 2>&1 || {
	tail -n 60 make.log >&2
	exit 1
}
make install DESTDIR="$stage" >install.log 2>&1 || {
	tail -n 60 install.log >&2
	exit 1
}

mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man1" "$PORT_BUNDLE/share/aclocal"
for command in automake aclocal; do
	sed -e "s|'$prefix/|\$bundle . '/|g" -e "/^use 5\.006;/r $PORT_DIR/bundle.pl" \
		"$stage$prefix/bin/$command-$version" >"$PORT_BUNDLE/bin/$command"
	chmod 0755 "$PORT_BUNDLE/bin/$command"
	install -m 0644 "$stage$prefix/share/man/man1/$command.1" "$PORT_BUNDLE/man/man1/"
done
cp -R "$stage$prefix/share/automake-$version" "$stage$prefix/share/aclocal-$version" \
	"$PORT_BUNDLE/share/"
config="$PORT_BUNDLE/share/automake-$version/Automake/Config.pm"
sed -i "s|'$prefix/share/automake-$version'|(__FILE__ =~ s{/[^/]*/[^/]*\$}{}r)|" "$config"
install -m 0644 "$PORT_DIR/dirlist" "$PORT_BUNDLE/share/aclocal/dirlist"
if grep -rn -e "$prefix" -e "$PORT_BUILD" -e "$PORT_SRC" "$PORT_BUNDLE" >&2; then
	echo "automake: the files above name a folder the bundle may not be in" >&2
	exit 1
fi
