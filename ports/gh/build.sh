#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds GitHub CLI for Radix with Go for Radix ($GO_RADIX, ob(1), PORTS)
# into the bundle's folder ($PORT_BUNDLE, ADR 0370): bin/gh, with the
# version and date its releases are given (the date is SOURCE_DATE_EPOCH's,
# so that every build is the same), and a manual page for each of its
# commands, which its generator writes, built for this machine. Lists the
# modules it links for the bundle's SBOM and licenses (ADR 0600).
set -eu

cd "$PORT_SRC"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$PORT_DIR/recipe.toml")
date=$(date -u -d "@$SOURCE_DATE_EPOCH" +%Y-%m-%d)
mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man1"
"$GO_RADIX" build -p "$JOBS" \
	-ldflags "-s -w -X github.com/cli/cli/v2/internal/build.Version=$version \
		-X github.com/cli/cli/v2/internal/build.Date=$date" \
	-o "$PORT_BUNDLE/bin/gh" ./cmd/gh
"$GO_RADIX" --host run ./cmd/gen-docs --man-page --doc-path "$PORT_BUNDLE/man/man1"
"$GO_RADIX" version -m "$PORT_BUNDLE/bin/gh" >"$PORT_INFO/modules.txt"
