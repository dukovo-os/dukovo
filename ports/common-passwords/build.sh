#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Installs the list of common passwords where authd(8) reads it. `ob`
# runs it (ob(1), PORTS) with PORT_SRC and SYSROOT set. The source file
# holds a password and its count on each line; authd looks a password up
# by binary search, so the list is lowercase and in byte order.
set -eu

mkdir -p "$SYSROOT/system/resources/passwords"
awk '{print $1}' "$PORT_SRC/data/passwords.txt" | LC_ALL=C tr 'A-Z' 'a-z' | LC_ALL=C sort -u > "$SYSROOT/system/resources/passwords/common"
echo "common-passwords: $(wc -l < "$SYSROOT/system/resources/passwords/common") passwords in /system/resources/passwords/common"
