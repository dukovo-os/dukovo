#!/bin/sh
# SPDX-FileCopyrightText: 2026 The Dukovo contributors
# SPDX-License-Identifier: Apache-2.0 OR MIT

# The machine's side of containers/checkpoint, migrate-export and
# migrate-import (ADRs 0952 to 0959): Podman's checkpoint and restore of a
# container that runs the checkpoint probe, as the lab account. The probe
# makes 36 kinds of state and says PASS, FAIL or SKIP for each when it gets
# USR1, as the boot case containers-checkpoint reads it.
#
#   sh checkpoint.sh kind
#   sh checkpoint.sh PHASE [SOURCE]
#
# `kind` says `machine ok: KIND` on QEMU, the first OptiPlex (10.77.0.2), the
# Lenovo M75q and the R740. The phases: `local` (checkpoint, ten seconds
# away, restore, on this machine), `export` (a pre-dump exported to
# ck-export-pre.tar, then a checkpoint with --with-previous exported to
# ck-export.tar, which holds only the pages written since the pre-dump),
# `import` (the export of the machine at SOURCE, restored here on top of its
# pre-dump) and `refuse` (the export of SOURCE,
# which has AVX-512, is refused by a processor without it). Each says
# `checkpoint: every step passed` or `checkpoint: FAILED step: why`. The
# export's probe holds no TCP connection (--no-tcp): Podman refuses
# --tcp-established with --name, which an import here needs, as a container
# restored under a new name gets a new address.
set -u

podman=/applications/io.podman.podman/bin/podman
image=docker.io/library/alpine:3.24.4
here=$(cd "$(dirname "$0")" && pwd)
volume=ck-state
export_file=$HOME/ck-export.tar
previous_file=$HOME/ck-export-pre.tar
failed=0
# The items that may say SKIP: the credentials, which a user namespace may
# not map, and the serve and outside items, which need a client of the lab's;
# a phase whose probe runs with --no-tcp adds tcp.
skips="credentials serve outside"
items="threads credentials memory-pattern memory-fork memory-shared memory-memfd memory-private-file memory-shared-file numbers children groups pipe unix-stream unix-seqpacket unix-datagram unix-listener eventfd timerfd signalfd pidfd inotify handlers timers deleted-file locks proc-file settings sysv tcp udp pty in-flight serve outside seccomp clocks"

pass() { echo "checkpoint: ok $1: $2"; }
fail() {
	failed=$((failed + 1))
	echo "checkpoint: FAILED $1: $2"
}

kind() {
	vendor=$(cat /kernel/class/dmi/id/sys_vendor 2> /dev/null)
	product=$(cat /kernel/class/dmi/id/product_name 2> /dev/null)
	address=$(ip -4 -br addr show | awk '$3 ~ /^10\.77\.0\./ { print $3; exit }')
	case "$vendor/$product" in
	QEMU*) echo "machine ok: QEMU" ;;
	*OptiPlex*)
		case "$address" in
		10.77.0.2/*) echo "machine ok: OptiPlex 1" ;;
		*) echo "machine skipped: an OptiPlex that is not the first, $product at $address" ;;
		esac
		;;
	LENOVO/11JN* | *M75q*) echo "machine ok: Lenovo M75q" ;;
	*R740*) echo "machine ok: R740" ;;
	*) echo "machine skipped: $vendor $product" ;;
	esac
}

# start NAME [PROBE ARGUMENT]...: a container of the probe, with its files in
# a named volume, as a container's memory filesystems are not carried, and
# podman container checkpoint --export takes a named volume with it, which a
# folder bind-mounted from this machine it would not.
start() {
	name=$1
	shift
	$podman rm --force --ignore "$name" > /dev/null 2>&1
	$podman volume rm --force "$volume" > /dev/null 2>&1
	if ! timeout -k 2 120 $podman run -d --name "$name" -v "$here:/probe:ro" -v "$volume:/state" $image /probe/checkpoint-probe run /state "$@" > /tmp/ck-run 2>&1; then
		fail "$name-run" "$(tail -n 2 /tmp/ck-run | tr '\n' ' ')"
		return 1
	fi
	tries=0
	while [ $tries -lt 60 ]; do
		$podman logs "$name" 2>&1 | grep -q '^probe: ready: ' && return 0
		sleep 1
		tries=$((tries + 1))
	done
	fail "$name-ready" "the probe did not say it was ready"
	return 1
}

# round NAME N: the probe checks its 36 items for the Nth time, and each
# must say PASS, but those of $skips.
round() {
	timeout -k 2 60 $podman kill --signal USR1 "$1" > /dev/null 2>&1
	tries=0
	while [ $tries -lt 60 ]; do
		$podman logs "$1" 2>&1 | grep -q "^probe: round $2:" && break
		sleep 1
		tries=$((tries + 1))
	done
	$podman logs "$1" 2>&1 | awk -v want="$2:" '/^probe: round / { if ($3 == want) { for (i = 0; i < n; i++) print held[i]; print; exit } n = 0; next } { held[n++] = $0 }' > /tmp/ck-round
	if ! grep -q "^probe: round $2:" /tmp/ck-round; then
		fail "round-$2" "no round $2: $($podman logs "$1" 2>&1 | tail -n 2 | tr '\n' ' ')"
		return
	fi
	for item in $items; do
		line=$(grep -E "^probe: (PASS|FAIL|SKIP) $item:" /tmp/ck-round | head -n 1)
		case "$line" in
		"probe: PASS "*) ;;
		"probe: SKIP "*)
			case " $skips " in
			*" $item "*) ;;
			*) fail "round-$2-$item" "$line" ;;
			esac
			;;
		*) fail "round-$2-$item" "${line:-no line}" ;;
		esac
	done
	pass "round-$2" "$(grep '^probe: round' /tmp/ck-round)"
}

# running NAME: whether Podman says the container runs.
running() {
	[ "$($podman inspect --format '{{.State.Running}}' "$1" 2> /dev/null)" = true ]
}

# restored NAME: the container is running again, and its clocks went on.
restored() {
	if running "$1"; then pass "$1-running" "restored and running"; else fail "$1-running" "$($podman ps -a --format '{{.Names}} {{.Status}}' | tr '\n' ' ')"; fi
	round "$1" "$2"
	grep -E 'largest gap: monotonic [0-9]+ ms, boottime [0-9]+ ms, real [0-9]{5,} ms' /tmp/ck-round > /dev/null && pass "$1-clock-gap" "the real clock went on while the container was away" || fail "$1-clock-gap" "$(grep clocks /tmp/ck-round)"
}

finish() {
	if [ "$failed" -eq 0 ]; then echo "checkpoint: every step passed"; fi
}

case "$1" in
kind)
	kind
	exit 0
	;;
local)
	start ck-local
	round ck-local 1
	if timeout -k 2 300 $podman container checkpoint --tcp-established --file-locks ck-local > /tmp/ck-out 2>&1; then pass checkpoint "$(tail -n 1 /tmp/ck-out)"; else fail checkpoint "$(tail -n 2 /tmp/ck-out | tr '\n' ' ')"; fi
	sleep 10
	if timeout -k 2 300 $podman container restore --tcp-established --file-locks ck-local > /tmp/ck-out 2>&1; then pass restore "$(tail -n 1 /tmp/ck-out)"; else fail restore "$(tail -n 2 /tmp/ck-out | tr '\n' ' ')"; fi
	restored ck-local 2
	$podman rm --force ck-local > /dev/null 2>&1
	finish
	;;
export)
	skips="$skips tcp"
	start ck-source --no-tcp
	round ck-source 1
	rm -f "$export_file" "$previous_file"
	if timeout -k 2 300 $podman container checkpoint --pre-checkpoint --export "$previous_file" ck-source > /tmp/ck-out 2>&1; then pass pre-checkpoint "the container runs on"; else fail pre-checkpoint "$(tail -n 2 /tmp/ck-out | tr '\n' ' ')"; fi
	sleep 2
	if timeout -k 2 300 $podman container checkpoint --with-previous --file-locks --export "$export_file" ck-source > /tmp/ck-out 2>&1; then pass export "$(ls -l "$export_file" | tr -s ' ' | cut -d' ' -f5) bytes"; else fail export "$(tail -n 2 /tmp/ck-out | tr '\n' ' ')"; fi
	$podman rm --force ck-source > /dev/null 2>&1
	finish
	;;
import)
	skips="$skips tcp"
	file=$here/export-$2.tar
	$podman rm --force --ignore ck-target > /dev/null 2>&1
	$podman volume rm --force "$volume" > /dev/null 2>&1
	if timeout -k 2 300 $podman container restore --import-previous "$here/export-$2-pre.tar" --import "$file" --name ck-target --ignore-static-ip --file-locks > /tmp/ck-out 2>&1; then pass import "$(tail -n 1 /tmp/ck-out)"; else fail import "$(tail -n 2 /tmp/ck-out | tr '\n' ' ')"; fi
	restored ck-target 2
	$podman rm --force ck-target > /dev/null 2>&1
	finish
	;;
refuse)
	file=$here/export-$2.tar
	if lscpu 2> /dev/null | grep -q avx512f; then
		echo "refused: skipped, this machine has AVX-512 too"
		exit 0
	fi
	$podman rm --force --ignore ck-refused > /dev/null 2>&1
	if timeout -k 2 300 $podman container restore --import-previous "$here/export-$2-pre.tar" --import "$file" --name ck-refused --ignore-static-ip --file-locks > /tmp/ck-out 2>&1; then
		fail refuse "the restore went through on a processor without AVX-512"
	elif grep -q 'which this processor lacks' /tmp/ck-out; then
		pass refuse "$(grep 'which this processor lacks' /tmp/ck-out | head -n 1)"
		echo "refused: the processor lacks what the image names"
	else
		fail refuse "$(tail -n 2 /tmp/ck-out | tr '\n' ' ')"
	fi
	finish
	;;
esac
