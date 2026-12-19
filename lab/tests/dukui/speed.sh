#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The machine's side of the lab test dukui/speed: resizes DukUI's stand-in
# for Mail's window (dukui-test resize) through its fixed sequence of
# sizes, on the desktop at the console, once at the screen's own size and
# scale 1 and once at 3840 by 2160 pixels at scale 2, and writes what the
# window said of each step to speed.report. The window is 1920 by 1080
# points in both, so the second run draws four times the pixels.
#
#   speed.sh
#
# Run as the lab account, at the console, in its home folder, where the
# test copied dukui-test (the image holds no test program). The 4K run
# asks for the 3840 by 2160 mode when the screen has it; a screen without
# it keeps its own mode, the window is larger than the screen, and the
# report says "mode kept". The account's windowd.json is put aside and
# comes back when the script ends, however it ends. Nothing here fails
# for being slow: a run that the window server does not take is reported
# with its status and the next one goes on.
set -u

program=./dukui-test
settings=.config/windowd.json
aside=windowd.kept
report=speed.report
screen=1920x1080

restore() {
	rm -f "$settings"
	if [ -f "$aside" ]; then
		mv "$aside" "$settings"
	fi
}

# The key windowd.json gives the first screen of the first card:
# `virtio0/1`, as `hardware screens` names the card and the screen.
screen_key() {
	hardware screens --json |
		sed -n 's/.*"cards":\[{"name":"\([^"]*\)".*"screens":\[{"number":\([0-9]*\),.*/\1\/\2/p'
}

# One run: `run LABEL SETTINGS`, where SETTINGS is the screen's entry of
# windowd.json, or nothing to leave the screen as it is.
run() {
	label=$1
	settings_json=$2
	rm -f "$settings"
	if [ -n "$settings_json" ]; then
		printf '%s\n' "$settings_json" >"$settings"
	fi
	desktop "$program" resize --name "speed-$label" --screen "$screen" >"speed-$label.said" 2>&1
	status=$?
	echo "speed $label: dukui-test ended with status $status" >>"$report"
	grep -E '^(shown|step|timeline|resized|failed|closed) ' "speed-$label.said" >>"$report"
}

mkdir -p .config
rm -f "$aside" "$report"
if [ -f "$settings" ]; then
	mv "$settings" "$aside"
fi
trap restore EXIT

key=$(screen_key)
echo "speed screen: ${key:-unknown} $(hardware screens --json | grep -o '"mode":{[^}]*}' | head -n 1)" >>"$report"

run 1080 ''

if hardware screens --json | grep -q '"width":3840,"height":2160'; then
	mode='"mode": "3840x2160", '
else
	mode=''
	echo "speed 4k: mode kept" >>"$report"
fi
if [ -n "$key" ]; then
	run 4k "{\"screens\": {\"$key\": {${mode}\"scale\": 2}}}"
else
	echo "speed 4k: no screen key, not run" >>"$report"
fi
echo "speed report: done" >>"$report"
