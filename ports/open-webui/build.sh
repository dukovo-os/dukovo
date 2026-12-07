#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds Open WebUI into the bundle's folder ($PORT_BUNDLE, ADRs 0932 to
# 0934). ob has put the packages of the recipe's [python] into the bundle's
# lib/python3.12/site-packages and gives this script $PORT_PYTHON, a Python
# with pip that runs on this machine, and $PORT_SITE_PACKAGES. Then:
# - build/ in the source tree, the page, which the wheel of Open WebUI takes
#   as it is (patch 0004). It is made on this machine with npm, from the
#   packages ob put in npm's cache (ADR 0904), by upstream's `npm run
#   build`: its check of the encryption module's files, Pyodide's files,
#   which ob put in static/pyodide with the recipe's [[download]] entries
#   (patch 0002), and Vite, whose output has no source maps (patch 0003).
# - $PORT_INFO/npm-packages.json, the npm packages whose files it holds
#   (patch 0003).
# - Open WebUI's own wheel, built from the tree with hatchling, offline,
#   from the wheels the recipe pins, and installed into the site-packages
#   without its dependencies, which are the packages ob installed (the
#   wheel's metadata names torch's, which the slim set leaves out).
# - The notices of the five distributions whose wheels have no license file.
# - bin/open-webui-server, the service program, its Python module in
#   lib/open-webui-server/, and its manual page (ADR 0934), whose tests run
#   on this machine first.
# The page is the same at each build: nothing in it comes from the clock or
# from a git repository, as the build's identity is the release's commit,
# which the version.json of upstream's own build of the same source names,
# and its channel is `main`, as a release's is. The wheel's files carry a
# fixed time (SOURCE_DATE_EPOCH), and ob compiles the Python files after
# this script, in one process.
set -eu

# The 40 hexadecimal digits of the commit v0.13.5 is.
build_hash=926f826eaef6179c092a936eede6c7363e425975

cd "$PORT_SRC"
cp "$PORT_DIR/shipped-packages.js" .
# The sdist's .npmrc sets engine-strict, and package.json's engines name
# Node 22 as the last release it has been run on; the build machine's Node
# is one of the 22 line (ADR 0933), and a newer one is the person's to try.
npm ci --engine-strict=false
# upstream's `prebuild` runs this check before `npm run build`, but ob runs
# npm without lifecycle scripts (ADR 0904), so it is run here: the files of
# its encryption module, which upstream commits built, must be the ones its
# source's fingerprint names. It only reads the files of the tree.
npm run crypto:verify
# The build is a production one whatever the build machine's environment
# says: vite.config.ts keeps console.* calls in the page when ENV is `dev`,
# and Vite takes NODE_ENV as it finds it. It is set after npm ci, which
# leaves out the development packages the build needs when NODE_ENV is
# production.
unset ENV
export NODE_ENV=production
APP_BUILD_HASH="$build_hash" APP_BUILD_CHANNEL=main \
	SHIPPED_PACKAGES="$PORT_INFO/npm-packages.json" npm run build

# Pyodide's package of npm ships the maps of its two scripts, which Vite
# copies as they are; the page does not need them.
find build -name '*.map' -delete

# The wheel. pip's build backend is hatchling, whose own wheels are
# installed into a folder of this build's, which the backend is run from
# (PYTHONPATH); nothing is fetched. The packaging and pathspec wheels are
# those the recipe pins for Pyodide.
tools="$PORT_BUILD/build-tools"
rm -rf "$tools" "$PORT_BUILD/wheel"
mkdir -p "$tools" "$PORT_BUILD/wheel"
"$PORT_PYTHON" -m pip install --disable-pip-version-check --no-index --no-deps \
	--no-compile --target "$tools" \
	build-tools/*.whl static/pyodide/packaging-*.whl static/pyodide/pathspec-*.whl
SOURCE_DATE_EPOCH=315532800 PYTHONPATH="$tools" "$PORT_PYTHON" -m pip wheel \
	--disable-pip-version-check --no-index --no-deps --no-build-isolation \
	--wheel-dir "$PORT_BUILD/wheel" .
"$PORT_PYTHON" -m pip install --disable-pip-version-check --no-index --no-deps \
	--no-compile --target "$PORT_SITE_PACKAGES" "$PORT_BUILD/wheel"/open_webui-*.whl
# The program pip writes for the wheel's entry point names this machine's
# Python in its first line; the bundle's command is open-webui-server. ob
# removes the scheme folders again after this script.
rm -rf "$PORT_SITE_PACKAGES/bin"

# Five distributions have no license file in their wheels, so that the
# bundle's credits would hold no notice for them. Each notice is the
# project's own at the version, kept in the port, and goes where a wheel's
# license files are, in its dist-info folder (ADR 0932).
for notice in langchain_core-1.4.8:langchain-core-LICENSE \
	langchain_text_splitters-1.1.2:langchain-text-splitters-LICENSE \
	loguru-0.7.3:loguru-LICENSE \
	opentelemetry_util_http-0.63b1:opentelemetry-python-contrib-LICENSE \
	starlette_compress-1.7.1:starlette-compress-NOTICE; do
	info="$PORT_SITE_PACKAGES/${notice%%:*}.dist-info"
	if [ ! -d "$info" ]; then
		echo "open-webui: no $info for the notice ${notice#*:}" >&2
		exit 1
	fi
	mkdir -p "$info/licenses"
	cp "$PORT_DIR/notices/${notice#*:}" "$info/licenses/${notice#*:}"
done

# The service program (ADR 0934): its shell wrapper, which runs the
# bundle's Python on the module beside it, and the module.
# TODO: the program is written by another change; remove the test of the
# file when it is in the tree.
if [ -f "$PORT_DIR/server/open-webui-server" ]; then
	"$PORT_PYTHON" -I -B -m unittest discover -s "$PORT_DIR/server" \
		-p test_open_webui_server.py
	mkdir -p "$PORT_BUNDLE/bin" "$PORT_BUNDLE/lib/open-webui-server" "$PORT_BUNDLE/man/man8"
	install -m 0755 "$PORT_DIR/server/open-webui-server" "$PORT_BUNDLE/bin/open-webui-server"
	install -m 0644 "$PORT_DIR/server/open_webui_server.py" \
		"$PORT_BUNDLE/lib/open-webui-server/open_webui_server.py"
	scdoc <"$PORT_DIR/open-webui-server.8.scd" >"$PORT_BUNDLE/man/man8/open-webui-server.8"
else
	echo "open-webui: no server/open-webui-server yet; the bundle has no service program" >&2
fi
