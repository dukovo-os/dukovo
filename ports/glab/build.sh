#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds GitLab CLI for Radix with Go for Radix ($GO_RADIX, ob(1), PORTS)
# into the bundle's folder ($PORT_BUNDLE, ADR 0370): bin/glab, with the
# version and commit its releases are given, and a manual page for each of
# its commands, which its generator writes, built for this machine. Lists
# the modules it links for the bundle's SBOM and licenses (ADR 0600).
set -eu

cd "$PORT_SRC"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$PORT_DIR/recipe.toml")
commit=$(sed -n 's/^commit = "\(........\).*"$/\1/p' "$PORT_DIR/recipe.toml")
mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man1"
"$GO_RADIX" build -p "$JOBS" \
	-ldflags "-s -w -X main.version=$version -X main.commit=$commit" \
	-o "$PORT_BUNDLE/bin/glab" ./cmd/glab
"$GO_RADIX" --host run ./cmd/gen-docs --manpage --path "$PORT_BUNDLE/man/man1"
"$GO_RADIX" version -m "$PORT_BUNDLE/bin/glab" >"$PORT_INFO/modules.txt"
