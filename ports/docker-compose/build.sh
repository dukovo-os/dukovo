#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds Docker Compose for Radix with Go for Radix ($GO_RADIX, ob(1),
# PORTS) into the bundle's folder ($PORT_BUNDLE, ADR 0370): bin/docker-
# compose, without cgo, with the version its releases are given, and its
# manual page, which is ours (docker-compose.1.scd): Compose's own is a
# YAML reference of its Docker plug-in. Lists the modules it links for the
# bundle's SBOM and licenses (ADR 0600).
set -eu

cd "$PORT_SRC"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$PORT_DIR/recipe.toml")
mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man1"
"$GO_RADIX" build -p "$JOBS" -trimpath \
	-ldflags "-s -w -X=github.com/docker/compose/v5/internal.Version=v$version" \
	-o "$PORT_BUNDLE/bin/docker-compose" ./cmd
scdoc <"$PORT_DIR/docker-compose.1.scd" >"$PORT_BUNDLE/man/man1/docker-compose.1"
"$GO_RADIX" version -m "$PORT_BUNDLE/bin/docker-compose" >"$PORT_INFO/modules.txt"
