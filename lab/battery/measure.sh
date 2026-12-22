#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# How much power a laptop draws from its battery, on Dukovo and on Linux.
# README.md says how the laptop is set up first, and measure.ps1 is the
# same for Windows.
#
#   measure.sh idle MINUTES     with its screen on and nothing to do
#   measure.sh asleep MINUTES   asleep for that long, woken by its clock
#
# Runs as root. It counts by the energy left in the battery before and
# after, never by the power the battery says it gives, which is a moment's
# and rounded. The result is printed, and kept in the working folder as
# RUN-SYSTEM-START.txt for compare.sh, START being the day and the time.
#
# The run is refused, or given up, when what it counts would not be the
# laptop's own draw: plugged in, a battery nearly full or nearly empty,
# whose gauge is least exact there, or a screen whose brightness moved.
set -eu

refuse() {
    echo "measure.sh: $*" >&2
    exit 1
}

# The number in the file $1, or $2 if it says none.
number() {
    cat "$1" 2> /dev/null || echo "$2"
}

run="${1:-}"
minutes="${2:-}"
case "$run" in
    idle | asleep) ;;
    *) refuse "the run is idle or asleep" ;;
esac
case "$minutes" in
    '' | *[!0-9]* | 0*) refuse "say for how many minutes" ;;
esac
[ "$(id -u)" = 0 ] || refuse "only root can put the laptop to sleep and read all it says"

# Dukovo has the files Linux has, in a tree of its own.
class=/sys/class
[ -d /kernel/class/power_supply ] && class=/kernel/class

battery=
for supply in "$class"/power_supply/*; do
    # A mouse's battery says that it is a device's.
    if [ "$(cat "$supply/type")" = Battery ] && [ "$(number "$supply/scope" System)" = System ] \
        && [ "$(number "$supply/present" 1)" = 1 ]; then
        [ -z "$battery" ] || refuse "this laptop has two batteries, which it uses in turn"
        battery="$supply"
    fi
done
[ -n "$battery" ] || refuse "this machine has no battery"

# What the battery's file $1 (now, full) says is left, in mWh. A battery
# that counts its charge has it turned into energy at the voltage it was
# designed for, as Windows does, and not at the voltage of the moment,
# which falls as the battery empties.
energy() {
    if [ -r "$battery/energy_$1" ]; then
        echo $(($(cat "$battery/energy_$1") / 1000))
    else
        echo $(($(cat "$battery/charge_$1") * ($(cat "$battery/voltage_min_design") / 1000) / 1000000))
    fi
}

# The level of the panel's brightness, and "none" without a backlight.
brightness() {
    for light in "$class"/backlight/*; do
        number "$light/actual_brightness" none
        return
    done
}

discharges() {
    [ "$(cat "$battery/status")" = Discharging ]
}

nap() {
    if [ "$class" = /kernel/class ]; then
        power sleep --for "$1"
    else
        # As this system sleeps by itself: to idle, or deeper.
        rtcwake --mode mem --seconds "$1"
    fi > /dev/null
}

discharges || refuse "unplug the laptop first"
full=$(energy full)
charged=$(($(energy now) * 100 / full))
if [ "$charged" -gt 95 ] || [ "$charged" -lt 30 ]; then
    refuse "the battery is at $charged%: start between 30% and 95%"
fi

light=$(brightness)
first=$(energy now)
begun=$(date +%s)
start=$(date +%Y%m%d-%H%M)
end=$((begun + minutes * 60))
naps=0
while now=$(date +%s) && [ "$now" -lt "$end" ]; do
    left=$((end - now))
    if [ "$run" = asleep ]; then
        # Whatever else wakes it is counted, and it sleeps on.
        nap "$left"
        naps=$((naps + 1))
        [ "$naps" -le 100 ] || refuse "the laptop does not stay asleep"
    else
        # Looking is work too, so it is done once a minute.
        sleep $((left < 60 ? left : 60))
        [ "$(brightness)" = "$light" ] || refuse "the screen's brightness changed on the way"
    fi
    discharges || refuse "the laptop was plugged in on the way"
done
took=$(($(date +%s) - begun))
used=$((first - $(energy now)))
[ "$used" -gt 0 ] || refuse "the battery says it gave nothing: measure for longer"

system=$(. /etc/os-release && echo "$PRETTY_NAME")
{
    echo "run = $run"
    echo "system = $system"
    echo "machine = $(cat "$class/dmi/id/sys_vendor") $(cat "$class/dmi/id/product_name")"
    echo "seconds = $took"
    echo "used_mwh = $used"
    echo "full_mwh = $full"
    echo "naps = $naps"
} | tee "$run-$(echo "$system" | tr -c 'A-Za-z0-9.\n' -)-$start.txt"
