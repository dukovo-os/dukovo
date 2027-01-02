#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Compiles the C.UTF-8 locale and English's UTF-8 locales from glibc's
# locale sources with glibc's own compiler of them, localedef, into the
# directories of files mlibc reads. That is built here first, from the same
# source, and runs on the build machine: it needs no glibc there (ADR
# 1447), and each build machine writes the same files. Each directory is
# named with the codeset normalized, as glibc names them,
# /system/libraries/locale/C.utf8 and en_US.utf8: the C library finds
# them for C.UTF-8, C.utf8 and C.UTF8 alike, and a file VERSION beside
# them with the version of the data. `ob` runs it (ob(1), PORTS) with
# PORT_SRC, PORT_BUILD and SYSROOT set.
set -eu

# The readers and writers of the categories are glibc's, with localedef's
# main program and what they need of glibc from localedef/. glibc's own
# locale.h and langinfo.h number the categories and the items as its
# files do, and the headers that only name glibc's insides are empty.
programs="$PORT_SRC/locale/programs"
include="$PORT_BUILD/include"
mkdir -p "$include/bits/types" "$include/intl"
cp "$PORT_SRC"/include/array_length.h "$PORT_SRC"/include/libc-pointer-arith.h \
	"$PORT_SRC"/locale/langinfo.h "$PORT_SRC"/locale/locale.h \
	"$PORT_SRC"/malloc/obstack.h "$include/"
cp "$PORT_SRC"/locale/bits/locale.h "$include/bits/"
cp "$PORT_SRC"/locale/bits/types/*locale_t.h "$include/bits/types/"
cp "$PORT_SRC"/intl/loadinfo.h "$include/intl/"
mkdir -p "$include/programs"
for header in "$PORT_SRC"/include/programs/*.h; do
	sed '/<sys\/cdefs\.h>/d' "$header" >"$include/programs/${header##*/}"
done
for header in config gettext libintl tls; do
	: >"$include/$header.h"
done
echo '#define exit_failure 1' >"$include/exitfail.h"
echo 'typedef int nl_item;' >"$include/nl_types.h"
set --
for name in charmap charmap-dir ld-address ld-collate ld-ctype ld-identification \
	ld-measurement ld-messages ld-monetary ld-name ld-numeric ld-paper ld-telephone \
	ld-time linereader locfile repertoire simple-hash xasprintf xmalloc xstrdup; do
	set -- "$@" "$programs/$name.c"
done
localedef="$PORT_BUILD/localedef"
cc -O2 -std=gnu17 -w -D_GNU_SOURCE -DIN_GLIBC_LOCALEDEF=1 \
	-include "$PORT_DIR/localedef/glibc.h" -I"$include" -I"$programs" \
	-iquote "$PORT_SRC/locale" -o "$localedef" "$@" "$PORT_SRC/malloc/obstack.c" \
	"$PORT_DIR/localedef/main.c" "$PORT_DIR/localedef/obstack_printf.c"

# English's countries with a UTF-8 locale in glibc's localedata/SUPPORTED.
english="AG AU BW CA DK GB HK IE IL IN NG NZ PH SC SG US ZA ZM ZW"

out="$SYSROOT/system/libraries/locale"
rm -rf "$out"
mkdir -p "$out"
# The locales' `copy` and `include` lines name files of the same
# directory, which I18NPATH points at.
compile() {
	mkdir "$out/$1.utf8"
	I18NPATH="$PORT_SRC/localedata" "$localedef" "$PORT_SRC/localedata/locales/$1" \
		"$PORT_SRC/localedata/charmaps/UTF-8" "$out/$1.utf8/"
}
compile C
for country in $english; do
	compile "en_$country"
done

# localedef makes a file that is the same in two locales a hard link,
# which the boot archive would hold twice: each becomes a symbolic link
# to the first of them in name order, which is C.utf8's for the
# character classes.
sums="$PORT_BUILD/sums"
: >"$sums"
cd "$out"
find . -type f | sed 's|^\./||' | LC_ALL=C sort | while read -r file; do
	sum=$(sha256sum "$file" | cut -d ' ' -f 1)
	first=$(grep "^$sum " "$sums" | cut -d ' ' -f 2)
	if [ -n "$first" ]; then
		up=$(dirname "$file" | sed 's|[^/][^/]*|..|g')
		rm "$file"
		ln -s "$up/$first" "$file"
	else
		echo "$sum $file" >>"$sums"
	fi
done

# The version of the data, one line, in a file of its own: PostgreSQL
# takes it for the version of the C library's collations (patch 0003 of its
# port), as it takes glibc's version on Linux, and warns of an index sorted
# by rules that have changed since. The data is glibc's, so its version is
# the source's.
version=$(sed -n 's/^#define VERSION "\(.*\)"$/\1/p' "$PORT_SRC/version.h")
if [ -z "$version" ]; then
	echo "locales: no version in glibc's version.h" >&2
	exit 1
fi
echo "glibc-$version" >"$out/VERSION"
echo "locales: C.UTF-8 and $(echo "$english" | wc -w) English locales in /system/libraries/locale, $(du -sk . | cut -f 1) KiB"
