#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Installs JetBrains Mono's four faces where programs that draw text
# find fonts, /system/resources/fonts, in a directory of the typeface's
# own. `ob` runs it (ob(1), PORTS) with PORT_SRC and SYSROOT set.
set -eu

out="$SYSROOT/system/resources/fonts/jetbrains-mono"
rm -rf "$out"
mkdir -p "$out"
for face in Regular Bold Italic BoldItalic; do
	cp "$PORT_SRC/fonts/ttf/JetBrainsMono-$face.ttf" "$out/"
done
echo "jetbrains-mono: 4 faces in /system/resources/fonts/jetbrains-mono"
