#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Installs Noto Sans Symbols 2 where programs that draw text find fonts,
# /system/resources/fonts, in a directory of the typeface's own. `ob` runs
# it (ob(1), PORTS) with PORT_SRC and SYSROOT set.
set -eu

out="$SYSROOT/system/resources/fonts/noto-sans-symbols-2"
rm -rf "$out"
mkdir -p "$out"
cp "$PORT_SRC/fonts/NotoSansSymbols2/hinted/ttf/NotoSansSymbols2-Regular.ttf" "$out/"
echo "noto-sans-symbols-2: 1 face in /system/resources/fonts/noto-sans-symbols-2"
