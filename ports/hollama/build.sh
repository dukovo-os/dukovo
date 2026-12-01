#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds Hollama's page and its server into the bundle's folder
# ($PORT_BUNDLE, ADR 0905):
# - share/hollama/: the page, built on this machine with npm from the
#   packages ob put in npm's cache (ADR 0904), as a static site for
#   Dukovo (PUBLIC_ADAPTER=dukovo, patches 0001 to 0004), with a gzipped
#   copy beside each text file, which the server sends a browser that
#   takes gzip. The npm packages whose files it holds are listed in
#   $PORT_INFO/npm-packages.json (patch 0005).
# - bin/hollama-server, the service, in Go on its standard library alone
#   (server/, ADR 0906), whose tests run on this machine first;
#   conf/hollama.conf, its settings; and its manual page.
# Lists the modules the server links for the bundle's SBOM and licenses:
# Go's standard library (ADR 0600).
set -eu

cd "$PORT_SRC"
cp "$PORT_DIR/shipped-packages.js" .
# The lock pins every package; the peers npm would add are packages of it
# already (update-lock.sh).
npm ci --legacy-peer-deps
PUBLIC_ADAPTER=dukovo SHIPPED_PACKAGES="$PORT_INFO/npm-packages.json" npm run build

site="$PORT_BUNDLE/share/hollama"
mkdir -p "$site"
cp -R build/. "$site/"
# A text file of more than a kilobyte gets a copy gzipped beside it, with
# no name or time in it, so that the bundle is the same at each build.
find "$site" -type f -size +1k \( -name '*.html' -o -name '*.js' -o -name '*.css' \
	-o -name '*.json' -o -name '*.svg' -o -name '*.txt' -o -name '*.webmanifest' \) |
	while IFS= read -r file; do
		gzip -9 -n -c "$file" >"$file.gz"
	done

cp -R "$PORT_DIR/server" "$PORT_BUILD/server"
cd "$PORT_BUILD/server"
"$GO_RADIX" --host vet .
"$GO_RADIX" --host test -count=1 .
mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/conf" "$PORT_BUNDLE/man/man8"
"$GO_RADIX" build -ldflags "-s -w" -o "$PORT_BUNDLE/bin/hollama-server" .
install -m 0644 "$PORT_DIR/hollama.conf" "$PORT_BUNDLE/conf/hollama.conf"
scdoc <"$PORT_DIR/hollama-server.8.scd" >"$PORT_BUNDLE/man/man8/hollama-server.8"
"$GO_RADIX" version -m "$PORT_BUNDLE/bin/hollama-server" >"$PORT_INFO/modules.txt"
