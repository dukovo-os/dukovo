#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds GNU Bash for Radix (ob(1), PORTS) into the bundle's folder
# ($PORT_BUNDLE, ADR 0370): bin/gnubash and its manual page, which the
# release archive holds ready made. It is built without translations,
# with the C library's malloc in place of its own, and without the
# example builtins that it would load from files: it is a static
# program, as the system's own are.
#
# configure runs programs to find out what follows, which it cannot do
# for Radix, so it is told: that strcoll works, getcwd allocates, named
# pipes are there and printf has %a; where wait's status has the exit
# status; that ulimit -n is the limit of open files; that real-time
# signals have numbers bash can trap; and that getenv is the C library's,
# as a static program cannot have another beside it. Programs are found
# where Dukovo has them when PATH is not set, and command -p and a
# restricted shell look there alone.
#
# The helpers that run during the build are compiled for the build
# machine, in C17: they read the config.h made for Radix, which has a
# type bool of its own, and in C23, a newer GCC's default, that is an
# error.
set -eu

# config.sub is not executable in the archive, and ob puts its own before it.
chmod +x "$PORT_SRC/support/config.sub"
# GNU's patches change configure.ac and the configure made from it; the
# second is as new as the first, so that make does not ask for Autoconf.
touch "$PORT_SRC/configure"
cd "$PORT_BUILD"
ac_cv_func_strcoll_works=yes \
	bash_cv_getcwd_malloc=yes \
	bash_cv_func_strchrnul_works=yes \
	bash_cv_getenv_redef=no \
	bash_cv_printf_a_format=yes \
	bash_cv_sys_named_pipes=present \
	bash_cv_ulimit_maxfds=yes \
	bash_cv_unusable_rtsigs=no \
	bash_cv_wexitstatus_offset=8 \
	CC_FOR_BUILD=cc CFLAGS_FOR_BUILD='-O1 -std=gnu17' \
	x86_64-radix-configure "$PORT_SRC" --disable-nls --without-bash-malloc --with-curses \
	CPPFLAGS='-DDEFAULT_PATH_VALUE=\"/system/commands\" -DSTANDARD_UTILS_PATH=\"/system/commands\"' \
	>configure.log 2>&1 || {
	tail -n 40 configure.log >&2
	exit 1
}
for feature in JOB_CONTROL HAVE_DEV_FD HAVE_STRCOLL READLINE; do
	if ! grep -q "^#define $feature 1" config.h; then
		echo "bash: configure did not set $feature" >&2
		exit 1
	fi
done
if ! grep -q '^TERMCAP_LIB = -ltinfo$' Makefile; then
	echo "bash: configure did not take the terminal's functions from ncurses's libtinfo" >&2
	exit 1
fi
make -j"$JOBS" bash >make.log 2>&1 || {
	tail -n 60 make.log >&2
	exit 1
}

mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man1"
$STRIP -o "$PORT_BUNDLE/bin/gnubash" bash
install -m 0644 "$PORT_SRC/doc/bash.1" "$PORT_BUNDLE/man/man1/gnubash.1"
