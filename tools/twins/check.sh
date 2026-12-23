#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# Builds twin-gtk and twin-qt, and starts every app of all three twins under a
# headless labwc. Fails on a build that fails, a twin that does not say it is
# ready, a missing place, a warning on standard error, or a twin that ends by
# itself. Run it by hand after a change to a twin: no CI job does, as none has
# the toolkits. Needs GTK 4 and Qt 6 with their headers, qtwayland, labwc, and
# ELECTRON, the program of an Electron release.
#
# usage: ELECTRON=/path/to/electron tools/twins/check.sh [OUT]

set -eu

twins=$(cd "$(dirname "$0")" && pwd)

# What a start prints about the machine the check runs on, which has no session
# bus and no graphics card, and not about a twin.
NOISE='^$|dbus/|drm_render_node_path_finder|WARNING:(ui/ozone|media)/|NODE_OPTION|^libEGL warning|^MESA'

# Starts one app and waits for it, inside the compositor.
# usage: check TOOLKIT "PLACE..." COMMAND...
check() {
	what=$1
	places=$2
	shift 2
	"$@" >"$out/$what.out" 2>"$out/$what.err" &
	pid=$!
	waited=0
	while ! grep -q '^TWIN ready 1$' "$out/$what.out" && kill -0 $pid 2>/dev/null &&
		[ $waited -lt 600 ]; do
		sleep 0.1
		waited=$((waited + 1))
	done
	# A warning may follow the first frame.
	sleep 1
	failed=
	grep -q '^TWIN ready 1$' "$out/$what.out" || failed="not ready"
	for place in $places; do
		grep -Eq "^TWIN place 1 $place [0-9]+ [0-9]+$" "$out/$what.out" ||
			failed="$failed, no place for $place"
	done
	kill -0 $pid 2>/dev/null || failed="$failed, ended by itself"
	if grep -Ev "$NOISE" "$out/$what.err" >"$out/$what.warnings"; then
		failed="$failed, warnings in $out/$what.warnings"
	fi
	kill $pid 2>/dev/null || true
	wait $pid 2>/dev/null || true
	if [ -n "$failed" ]; then
		echo "FAILED $what: ${failed#, }"
		echo "$what" >>"$out/failed"
	else
		echo "ok $what"
	fi
}

# Every app of the twin that COMMAND... starts.
# usage: check_apps TOOLKIT COMMAND...
check_apps() {
	toolkit=$1
	shift
	check "$toolkit.counter" "decrement increment" "$@" counter
	check "$toolkit.notes" "list title" "$@" notes
	check "$toolkit.editor" "text" "$@" editor "$out/text.txt"
	check "$toolkit.busy" "mark" "$@" busy
}

if [ "${1-}" = --inside ]; then
	out=$2
	check_apps gtk env GSK_RENDERER=cairo "$out/gtk/twin-gtk"
	check_apps qt env QT_QPA_PLATFORM=wayland "$out/qt/twin-qt"
	# The pages' console messages go to standard error too.
	check_apps electron env ELECTRON_ENABLE_LOGGING=1 "$ELECTRON" \
		--ozone-platform=wayland --disable-gpu --no-sandbox "$twins/electron"
	touch "$out/done"
	labwc --exit
	exit
fi

: "${ELECTRON:?set it to the program of an Electron release}"
out=${1:-$(mktemp -d)}
mkdir -p "$out/runtime" "$out/config/labwc"
out=$(cd "$out" && pwd)
chmod 700 "$out/runtime"
rm -f "$out/done" "$out/failed"

make -C "$twins/gtk" OUT="$out/gtk"
make -C "$twins/qt" OUT="$out/qt"
seq -f '%08.0f The quick brown fox jumps over the lazy dog.' 2000 >"$out/text.txt"

# No session bus and no accessibility bus, as where the twins are measured.
env -u DBUS_SESSION_BUS_ADDRESS NO_AT_BRIDGE=1 GTK_A11Y=none LIBGL_ALWAYS_SOFTWARE=1 \
	XDG_RUNTIME_DIR="$out/runtime" XDG_CONFIG_HOME="$out/config" \
	WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 \
	ELECTRON="$ELECTRON" \
	timeout 600 labwc -s "sh '$twins/check.sh' --inside '$out'" >"$out/labwc.log" 2>&1 || true

cat "$out/labwc.log" | grep -E '^(ok|FAILED) ' || true
if [ ! -e "$out/done" ]; then
	echo "FAILED: the check did not run to its end; see $out/labwc.log"
	exit 1
fi
[ ! -e "$out/failed" ]
