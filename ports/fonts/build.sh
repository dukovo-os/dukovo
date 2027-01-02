#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Puts the bundle's fonts in one folder: the regular and the bold face of
# each family the recipe names, and the italics of those for documents.
# `ob` runs it (ob(1), PORTS) with PORT_SRC and PORT_BUNDLE set.
set -eu

out="$PORT_BUNDLE/fonts"
mkdir -p "$out"
for folder in "$PORT_SRC"/fonts/*/hinted/ttf; do
	family=$(basename "${folder%/hinted/ttf}")
	cp "$folder/$family-Regular.ttf" "$out/"
	# Some scripts are drawn in one weight.
	if [ -f "$folder/$family-Bold.ttf" ]; then
		cp "$folder/$family-Bold.ttf" "$out/"
	fi
done
for face in Italic BoldItalic; do
	cp "$PORT_SRC/fonts/NotoSerif/hinted/ttf/NotoSerif-$face.ttf" "$out/"
done
for family in Arimo Cousine Tinos; do
	from="$PORT_SRC/$(echo "$family" | tr '[:upper:]' '[:lower:]')/fonts/ttf"
	for face in Regular Italic Bold BoldItalic; do
		cp "$from/$family-$face.ttf" "$out/"
	done
done
echo "fonts: $(find "$out" -name '*.ttf' | wc -l) files"
