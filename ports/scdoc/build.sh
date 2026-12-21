#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds scdoc for Radix (ob(1), PORTS) into the bundle's folder
# ($PORT_BUNDLE, ADR 0370): bin/scdoc and its manual pages, scdoc(1) on the
# command and scdoc(5) on the syntax, which scdoc writes from their sources
# in that syntax. A scdoc for Radix cannot run here, so scdoc is first built
# for the build machine to write them: the pages are then the ones this
# version writes, whatever scdoc the build machine has. scdoc's Makefile
# builds in the folder it runs in and finds the source through VPATH, so
# each of the two builds has a folder of its own and the source is left as
# it is. make install is not used: the bundle takes the program and its
# pages alone, not the pkg-config file it would add.
set -eu

scdoc_make() {
	make -j"$JOBS" -f "$PORT_SRC/Makefile" VPATH="$PORT_SRC" \
		INCLUDE="-I$PORT_SRC/include" "$@" >make.log 2>&1 || {
		tail -n 60 make.log >&2
		exit 1
	}
}

mkdir -p "$PORT_BUILD/host" "$PORT_BUILD/radix"

cd "$PORT_BUILD/host"
scdoc_make CC=cc scdoc.1 scdoc.5

cd "$PORT_BUILD/radix"
scdoc_make CC="$CC" scdoc

mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man1" "$PORT_BUNDLE/man/man5"
$STRIP -o "$PORT_BUNDLE/bin/scdoc" "$PORT_BUILD/radix/scdoc"
install -m 0644 "$PORT_BUILD/host/scdoc.1" "$PORT_BUNDLE/man/man1/scdoc.1"
install -m 0644 "$PORT_BUILD/host/scdoc.5" "$PORT_BUNDLE/man/man5/scdoc.5"
