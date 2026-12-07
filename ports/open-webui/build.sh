#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds Open WebUI's page (ADR 0933):
# - build/ in the source tree, the page, which the wheel of Open WebUI takes
#   as it is (patch 0004). It is made on this machine with npm, from the
#   packages ob put in npm's cache (ADR 0904), by upstream's `npm run
#   build`: its check of the encryption module's files, Pyodide's files,
#   which ob put in static/pyodide with the recipe's [[download]] entries
#   (patch 0002), and Vite, whose output has no source maps (patch 0003).
# - $PORT_INFO/for-bundles/page, a copy of it for ports built from this one.
# - $PORT_INFO/npm-packages.json, the npm packages whose files it holds
#   (patch 0003).
# The page is the same at each build: nothing in it comes from the clock or
# from a git repository, as the build's identity is the release's commit,
# which the version.json of upstream's own build of the same source names,
# and its channel is `main`, as a release's is.
set -eu

# The 40 hexadecimal digits of the commit v0.13.5 is.
build_hash=926f826eaef6179c092a936eede6c7363e425975

cd "$PORT_SRC"
cp "$PORT_DIR/shipped-packages.js" .
npm ci
APP_BUILD_HASH="$build_hash" APP_BUILD_CHANNEL=main \
	SHIPPED_PACKAGES="$PORT_INFO/npm-packages.json" npm run build

# Pyodide's package of npm ships the maps of its two scripts, which Vite
# copies as they are; the page does not need them.
find build -name '*.map' -delete
rm -rf "$PORT_INFO/for-bundles"
mkdir -p "$PORT_INFO/for-bundles/page"
cp -R build/. "$PORT_INFO/for-bundles/page/"
