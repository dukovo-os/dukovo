#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The steps of the tests of the catalog's build tools, on a Dukovo
# machine: the boot test `build-tools`
# (tools/xtask/src/test/cases/build-tools.rs) and this folder's
# build-tools.toml run it.
#
#   build-tools.sh TOOL...
#
# For each TOOL it gives the tool, found on PATH, small work of the kind a
# build gives it, in a folder of its own in /tmp, and prints ok-NAME for
# each check that held and FAIL-NAME for each that did not, with the end
# of what its commands printed, then how many held. It exits with 1 if one
# did not. With BUNDLES set to a folder of bundles, as /applications, the
# tools are run by their paths in their bundles there, as a script runs
# them, which asks no question.
set -u

work=/tmp/build-tools
log=$work/log
failed=0

# check NAME COMMAND...: whether the command succeeds.
check() {
	name=$1
	shift
	checked=$((checked + 1))
	if "$@" >"$log" 2>&1; then
		held=$((held + 1))
		echo "ok-$name"
	else
		failed=1
		echo "FAIL-$name"
		tail -n 8 "$log"
	fi
}

# prints TEXT COMMAND...: whether the command succeeds and prints a line
# that holds TEXT.
prints() {
	text=$1
	shift
	"$@" >"$log.printed" 2>&1 || {
		cat "$log.printed"
		return 1
	}
	cat "$log.printed"
	grep -q -F -e "$text" "$log.printed"
}

# A rule run for two files at once, one from the other's, and then
# nothing left to do; what one file is made from, as a build asks for. Then
# 40 runs of a bundle's command at the same time, as of a compiler: more than
# bundled answers at once (ADR 1453).
ninja_steps() {
	cat >build.ninja <<'END'
rule upper
  command = tr a-z A-Z < $in > $out
build one.txt: upper in.txt
build two.txt: upper one.txt
END
	echo dukovo >in.txt
	check ninja-makes ninja
	check ninja-made prints DUKOVO cat two.txt
	check ninja-done prints 'no work to do' ninja
	check ninja-query prints one.txt ninja -t query two.txt
	check ninja-clean prints 'Cleaning... 2 files.' ninja -t clean
	{
		echo 'rule version'
		echo '  command = ninja --version > $out'
		for n in $(seq 40); do echo "build version$n.txt: version"; done
	} >many.ninja
	check ninja-many ninja -f many.ninja -j 40
}

# A project without a compiler: what CMake calls the system, a file made
# by a command, a test, an install; then the libraries it is built with,
# for archives, downloads and JSON.
cmake_steps() {
	cat >CMakeLists.txt <<'END'
cmake_minimum_required(VERSION 4.0)
project(hello VERSION 1.2 LANGUAGES NONE)
message(STATUS "system ${CMAKE_SYSTEM_NAME} on ${CMAKE_SYSTEM_PROCESSOR}")
configure_file(hello.in hello.txt)
add_custom_command(OUTPUT copy.txt DEPENDS ${CMAKE_BINARY_DIR}/hello.txt
  COMMAND ${CMAKE_COMMAND} -E copy hello.txt copy.txt)
add_custom_target(copies ALL DEPENDS copy.txt)
enable_testing()
add_test(NAME same COMMAND ${CMAKE_COMMAND} -E compare_files hello.txt copy.txt)
install(FILES ${CMAKE_BINARY_DIR}/copy.txt DESTINATION share)
END
	echo 'hello @PROJECT_VERSION@' >hello.in
	check cmake-system prints 'system Radix on x86_64' cmake -G Ninja -S . -B build
	check cmake-builds cmake --build build
	check cmake-made prints 'hello 1.2' cat build/copy.txt
	check cmake-tests prints '100% tests passed' ctest --test-dir build
	check cmake-installs cmake --install build --prefix "$PWD/installed"
	check cmake-installed test -f installed/share/copy.txt
	check cmake-archives cmake -E tar cJf hello.tar.xz build/copy.txt
	check cmake-lists prints build/copy.txt cmake -E tar tf hello.tar.xz
	cat >get.cmake <<END
file(DOWNLOAD file://$PWD/hello.tar.xz got.tar.xz STATUS status)
file(SHA256 hello.tar.xz sent)
file(SHA256 got.tar.xz got)
if(NOT status MATCHES "^0;" OR NOT sent STREQUAL got)
  message(FATAL_ERROR "\${status} \${sent} \${got}")
endif()
string(JSON second GET "[1, {\"a\": \"two\"}]" 1 a)
message(STATUS "second \${second}")
END
	check cmake-downloads prints 'second two' cmake -P get.cmake
	check cpack prints 'cpack version 4.5.2' cpack --version
}

# The same for Meson, whose own tests and options are in Python.
meson_steps() {
	cat >meson.build <<'END'
project('hello', version: '1.2')
message('system', host_machine.system(), 'on', host_machine.cpu_family())
copied = custom_target(input: 'hello.in', output: 'hello.txt',
  command: ['cp', '@INPUT@', '@OUTPUT@'], build_by_default: true)
test('same', find_program('cmp'), args: [files('hello.in'), copied])
END
	echo hello >hello.in
	check meson-system prints 'system radix on x86_64' meson setup build
	check meson-builds meson compile -C build
	check meson-made prints hello cat build/hello.txt
	check meson-tests meson test -C build
}

# GNU Bash, by its command and as the program a script's first line names:
# what bash has that /bin/sh has not.
bash_steps() {
	cat >steps.bash <<'END'
#!/usr/bin/env gnubash
set -euo pipefail
declare -A ages=([ann]=3 [bob]=4)
names=("${!ages[@]}")
[[ "release-1.25" =~ ^release-([0-9]+)\.([0-9]+)$ ]]
mapfile -t lines < <(printf 'one\ntwo\n')
sleep 5 & kill %1; wait %1 2>/dev/null || ended=$?
printf '%s ' "${#names[@]}" "$((ages[ann] + ages[bob]))" "${BASH_REMATCH[2]}" "${lines[1]}" "$ended"
printf '%.3f %s\n' 1.5 "${names[0]:+set}"
END
	chmod +x steps.bash
	check bash-version prints 'GNU bash, version 5.3.20(1)-release' gnubash --version
	check bash-script prints '2 7 25 two 143 1.500 set' ./steps.bash
	check bash-trap prints 'left' gnubash -c 'trap "echo left" EXIT; exit 0'
}

# The library's modules in Perl, and those with compiled code, which perl
# loads from files: lists, the system's calls, hashes, sums, zlib.
perl_steps() {
	cat >steps.pl <<'END'
#!/usr/bin/env perl
use v5.36;
use List::Util qw(sum);
use POSIX qw(floor strftime);
use Digest::SHA qw(sha256_hex);
use Compress::Zlib;
use Encode qw(decode);
use Time::HiRes qw(sleep);
use File::Temp qw(tempfile);
use IO::Socket::INET;
use Storable qw(dclone);
my ($file, $name) = tempfile(UNLINK => 1);
print $file "line\n"; close $file;
my $pid = fork // die; exit 3 unless $pid; waitpid $pid, 0;
my $text = uncompress(compress("packed"));
say join ' ', $^O, sum(1 .. 10), floor(2.7), strftime('%Y', gmtime 0),
  substr(sha256_hex('a'), 0, 8), $text, length decode('UTF-8', "\xc3\xa9"),
  $? >> 8, -s $name, dclone([5])->[0];
END
	chmod +x steps.pl
	check perl-version prints 'v5.44.0' perl --version
	check perl-modules prints 'radix 55 2 1970 ca978112 packed 1 3 5 5' ./steps.pl
	check perl-prove prints 'All tests successful' sh -c \
		'echo "use Test::More tests => 1; ok 1;" >a.t && prove a.t'
	printf '=head1 STEPS\n\nA B<bold> word.\n' >steps.pod
	check perl-man prints 'A \fBbold\fR word.' pod2man steps.pod
	check perl-pod prints '    A bold word.' pod2text steps.pod
}

# A project that says it uses Automake, Libtool and pkg-config: the GNU
# tools write its configure script, each finding the others' macros in
# their bundles, and the script and the Makefile it writes work.
autotools_steps() {
	cat >configure.ac <<'END'
AC_INIT([hello], [1.2], [hello@example.org])
AC_CONFIG_AUX_DIR([build-aux])
AC_CANONICAL_HOST
AM_INIT_AUTOMAKE([foreign])
AC_PROG_SED
AC_MSG_NOTICE([system $host])
AC_CONFIG_FILES([Makefile])
AC_CONFIG_FILES([hello.sh], [chmod +x hello.sh])
AC_OUTPUT
END
	printf '#!/bin/sh\necho @PACKAGE@ @VERSION@\n' >hello.sh.in
	printf 'bin_SCRIPTS = hello.sh\n' >Makefile.am
	check autoreconf autoreconf -fi
	check configure prints 'system x86_64-pc-radix' ./configure
	check make-installs make install DESTDIR="$PWD/installed"
	check installed prints 'hello 1.2' installed/usr/local/bin/hello.sh
	check make-dist make dist
	mkdir library && cd library || return
	cat >configure.ac <<'END'
AC_INIT([library], [1.0])
LT_INIT
PKG_PROG_PKG_CONFIG([0.9])
END
	check aclocal-finds aclocal
	check aclocal-libtool grep -q LT_INIT aclocal.m4
	check aclocal-pkgconf grep -q PKG_PROG_PKG_CONFIG aclocal.m4
	check libtoolize libtoolize --copy --force
	check ltmain test -f ltmain.sh
	cd ..
}

# A FAT image, made, filled, listed and read again without a mount.
mtools_steps() {
	echo start >start.txt
	check mtools-image truncate -s 64M boot.img
	check mformat mformat -F -i boot.img -v BOOT ::
	check mmd mmd -i boot.img ::/EFI
	check mcopy-in mcopy -i boot.img start.txt ::/EFI/start.txt
	check mdir prints 'start    txt' mdir -i boot.img ::/EFI
	check mcopy-out mcopy -i boot.img ::/EFI/start.txt back.txt
	check mcopy-same cmp start.txt back.txt
	check mlabel prints 'Volume label is BOOT' mlabel -s -i boot.img ::
}

# An image of a CD with long names, made, listed and read again.
xorriso_steps() {
	mkdir disc && echo start >'disc/a long name.txt'
	check xorriso-makes xorriso -as mkisofs -quiet -J -R -V DUKOVO -o disc.iso disc
	check xorriso-lists prints 'a long name.txt' xorriso -indev disc.iso -find
	check xorriso-reads xorriso -osirrox on -indev disc.iso -extract / out
	check xorriso-same cmp 'disc/a long name.txt' 'out/a long name.txt'
}

# A book of one page, with its search.
mdbook_steps() {
	mkdir -p book/src
	printf '[book]\ntitle = "Notes"\n' >book/book.toml
	printf '# Summary\n\n- [Start](start.md)\n' >book/src/SUMMARY.md
	printf '# Start\n\nA *first* page.\n' >book/src/start.md
	check mdbook-builds mdbook build book
	check mdbook-page prints '<em>first</em>' cat book/book/start.html
	check mdbook-search sh -c 'ls book/book/searchindex*.js'
}

# The commands the steps above do not run, the other names some answer to
# among them: each does its least work, or says what it is.
commands_steps() {
	check pkgconf prints 3.0.11 pkgconf --version
	check pkg-config prints 3.0.11 pkg-config --version
	check ccmake prints 'ccmake version 4.5.2' ccmake --version
	for name in autoheader autom4te autoscan autoupdate ifnames; do
		check "$name" prints "$name (GNU Autoconf) 2.73" "$name" --version
	done
	for name in aclocal-1.20 automake-1.20; do
		check "$name" prints ') 1.20' "$name" --version
	done
	for name in mtools $mtools_names; do
		check "$name" prints "$name (GNU mtools) 4.0.51" "$name" --version
	done
	for name in osirrox xorrecord xorrisofs; do
		check "$name" prints 'xorriso version   :  1.5.8' "$name" -version
	done
	printf '=head1 NAME\n\nsteps - a B<bold> word\n\n=head1 SYNOPSIS\n\nsteps now\n\n=cut\n' >steps.pod
	printf '{"b":[1]}\n' >steps.json
	printf 'MODULE = Steps PACKAGE = Steps\n\nint\nabs(n)\n\tint n\n' >steps.xs
	check corelist prints 'List::Util was first released with perl' corelist List::Util
	# Its first run asks how to set itself up, and here nobody answers.
	check cpan prints 'CPAN.pm version' sh -c 'HOME=$PWD cpan -v </dev/null'
	check json_pp prints '"b" : [' sh -c 'json_pp <steps.json'
	check perldoc prints 'push ARRAY,LIST' perldoc -T -f push
	check pod2html prints '<b>bold</b>' pod2html --cachedir=. steps.pod
	check pod2usage prints 'steps now' sh -c 'pod2usage -exit 0 steps.pod'
	check podchecker prints 'steps.pod pod syntax OK.' podchecker steps.pod
	check shasum prints 'e3b0c442' shasum -a 256 /dev/null
	check xsubpp prints 'XS_Steps_abs' xsubpp steps.xs
}

mtools_names='mattrib mbadblocks mcat mcd mcopy mdel mdeltree mdir mdoctorfat mdu
	mformat minfo mlabel mmd mmount mmove mpartition mrd mren mshortname mshowfat
	mtoolstest mtype mzip'

rm -rf "$work"
mkdir -p "$work/names" || exit
if [ -n "${BUNDLES-}" ]; then
	for bundle in autoconf automake bash cmake libtool m4 make mdbook meson mtools ninja \
		perl pkgconf python xorriso; do
		PATH=$BUNDLES/$bundle/bin:$PATH
	done
	for name in $mtools_names; do
		ln -s "$BUNDLES/mtools/bin/mtools" "$work/names/$name"
	done
	for name in osirrox xorrecord xorrisofs; do
		ln -s "$BUNDLES/xorriso/bin/xorriso" "$work/names/$name"
	done
	ln -s "$BUNDLES/automake/bin/aclocal" "$work/names/aclocal-1.20"
	ln -s "$BUNDLES/automake/bin/automake" "$work/names/automake-1.20"
	ln -s "$BUNDLES/pkgconf/bin/pkgconf" "$work/names/pkg-config"
	PATH=$work/names:$PATH
	export PATH
fi
for tool; do
	held=0 checked=0
	mkdir "$work/$tool" && cd "$work/$tool" || exit
	"${tool}_steps"
	echo "$tool $held of $checked"
done
exit "$failed"
