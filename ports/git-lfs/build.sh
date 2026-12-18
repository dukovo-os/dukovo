#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds Git LFS for Radix with Go for Radix ($GO_RADIX, ob(1), PORTS) into
# the bundle's folder ($PORT_BUNDLE, ADR 0370): bin/git-lfs, with the
# commit its releases are given and Dukovo as the vendor `git lfs version`
# names, the manual of each command built in by its generator
# (docs/man/mangen.go, built for this machine), and its manual page, which
# is ours (git-lfs.1.scd). Lists the modules it links for the bundle's SBOM
# and licenses (ADR 0600).
set -eu

cd "$PORT_SRC"
commit=$(sed -n 's/^commit = "\(........\).*"$/\1/p' "$PORT_DIR/recipe.toml")
mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/man/man1"
(cd commands && "$GO_RADIX" --host run ../docs/man/mangen.go)
"$GO_RADIX" build -p "$JOBS" \
	-ldflags "-s -w -X github.com/git-lfs/git-lfs/v3/config.Vendor=Dukovo \
		-X github.com/git-lfs/git-lfs/v3/config.GitCommit=$commit" \
	-o "$PORT_BUNDLE/bin/git-lfs" .
scdoc <"$PORT_DIR/git-lfs.1.scd" >"$PORT_BUNDLE/man/man1/git-lfs.1"
"$GO_RADIX" version -m "$PORT_BUNDLE/bin/git-lfs" >"$PORT_INFO/modules.txt"
