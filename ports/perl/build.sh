#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds Perl for Radix (ob(1), PORTS) with perl-cross into the bundle's
# folder ($PORT_BUNDLE, ADR 0370): bin/perl, its library in lib/perl5,
# the commands written in Perl that come with it, which env runs with the
# perl on PATH, and the commands' manual pages.
#
# perl-cross is laid over Perl's source, as its manual says. It builds a
# small Perl for the build machine first, which writes the library's
# files. perl is told what system it is for, as its compiler names the
# Linux whose ABI Radix has; that it finds its library from where its
# program is (-Duserelocatableinc); and that it and its compiled modules
# are dynamic.
set -eu

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$PORT_DIR/recipe.toml")
# Perl's source is read-only, and perl-cross brings some of the same files.
chmod -R u+w "$PORT_SRC"
cp -R "$PORT_SRC/perl-cross/." "$PORT_SRC/"
cd "$PORT_SRC"
prefix=/applications/perl
# It wants an objdump, which it runs only to find out the byte order. Its
# own way to run the preprocessor, with -P, leaves out the names of the
# files, where Errno looks for the one with the numbers of errors.
HOSTCC=cc OBJDUMP=false ./configure --target=x86_64-radix --targetarch=x86_64-pc-radix \
	--build=x86_64-pc-linux-gnu --prefix="$prefix" -Duserelocatableinc \
	-Dosname=radix -Dosvers= -Darchname=x86_64-radix -Duse64bitint -Duse64bitall -Dbyteorder=12345678 \
	-Dcpprun='x86_64-radix-cc -E' -Dcppstdin='x86_64-radix-cc -E' \
	-Dcf_time='Thu Jan 1 00:00:00 UTC 2026' \
	-Dccflags='-D_GNU_SOURCE -fwrapv -fno-strict-aliasing' -Doptimize=-O2 -Dldflags=-dynamic -Dlddlflags=-shared \
	-Dman1dir=none -Dman3dir=none >"$PORT_BUILD/configure.log" 2>&1 || {
	tail -n 40 "$PORT_BUILD/configure.log" >&2
	exit 1
}
# The modules for zlib's and bzip2's compression are built with Dukovo's
# copies of those libraries instead of their own.
include="$SYSROOT/system/include" libraries="$SYSROOT/system/libraries"
export BUILD_ZLIB=False ZLIB_INCLUDE="$include" ZLIB_LIB="$libraries"
export BUILD_BZIP2=0 BZIP2_INCLUDE="$include" BZIP2_LIB="$libraries"
make -j"$JOBS" >"$PORT_BUILD/make.log" 2>&1 || {
	tail -n 60 "$PORT_BUILD/make.log" >&2
	exit 1
}
stage="$PORT_BUILD/stage"
make install.perl DESTDIR="$stage" >"$PORT_BUILD/install.log" 2>&1 || {
	tail -n 40 "$PORT_BUILD/install.log" >&2
	exit 1
}

library="$PORT_BUNDLE/lib/perl5"
settings="$library/$version/x86_64-radix"
mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man1" "$library"
$STRIP -o "$PORT_BUNDLE/bin/perl" "$stage$prefix/bin/perl"
cp -R "$stage$prefix/lib/perl5/$version" "$library/"
chmod -R u+w "$library"
# The list of files it installed, for a person's own modules to be listed
# beside; Perl as a library, for a program to build in, which a static
# one cannot use from a bundle; and the tests of a part of Unicode.
rm "$settings/.packlist" "$settings/CORE/libperl.a" "$library/$version/unicore/TestNorm.pl"
find "$library" -name '*.so' -exec $STRIP --strip-unneeded {} +

# Config is what modules are built with: the compiler and its tools are
# those PATH has, not the build machine's.
sed -i -e 's/x86_64-radix-\(ar\|cc\|nm\|ranlib\|readelf\|objdump\)\>/\1/g' \
	-e "s/^\(config_args\|ldflags\|ldflags_nolargefiles\)=.*/\1=''/" \
	"$settings/Config.pm" "$settings/Config_heavy.pl" "$settings/CORE/config.h"

# The manual pages are written by this Perl's own modules for that, which
# the build machine's perl runs: the small Perl cannot read UTF-8.
commands=$(sed -n '/^commands = \[/,/^]/s/^\t"\(.*\)",$/\1/p' "$PORT_DIR/recipe.toml")
for command in $commands; do
	if [ "$command" != perl ]; then
		sed "s|$prefix/bin/perl|/usr/bin/env perl|" "$stage$prefix/bin/$command" \
			>"$PORT_BUNDLE/bin/$command"
		chmod 0755 "$PORT_BUNDLE/bin/$command"
	fi
	# The pages of perl and perldoc are not in the programs themselves.
	pod="$library/$version/pod/$command.pod"
	[ -f "$pod" ] || pod="$PORT_BUNDLE/bin/$command"
	perl -Icpan/podlators/lib -Icpan/Pod-Simple/lib cpan/podlators/scripts/pod2man --name="$command" --section=1 \
		--release="Perl $version" --center="Perl" --date=2026-01-01 \
		"$pod" "$PORT_BUNDLE/man/man1/$command.1"
done

if grep -rlI -e "$PORT_BUILD" -e "$PORT_SRC" -e "$TOOLCHAIN" -e 'x86_64-radix-' "$PORT_BUNDLE" >&2; then
	echo "perl: the files above name folders or tools of the build machine" >&2
	exit 1
fi
# Each module with compiled code is a library that perl loads.
modules=$(find "$library" -name '*.so' | wc -l)
if [ "$modules" -lt 40 ]; then
	echo "perl: only $modules modules have their compiled code" >&2
	exit 1
fi
