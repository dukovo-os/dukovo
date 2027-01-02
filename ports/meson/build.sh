#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Installs Meson for Radix (ob(1), PORTS) into the bundle's folder
# ($PORT_BUNDLE, ADR 0370): its modules and the script that starts them
# in lib/meson, its manual page, and bin/meson, which runs it with
# python3. Nothing is compiled for Radix. The modules are there as
# Python's bytecode too, of the python port's Python on the build
# machine, since Python could not write it beside them in a sealed
# bundle, and a build runs Meson many times; another Python compiles the
# modules itself. Each file's bytecode is taken without a look at the
# file's time (PEP 552), which installing the bundle changes. One process
# compiles them all, as several at once do not write the same bytecode
# each time.
set -eu

python="$PORT_INFO/../python/build-python/bin/python3"
if [ ! -x "$python" ]; then
	echo "meson: no Python in $python: build the python port again" >&2
	exit 1
fi
lib="$PORT_BUNDLE/lib/meson"
mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man1" "$lib"
cp -R "$PORT_SRC/meson.py" "$PORT_SRC/mesonbuild" "$lib/"
"$python" -I -m compileall -q -s "$lib" -p /lib/meson \
	--invalidation-mode unchecked-hash "$lib/mesonbuild"
# The version the recipe has, as Meson says it, on the build machine.
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$PORT_DIR/recipe.toml")
if [ "$("$python" -B "$lib/meson.py" --version)" != "$version" ]; then
	echo "meson: the installed Meson does not say it is $version" >&2
	exit 1
fi
install -m 0755 "$PORT_DIR/meson.sh" "$PORT_BUNDLE/bin/meson"
install -m 0644 "$PORT_SRC/man/meson.1" "$PORT_BUNDLE/man/man1/meson.1"
