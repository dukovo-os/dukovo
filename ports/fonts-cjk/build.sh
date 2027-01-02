#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Puts the bundle's two collections in one folder. `ob` runs it (ob(1),
# PORTS) with PORT_SRC and PORT_BUNDLE set.
set -eu

out="$PORT_BUNDLE/fonts"
mkdir -p "$out"
for face in Regular Bold; do
	cp "$PORT_SRC/Sans/OTC/NotoSansCJK-$face.ttc" "$out/"
done
echo "fonts-cjk: 2 collections"
