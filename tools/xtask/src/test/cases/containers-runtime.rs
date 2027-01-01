// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Hull, Dukovo's container runtime, runs OCI containers from images as
//! alice, with runc's command line (Phase 18, ADR 0635). Dukovo's root is
//! on Btrfs, so her home is, and a second disk holds busybox and alpine
//! as OCI image layouts, test fixtures that no image or bundle ever holds
//! (credits/oci-fixtures.md), with the test's scripts.
//!
//! With hull image unpack, each image's layer becomes a read-only snapshot
//! in `~/containers`. The script edits the bundle's `config.json`, which
//! the command `hull spec --rootless` writes, with sed alone: no terminal,
//! the host name `box`, 64 MiB of memory and 32 threads, a seccomp filter
//! that refuses `mkdir` with EPERM, the disk bound at `/probe` and the
//! layer as the root. The container goes through `create` (state created,
//! and `list` shows it), `start` (running), and its program writes `id`,
//! its host name, `/proc/self/status`, `ps`, `memory.max`, `mount`, a
//! System V check and the seccomp check to its output, which the script
//! reads line by line. A TERM from `kill` ends it (stopped), and `delete`
//! leaves no container. A second busybox container, by `hull run`, sorts
//! 100 MB in its 64 MiB: the allocation fails, the count in the file
//! memory.events grows, and the files of `/proc` still answer. An alpine
//! container runs `apk --version` and `apk info` without a network, and a
//! file it gives the owner 33 in a folder of alice's is hers outside. A user namespace the container's root makes (`unshare -U -r`) sees its own file as its root's and takes chown to 0 and not to 5, sees the file of 33 as 65534 and cannot chmod it (ADR 0639). Run
//! twice from a writable snapshot of its layer, it makes a file and a
//! folder at the top of its root and a file in its tmpfs `/dev` (ADR
//! 0640), and the second run finds the file at the top still there.
//!
//! The namespace steps (ADRs 0638 and 0639) run a busybox container with
//! /etc/shadow masked. `unshare -m` gives its root a copy of its mounts, in
//! which it binds, mounts a tmpfs, unmounts, and changes its root by `chroot`
//! and by `pivot_root`, and the container's own view stays as it was. No one in
//! it detaches the mask, binds / or leaves the mask out of an `--rbind` copy,
//! and a mask its root makes cannot be detached after `unshare -Urm`. A sandbox
//! that `unshare -Urmnpf --mount-proc sh` makes has its own process 1, its own
//! lo and namespace links; `nsenter` into the network of a sibling sandbox is
//! refused, and the root above it enters. In alpine, `unshare -r` makes root 0
//! with a map that is written once, and the container's root writes several
//! lines of another's map within the ids it has, and none outside them. A
//! container that holds an ipc and a cgroup namespace and a System V segment is
//! joined by the paths /proc/PID/ns/ipc and /proc/PID/ns/cgroup: the links are
//! the same and the segment is seen. A network namespace that alice's own
//! process made, as `unshare --user --net --fork` does, is joined by path too,
//! and a path to a mount namespace is refused. ns-probe, a static Linux program
//! built on the build machine, does what the shells of Dukovo cannot: it makes
//! that process, reads a link of /proc/N/ns, and makes the segment (Dukovo has
//! no System V message queues, so the segment is shared memory).
//!
//! linux-core, the program of `linux-programs`, runs the cases that need a
//! container: in alpine, with a network of its own, its credentials, two of
//! its users kept apart, the programs they may run and not read (ADR 1346),
//! and its host name; under the seccomp filter of the first container, that
//! filter; and in a container like the first, whose 64 MiB it fills, what
//! linuxd still answers (ADR 0953). A user of alpine's runs a dynamic
//! program that they may not read.
//!
//! The steps on what a container is given and what ends it (ADR 0635): a
//! device named by its number, to read alone; `/dev/shm` read-only; a mask
//! over a folder with a bind beneath it; the file mode mask and the
//! flag `no_new_privs` without a profile; and `/tmp` and `/` bound, with Hull's
//! state hidden in both. `hull exec` goes past a pipe in `PATH`, and runs a
//! program there that its user may not read. A container ends at a signal
//! that comes before its start, and when its keeper is killed, and forced
//! deletion then leaves nothing of it: one alone, and one that joined the
//! number space of another, which lives on.
//!
//! Each wait is bounded by 30 seconds. The script says a line for each
//! step that failed and then that every step passed or how many did not;
//! every step's line is in /tmp/containers-runtime.txt, and what each
//! container wrote is in /tmp/containers-runtime.

use super::super::container_fixtures;
use super::super::*;

/// The disk's label, and where Spark mounts it: the second virtio disk,
/// after the root.
const LABEL: &str = "IMAGES";
pub(super) const VOLUME: &str = "/volumes/vdb";

/// The script the test runs, and the programs its containers run.
pub(super) const SCRIPT_FILE: &str = "run-runtime.sh";
const PROBE_FILE: &str = "probe.sh";
const HOG_FILE: &str = "hog.sh";
const ALPINE_FILE: &str = "alpine.sh";
const TOP_FILE: &str = "top.sh";
const NS_FILE: &str = "ns.sh";
const NS_MOUNT_FILE: &str = "ns-mount.sh";
const NS_MASK_FILE: &str = "ns-mask.sh";
const NS_SANDBOX_FILE: &str = "ns-sandbox.sh";
const HOLD_FILE: &str = "hold.sh";
const JOIN_FILE: &str = "join.sh";
const GIVEN_FILE: &str = "given.sh";
const UNREAD_FILE: &str = "unread.sh";

/// The C program the namespace steps use for what the shells of Dukovo
/// cannot do: it makes a process in a user and a network namespace of its
/// own, reads a namespace link, and makes a System V segment. It is built
/// on the build machine as a static Linux program, like the programs of
/// `linux-programs`, and sits on the disk as [`HELPER_FILE`].
pub(super) const HELPER_FILE: &str = "ns-probe";

/// linux-core on the disk, for its cases that run in a container alone.
const CORE_FILE: &str = "linux-core";

/// How long the script may take, in seconds: the unpacking of two images,
/// three containers and each of its waits at its limit.
const RUN_SECONDS: u64 = 600;

/// The script, from its own folder on the disk.
const SCRIPT: &str = r#"#!/bin/sh
disk=$(cd "$(dirname "$0")" && pwd)
store=$HOME/containers
bundles=$HOME/bundles
out=/tmp/containers-runtime
summary=/tmp/containers-runtime.txt
own=$(id -u)
group=$(id -g)
: > "$summary"
rm -rf "$out" "$bundles"
mkdir -p "$out" "$bundles" "$store"
failed=0
pass() { echo "containers-runtime: $1 ok" >> "$summary"; }
fail() {
	failed=$((failed + 1))
	echo "containers-runtime: $1 FAILED: $2" >> "$summary"
	# The measured value is on the screen, in as many lines as it needs, up
	# to three, without the dollar signs of a pattern, which the test takes
	# for the prompt that ends the script.
	echo "$1 FAILED: $2" | tr -d '$' | tr '\n' ' ' | fold -w 56 | head -n 3 | sed 's/^/containers-runtime: /'
}
# check STEP PATTERN FILE: a line of FILE matches PATTERN; if not, the
# measured value is the lines of FILE that start as the pattern does
# ("^s: links" for "^s: links lo *$"), or else its last line.
check() {
	if grep -q -E -e "$2" "$3"; then pass "$1"; return; fi
	start=$(echo "$2" | sed -n 's/^\^\([a-z0-9-]*: [a-z0-9-]*\).*/\1/p')
	if [ -n "$start" ]; then said=$(grep -e "^$start" "$3" | tr '\n' ' '); else said=$(tail -n 1 "$3" 2>&1); fi
	fail "$1" "/$2/ not in: $said"
}
# status ID WANT: within 30 s, hull state says WANT.
status() {
	i=0
	while [ $i -lt 30 ]; do
		hull state "$1" 2>/dev/null | grep -q "\"status\": \"$2\"" && return 0
		sleep 1
		i=$((i + 1))
	done
	return 1
}
# written FILE TEXT: within 30 s, FILE holds TEXT.
written() {
	i=0
	while [ $i -lt 30 ]; do
		grep -q -e "$2" "$1" 2>/dev/null && return 0
		sleep 1
		i=$((i + 1))
	done
	return 1
}
# step NAME COMMAND...: the command succeeds.
step() {
	name=$1
	shift
	if "$@" > "$out/$name.out" 2>&1; then pass "$name"; else fail "$name" "$(tail -n 1 "$out/$name.out")"; fi
}
# bundle NAME ARGS: a bundle of busybox's layer from hull spec --rootless,
# edited with sed: no terminal, the host name box, 64 MiB and 32 threads,
# the seccomp filter, the disk at /probe, and ARGS (a JSON list's items)
# after sh.
bundle() {
	b=$bundles/$1
	mkdir -p "$b"
	(cd "$b" && hull spec --rootless) || return 1
	seccomp='{"defaultAction": "SCMP_ACT_ALLOW", "architectures": ["SCMP_ARCH_X86_64"], "syscalls": [{"names": ["mkdir", "mkdirat"], "action": "SCMP_ACT_ERRNO", "errnoRet": 1}]}'
	probe="{\"destination\": \"/probe\", \"type\": \"bind\", \"source\": \"$disk\", \"options\": [\"rbind\", \"ro\"]}"
	resources='"resources": {"memory": {"limit": 67108864}, "pids": {"limit": 32}}'
	sed -e 's/"terminal": true/"terminal": false/' \
		-e 's/"hostname": "runc"/"hostname": "box"/' \
		-e "s|\"sh\"\$|\"sh\", $2|" \
		-e "s|\"path\": \"rootfs\"|\"path\": \"$store/layers/$busybox\"|" \
		-e "s|\"mounts\": \\[|\"mounts\": [$probe,|" \
		-e "s|\"linux\": {|\"linux\": {$resources, \"seccomp\": $seccomp,|" \
		"$b/config.json" > "$b/config.edited" && mv "$b/config.edited" "$b/config.json"
}

# The images, each a read-only snapshot named by its top layer's chain id.
busybox=$(hull image unpack "$disk/busybox" "$store" 2> "$out/unpack.err")
if [ -n "$busybox" ] && [ -x "$store/layers/$busybox/bin/busybox" ]; then pass unpack-busybox; else fail unpack-busybox "$(tail -n 1 "$out/unpack.err")"; fi
alpine=$(hull image unpack "$disk/alpine" "$store" 2>> "$out/unpack.err")
if [ -n "$alpine" ] && [ -f "$store/layers/$alpine/etc/alpine-release" ]; then pass unpack-alpine; else fail unpack-alpine "$(tail -n 1 "$out/unpack.err")"; fi

# box: create, state, start, its probes, kill, delete.
step spec bundle box '"/probe/probe.sh"'
check spec-edited '"hostname": "box"' "$bundles/box/config.json"
hull create --bundle "$bundles/box" box > "$out/box.log" 2>&1 < /dev/null
if status box created; then pass created; else fail created "$(tail -n 1 "$out/box.log")"; fi
hull list > "$out/list.txt" 2>&1
check listed '^box +0*[0-9]+ +created ' "$out/list.txt"
step start hull start box
if status box running; then pass running; else fail running "hull state box says no running"; fi
if written "$out/box.log" '^probe: done'; then pass probed; else fail probed "the probe did not finish"; fi
check id '^id: uid=0\(root\) gid=0\(root\)' "$out/box.log"
check hostname '^hostname: box$' "$out/box.log"
check status '^Uid:[[:space:]]+0[[:space:]]' "$out/box.log"
check ps '^ps: 1 [0-9]+ ?$' "$out/box.log"
check memory-max '^memory.max: 67108864$' "$out/box.log"
check mount ' /proc type proc ' "$out/box.log"
check sysv '^sysv: ok$' "$out/box.log"
check seccomp '^seccomp: Operation not permitted$' "$out/box.log"
step kill hull kill box TERM
if status box stopped; then pass stopped; else fail stopped "hull state box says not stopped"; fi
step delete hull delete box
hull state box > "$out/gone.txt" 2>&1
check deleted 'container does not exist' "$out/gone.txt"

# hog: 100 MB sorted in 64 MiB fails, memory.events counts it, and /proc
# still answers.
step hog-spec bundle hog '"/probe/hog.sh"'
hull run --bundle "$bundles/hog" hog > "$out/hog.log" 2>&1 < /dev/null
check hog-refused '^hog: refused$' "$out/hog.log"
check hog-counted '^hog: max above 0$' "$out/hog.log"
check hog-proc '^hog: MemTotal:' "$out/hog.log"

# alpine: apk without a network, and an owner inside that is alice's
# outside.
a=$bundles/alpine
mkdir -p "$a" "$HOME/alpine-work"
rm -f "$HOME/alpine-work/owned" "$HOME/alpine-work/nested"
cat > "$a/config.json" <<EOF
{
	"ociVersion": "1.2.0",
	"process": {
		"args": ["sh", "/probe/alpine.sh"],
		"env": ["PATH=/usr/sbin:/usr/bin:/sbin:/bin"],
		"cwd": "/",
		"user": {"uid": 0, "gid": 0},
		"noNewPrivileges": true
	},
	"root": {"path": "$store/layers/$alpine", "readonly": true},
	"hostname": "alpine",
	"mounts": [
		{"destination": "/proc", "type": "proc", "source": "proc"},
		{"destination": "/dev", "type": "tmpfs", "source": "tmpfs"},
		{"destination": "/tmp", "type": "tmpfs", "source": "tmpfs"},
		{"destination": "/probe", "type": "bind", "source": "$disk", "options": ["rbind", "ro"]},
		{"destination": "/work", "type": "bind", "source": "$HOME/alpine-work", "options": ["rbind", "rw"]}
	],
	"linux": {
		"namespaces": [{"type": "pid"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}, {"type": "user"}],
		"uidMappings": [{"containerID": 0, "hostID": $own, "size": 1}, {"containerID": 1, "hostID": 100000, "size": 65536}],
		"gidMappings": [{"containerID": 0, "hostID": $group, "size": 1}, {"containerID": 1, "hostID": 100000, "size": 65536}]
	}
}
EOF
hull run --bundle "$a" alpine > "$out/alpine.log" 2>&1 < /dev/null
check apk-version '^apk-tools [0-9]' "$out/alpine.log"
check apk-info '^apk info: ok$' "$out/alpine.log"
check signals '^signals: ok$' "$out/alpine.log"
check chown '^chown: ok$' "$out/alpine.log"
check nested-stat '^nested: 0:0$' "$out/alpine.log"
check nested-chown '^nested: chown ok$' "$out/alpine.log"
check nested-unmapped '^nested: unmapped Invalid argument$' "$out/alpine.log"
check nested-other '^nested: other 65534:65534$' "$out/alpine.log"
check nested-chmod '^nested: chmod Operation not permitted$' "$out/alpine.log"
check unshare-r-root '^uidmap: root 0$' "$out/alpine.log"
check unshare-r-map '^uidmap: map 0 0 1$' "$out/alpine.log"
check unshare-r-again '^uidmap: again Operation not permitted$' "$out/alpine.log"
check uid-map-lines '^uidmap: lines \[\] map \[0 0 1\|1 1 100\|\]$' "$out/alpine.log"
check uid-map-second '^uidmap: second \[Operation not permitted\]$' "$out/alpine.log"
check uid-map-outside '^uidmap: outside \[Operation not permitted\] map \[\]$' "$out/alpine.log"
outside=$(stat -c %u "$HOME/alpine-work/owned" 2>/dev/null)
if [ "$outside" = "$own" ]; then pass owner-outside; else fail owner-outside "owned by '$outside', not $own"; fi

# linux-core's cases that need a container, in alpine with a network of its
# own and with set-user-ID programs that give what they say: its files are
# in the folder of alice's.
c=$bundles/core
mkdir -p "$c"
sed -e 's|"noNewPrivileges": true|"noNewPrivileges": false|' \
	-e 's|"args": \["sh", "/probe/alpine.sh"\]|"args": ["/probe/linux-core", "credentials", "users", "uts"]|' \
	-e 's|"env": \[|"env": ["TMPDIR=/work", |' \
	-e 's|"namespaces": \[|"namespaces": [{"type": "network"}, |' "$a/config.json" > "$c/config.json"
hull run --bundle "$c" core > "$out/core.log" 2>&1 < /dev/null
for about in credentials users uts; do
	check "core-$about" "^linux-core: $about ok\$" "$out/core.log"
done
# A dynamic program that a user of the container may run and not read, as a
# distribution's sudo is.
u=$bundles/unread
mkdir -p "$u"
sed -e 's|"/probe/linux-core", "credentials", "users", "uts"|"sh", "/probe/unread.sh"|' "$c/config.json" > "$u/config.json"
hull run --bundle "$u" unread > "$out/unread.log" 2>&1 < /dev/null
check unread-runs '^unread: ran$' "$out/unread.log"
check unread-read 'Permission denied' "$out/unread.log"
step core-filter-spec bundle core-filter '"-c", "exec /probe/linux-core --no-files exec_filter"'
hull run --bundle "$bundles/core-filter" core-filter > "$out/core-filter.log" 2>&1 < /dev/null
check core-filter '^linux-core: exec_filter ok$' "$out/core-filter.log"
step core-full-spec bundle core-full '"-c", "exec /probe/linux-core --no-files memory_full"'
hull run --bundle "$bundles/core-full" core-full > "$out/core-full.log" 2>&1 < /dev/null
check core-full '^linux-core: memory_full ok$' "$out/core-full.log"

# alpine twice from a writable snapshot of its layer: new names at the top
# of the root and in /dev, and the file at the top kept for the next run.
w=$bundles/alpine-writable
root=$store/containers/alpine-writable
mkdir -p "$w" "$store/containers"
subvolume delete "$root" > /dev/null 2>&1
step snapshot subvolume snapshot "$store/layers/$alpine" "$root"
sed -e 's|"readonly": true|"readonly": false|' -e "s|$store/layers/$alpine|$root|" \
	-e 's|/probe/alpine.sh|/probe/top.sh|' "$a/config.json" > "$w/config.json"
hull run --bundle "$w" top-1 > "$out/top-1.log" 2>&1 < /dev/null
check top-made '^top: made$' "$out/top-1.log"
hull run --bundle "$w" top-2 > "$out/top-2.log" 2>&1 < /dev/null
check top-kept '^top: kept made$' "$out/top-2.log"
if [ -f "$root/top-file" ] && [ -d "$root/top-folder" ]; then pass top-outside; else fail top-outside "no top-file or top-folder in $root"; fi

# The namespace calls inside a container (ADRs 0638 and 0639). Each program
# the containers below run says a line for each result, which the checks
# read. Their root masks /etc/shadow, which no change of the layer does.
probe=$disk/ns-probe
work=$HOME/ns-work
rm -rf "$work"
mkdir -p "$work/a" "$work/b" "$work/k" "$work/r/bin" "$work/r/lib" "$work/r/lib64" "$work/r/old"
every='{"type": "pid"}, {"type": "ipc"}, {"type": "uts"}, {"type": "mount"}, {"type": "cgroup"}, {"type": "user"}'
# with KIND PATH: the namespaces of every, but KIND, which joins the one at
# PATH (the network, which every leaves out, is added).
with() {
	case "$1" in
	network) echo "$every, {\"type\": \"network\", \"path\": \"$2\"}" ;;
	*) echo "$every" | sed "s|{\"type\": \"$1\"}|{\"type\": \"$1\", \"path\": \"$2\"}|" ;;
	esac
}
# config NAME PROGRAM NAMESPACES [MASKED]: a bundle of busybox's layer, its
# root read-only with /proc, a /dev, a /dev/shm for System V IPC and a /tmp
# of their own, the disk at /probe and a folder of the person's at /work,
# that runs sh /probe/PROGRAM as the root of a map of alice's id alone;
# NAMESPACES and MASKED are the items of linux.namespaces and
# linux.maskedPaths.
config() {
	mkdir -p "$bundles/$1"
	cat > "$bundles/$1/config.json" <<EOF
{
	"ociVersion": "1.2.0",
	"process": {
		"args": ["sh", "/probe/$2"],
		"env": ["PATH=/usr/sbin:/usr/bin:/sbin:/bin"],
		"cwd": "/",
		"user": {"uid": 0, "gid": 0},
		"noNewPrivileges": true
	},
	"root": {"path": "$store/layers/$busybox", "readonly": true},
	"hostname": "box",
	"mounts": [
		{"destination": "/proc", "type": "proc", "source": "proc"},
		{"destination": "/dev", "type": "tmpfs", "source": "tmpfs"},
		{"destination": "/dev/shm", "type": "tmpfs", "source": "shm", "options": ["nosuid", "noexec", "nodev", "mode=1777", "size=65536k"]},
		{"destination": "/tmp", "type": "tmpfs", "source": "tmpfs"},
		{"destination": "/probe", "type": "bind", "source": "$disk", "options": ["rbind", "ro"]},
		{"destination": "/work", "type": "bind", "source": "$work", "options": ["rbind", "rw"]}
	],
	"linux": {
		"namespaces": [$3],
		"maskedPaths": [$4],
		"uidMappings": [{"containerID": 0, "hostID": $own, "size": 1}],
		"gidMappings": [{"containerID": 0, "hostID": $group, "size": 1}]
	}
}
EOF
}
# same STEP WANT GOT: the two links are the same, and not empty.
same() {
	if [ -n "$2" ] && [ "$2" = "$3" ]; then pass "$1"; else fail "$1" "wanted '$2', got '$3'"; fi
}

# unshare -m, the masks, a sandbox of namespaces inside, and nsenter.
config ns ns.sh "$every" '"/etc/shadow"'
hull run --bundle "$bundles/ns" ns > "$out/ns.log" 2>&1 < /dev/null
check unshare-m-bind '^m: bind ok$' "$out/ns.log"
check unshare-m-tmpfs '^m: tmpfs ok$' "$out/ns.log"
check unshare-m-umount '^m: umount ok$' "$out/ns.log"
check unshare-m-chroot '^m: chroot bin lib lib64 old *$' "$out/ns.log"
check unshare-m-pivot '^m: pivot bin lib lib64 old *$' "$out/ns.log"
check unshare-m-view '^m: view 0 mounts, 0 files$' "$out/ns.log"
check mask-content '^k: shadow 0 passwd nonempty$' "$out/ns.log"
check mask-detach '^k: detach Invalid argument$' "$out/ns.log"
check mask-bind-root '^k: bind-root Invalid argument$' "$out/ns.log"
check mask-rbind '^k: rbind 0$' "$out/ns.log"
check mask-made-by-root '^k: mask made$' "$out/ns.log"
check mask-made '^k: made Invalid argument$' "$out/ns.log"
check sandbox-pid '^s: pid 1$' "$out/ns.log"
check sandbox-links '^s: links lo *$' "$out/ns.log"
for n in net pid mnt user; do
	check "sandbox-$n" "^s: $n differs$" "$out/ns.log"
done
check nsenter-sibling '^e: sibling Operation not permitted$' "$out/ns.log"
check nsenter-parent '^e: parent lo *$' "$out/ns.log"

# Joining by path: a container that holds an ipc and a cgroup namespace and
# a System V segment, and containers that join its ipc and its cgroup by
# the path /proc/PID/ns/NAME, and a network namespace of alice's own; a
# mount namespace is refused.
config hold hold.sh "$every"
hull create --bundle "$bundles/hold" hold > "$out/hold.log" 2>&1 < /dev/null
if status hold created; then pass hold-created; else fail hold-created "$(tail -n 1 "$out/hold.log")"; fi
step hold-start hull start hold
if written "$out/hold.log" '^hold: ready'; then pass hold-ready; else fail hold-ready "$(tail -n 1 "$out/hold.log")"; fi
holdpid=$(hull state hold | sed -n 's/.*"pid": *\([0-9][0-9]*\).*/\1/p')
for kind in ipc cgroup; do
	config "join-$kind" join.sh "$(with $kind /proc/$holdpid/ns/$kind)"
	hull run --bundle "$bundles/join-$kind" "join-$kind" > "$out/join-$kind.log" 2>&1 < /dev/null
	same "join-$kind-link" "$(sed -n "s/^hold: $kind //p" "$out/hold.log")" "$(sed -n "s/^join: $kind //p" "$out/join-$kind.log")"
done
check join-ipc-segment '^join: shm 1$' "$out/join-ipc.log"
config join-mount join.sh "$(with mount /proc/$holdpid/ns/mnt)"
hull create --bundle "$bundles/join-mount" join-mount > "$out/join-mount.log" 2>&1 < /dev/null
check join-mount-refused "cannot set one up inside another process's" "$out/join-mount.log"
rm -f "$out/np.pid"
"$probe" unshare "$out/np.pid" > "$out/np.log" 2>&1 < /dev/null
if written "$out/np.pid" '[0-9]'; then pass np-made; else fail np-made "$(tail -n 1 "$out/np.log")"; fi
np=$(cat "$out/np.pid" 2>/dev/null)
config join-net join.sh "$(with network /proc/$np/ns/net)"
hull run --bundle "$bundles/join-net" join-net > "$out/join-net.log" 2>&1 < /dev/null
same join-net-link "$("$probe" link /proc/$np/ns/net 2>&1)" "$(sed -n 's/^join: net //p' "$out/join-net.log")"
kill "$np" 2>/dev/null

# A pipe the container leaves in PATH is no program, and no one waits for
# its other end.
step pipe hull exec hold mkfifo -m 755 /work/true
step exec-past-pipe timeout 30 hull exec --env PATH=/work:/usr/bin:/bin hold true
timeout 30 hull exec hold /work/true > "$out/exec-pipe.log" 2>&1
check exec-pipe-refused 'permission denied' "$out/exec-pipe.log"

# A program that Hull, which has no capability in the container, finds and
# may run and not read. (The container's one user, its root, has them all.)
step run-only hull exec hold sh -c 'cp /bin/busybox /work/echo && chmod 111 /work/echo'
hull exec --env PATH=/work hold echo "echo: ran" > "$out/run-only.log" 2>&1
check exec-run-only '^echo: ran$' "$out/run-only.log"
step hold-kill hull kill hold TERM
if status hold stopped; then pass hold-stopped; else fail hold-stopped "hull state hold says not stopped"; fi
step hold-delete hull delete hold

# What a container is given: urandom by its number with a rule to read it
# (null and zero take writes on a read-only place too), /dev/shm read-only,
# and a mask over a folder with a bind beneath it.
config given given.sh "$every" '"/deep", "/tmp"'
number='"type": "c", "major": 1, "minor": 9'
sed -i -e "s|\"mounts\": \[|\"mounts\": [{\"destination\": \"/deep/in\", \"type\": \"bind\", \"source\": \"$disk\", \"options\": [\"rbind\"]},|" \
	-e "s|\"maskedPaths\"|\"devices\": [{\"path\": \"/dev/seeds\", $number}], \"readonlyPaths\": [\"/dev/shm\"], \"resources\": {\"devices\": [{\"allow\": false, \"access\": \"rwm\"}, {\"allow\": true, $number, \"access\": \"r\"}]}, \"maskedPaths\"|" \
	"$bundles/given/config.json"
hull run --bundle "$bundles/given" given > "$out/given.log" 2>&1 < /dev/null
check given-umask '^g: umask 0022$' "$out/given.log"
check given-no-new-privs '^g: NoNewPrivs: 1$' "$out/given.log"
check given-device '^g: device 8$' "$out/given.log"
check given-device-write '^g: device refuses$' "$out/given.log"
check given-read-only '^g: shm refuses$' "$out/given.log"
check given-masked '^g: masked 0 0$' "$out/given.log"

# Hull's state, which it trusts, in a bind of the folder above it, and of
# the root of a session, which is a view's own and is bound by its entries.
for hidden in "hidden-tmp /tmp /work" "hidden-root / /work/tmp"; do
	set -- $hidden
	config "$1" given.sh "$every"
	sed -i -e "s|\"source\": \"$work\"|\"source\": \"$2\"|" \
		-e "s|\"/probe/given.sh\"|\"-c\", \"ls -A $3/hull; touch $3/containers-runtime/$1\"|" "$bundles/$1/config.json"
	hull run --bundle "$bundles/$1" "$1" > "$out/$1.log" 2>&1 < /dev/null
	if [ ! -s "$out/$1.log" ] && [ -e "$out/$1" ]; then pass "$1"; else fail "$1" "$(tail -n 1 "$out/$1.log")"; fi
done

# A signal to a container that has not started ends it.
config made hold.sh "$every"
hull create --bundle "$bundles/made" made > "$out/made.log" 2>&1 < /dev/null
step made-kill hull kill made TERM
if status made stopped; then pass made-stopped; else fail made-stopped "hull state made says not stopped"; fi
step made-delete hull delete made

# A container does not outlive its keeper: lone, and guest, which joined the
# number space of host, whose process 1 is not guest's to end and lives on.
# The two have IDs that are alike in all that their domains' names hold.
host=myservice-production-web-1
guest=myservice-production-web-2
# held NAME NAMESPACES: the container NAME runs hold.sh, with process 1's
# number in $first.
held() {
	config "$1" hold.sh "$2"
	hull create --bundle "$bundles/$1" "$1" > "$out/$1.log" 2>&1 < /dev/null
	step "$1-start" hull start "$1"
	if written "$out/$1.log" '^hold: ready'; then pass "$1-ready"; else fail "$1-ready" "$(tail -n 1 "$out/$1.log")"; fi
	first=$(hull state "$1" | sed -n 's/.*"pid": *\([0-9][0-9]*\).*/\1/p')
	if [ -n "$first" ] && [ -e "/processes/$first" ]; then pass "$1-running"; else fail "$1-running" "no process '$first'"; fi
}
# unkept NAME: the container NAME, whose process 1 is $first, ends once its
# keeper is killed, and is deleted.
unkept() {
	step "$1-keeper" kill -9 "$(sed -n 's/.*"keeper": *\([0-9][0-9]*\).*/\1/p' "/tmp/hull/$1/state.json")"
	step "$1-delete" hull delete --force "$1"
	if [ -e "/processes/$first" ]; then fail "$1-gone" "process $first still runs"; else pass "$1-gone"; fi
}
held lone "$every"
unkept lone
held $host "$every"
hostpid=$first
held $guest "$(with pid /proc/$hostpid/ns/pid)"
paths=$(sed -n 's/^domain: //p' "/processes/$hostpid/status" "/processes/$first/status" | sort -u | wc -l)
if [ "$paths" = 2 ]; then pass domains-differ; else fail domains-differ "the two containers' domains have $paths names"; fi
unkept $guest
if [ -e "/processes/$hostpid" ] && status $host running; then pass host-lives; else fail host-lives "process $hostpid ended with $guest's keeper"; fi
step host-delete hull delete --force $host

if [ "$failed" -eq 0 ]; then
	echo "containers-runtime: every step passed"
else
	echo "containers-runtime: $failed steps FAILED"
fi
"#;

/// What the busybox container runs: its probes, one line each, then it
/// waits for TERM, which a process 1 takes only with a handler.
const PROBE: &str = r#"#!/bin/sh
trap 'exit 0' TERM
echo "id: $(id)"
echo "hostname: $(hostname)"
head -n 12 /proc/self/status
ps > /dev/shm/ps
echo "ps: $(sed 1d /dev/shm/ps | awk '{ print $1 }' | tr '\n' ' ')"
echo "memory.max: $(cat /sys/fs/cgroup/memory.max)"
mount
if ipcs -m > /dev/null 2>&1; then echo "sysv: ok"; else echo "sysv: failed"; fi
echo "seccomp: $(mkdir /dev/shm/refused 2>&1 | sed 's/.*: //')"
echo "probe: done"
sleep 600 &
wait
"#;

/// What the hog container runs: a sort of 100 MB of zeros, one line, in
/// 64 MiB.
const HOG: &str = r#"#!/bin/sh
if head -c 100000000 /dev/zero | sort > /dev/null 2>&1; then echo "hog: sorted"; else echo "hog: refused"; fi
if awk '$1 == "max" && $2 > 0 { found = 1 } END { exit !found }' /sys/fs/cgroup/memory.events; then
	echo "hog: max above 0"
fi
echo "hog: $(head -n 1 /proc/meminfo)"
"#;

/// What the alpine container runs.
const ALPINE: &str = r#"#!/bin/sh
apk --version
# With no repositories, apk info reads the installed packages alone and
# never tries the network, which the container does not have.
if apk --repositories-file /dev/null info > /dev/null 2>&1; then echo "apk info: ok"; fi
# hull run blocks the signals it passes on, and the container has none of
# them blocked: TERM ends a shell that does not handle it.
if sh -c 'kill -TERM $$; exit 0'; then echo "signals: held"; else echo "signals: ok"; fi
if touch /work/owned && chown 33:33 /work/owned; then echo "chown: ok"; fi
# A user namespace made in the container has the container's files by its
# own ids (ADR 0639): its root is the container's, so its file shows 0:0
# and takes chown to 0 and EINVAL to 5, which it has no id for; the file of
# the container's 33, which it has none for either, shows 65534, and the
# capabilities of its root pass nothing over it.
if touch /work/nested && unshare -U -r sh -c '
	echo "nested: $(stat -c %u:%g /work/nested)"
	chown 0:0 /work/nested && echo "nested: chown ok"
	echo "nested: unmapped $(chown 5:5 /work/nested 2>&1 | sed "s/.*: //")"
	echo "nested: other $(stat -c %u:%g /work/owned)"
	echo "nested: chmod $(chmod 600 /work/owned 2>&1 | sed "s/.*: //")"
'; then echo "nested: done"; fi
# apart PID: waits up to 30 seconds for the process to be in a user
# namespace of its own.
apart() {
	i=0
	while [ "$(readlink /proc/$1/ns/user)" = "$(readlink /proc/self/ns/user)" ] && [ $i -lt 30 ]; do
		sleep 1
		i=$((i + 1))
	done
}
# unshare -r in the container (ADR 0639): its root is 0, which the map
# shows; the map is written once, and by the container's root, as many
# lines as it likes within the ids the container has, and none outside
# them.
unshare -r sh -c '
	echo "uidmap: root $(id -u)"
	echo "uidmap: map $(tr -s " " < /proc/self/uid_map | sed "s/^ //")"
	echo "uidmap: again $({ echo "0 0 1" > /proc/self/uid_map; } 2>&1 | sed "s/.*: //")"
'
unshare -U sleep 30 &
first=$!
apart $first
echo "uidmap: lines [$({ echo -e '0 0 1\n1 1 100' > /proc/$first/uid_map; } 2>&1 | sed 's/.*: //')] map [$(sed 's/  */ /g; s/^ //' /proc/$first/uid_map | tr '\n' '|')]"
echo "uidmap: second [$({ echo "0 0 1" > /proc/$first/uid_map; } 2>&1 | sed 's/.*: //')]"
kill $first
unshare -U sleep 30 &
second=$!
apart $second
echo "uidmap: outside [$({ echo -e '0 0 1\n1 70000 1' > /proc/$second/uid_map; } 2>&1 | sed 's/.*: //')] map [$(sed 's/  */ /g; s/^ //' /proc/$second/uid_map | tr '\n' '|')]"
kill $second
"#;

/// What the busybox container with `/etc/shadow` masked runs: the root of
/// a container unshares and mounts, tries the masks, makes a sandbox of
/// namespaces, and enters another one's network. Each result is a line.
///
/// The view of a container is owned by the person's map, not by the map the
/// container runs in, so its root mounts and unmounts in a copy of the view
/// (`unshare -m`) and in no other.
const NS: &str = r#"#!/bin/sh
# The copy mounts and changes its root while this view is looked at: it
# says it is ready, waits to be seen, and goes on.
unshare -m sh /probe/ns-mount.sh &
mounter=$!
i=0
while [ ! -e /work/ready ] && [ $i -lt 30 ]; do
	sleep 1
	i=$((i + 1))
done
echo "m: view $(grep -c -e ' /work/[abr] ' /proc/self/mounts) mounts, $(find /work/a /work/b /work/r -type f | wc -l) files"
touch /work/seen
wait $mounter
# /etc/shadow is masked by Hull, which no one in the container may detach,
# nor leave out of a copy of the tree; a mask the container's root makes is
# locked for a user namespace made after it.
unshare -m sh /probe/ns-mask.sh
# A sandbox with its own processes, mounts, network and users inside.
export outer_net=$(readlink /proc/self/ns/net) outer_pid=$(readlink /proc/self/ns/pid)
export outer_mnt=$(readlink /proc/self/ns/mnt) outer_user=$(readlink /proc/self/ns/user)
unshare -Urmnpf --mount-proc sh /probe/ns-sandbox.sh
# A sibling's network space is the owner's: the root of a user namespace
# beside it may not enter it, and the root of the one above may.
unshare -Urn sleep 30 &
sibling=$!
i=0
while [ "$(readlink /proc/$sibling/ns/net)" = "$outer_net" ] && [ $i -lt 30 ]; do
	sleep 1
	i=$((i + 1))
done
echo "e: sibling $(unshare -Ur nsenter -t $sibling -n true 2>&1 | sed 's/.*: //')"
echo "e: parent $(nsenter -t $sibling -n ip -o link 2>&1 | sed -E 's/^[0-9]+: ([^:@]+).*/\1/' | tr '\n' ' ')"
kill $sibling
"#;

/// What `unshare -m` runs in the container: a copy of the mounts, in which
/// the root of the container binds, mounts a tmpfs, unmounts, changes its
/// root with `chroot` and with `pivot_root`. `/etc` has the mask beneath
/// it, which no plain bind may take, so the disk is what it binds. The
/// root changes in one program, as `pivot_root` changes the root of the
/// caller alone.
const NS_MOUNT: &str = r#"#!/bin/sh
mount --bind /probe /work/a && [ -f /work/a/ns-mount.sh ] && echo "m: bind ok"
mount -t tmpfs tmpfs /work/b && touch /work/b/made && echo "m: tmpfs ok"
touch /work/ready
i=0
while [ ! -e /work/seen ] && [ $i -lt 30 ]; do
	sleep 1
	i=$((i + 1))
done
umount /work/b && [ ! -e /work/b/made ] && echo "m: umount ok"
# A new root with the programs, which are dynamic, and their libraries.
mount --bind /work/r /work/r && mount --bind /bin /work/r/bin && mount --bind /lib /work/r/lib &&
	mount --bind /lib64 /work/r/lib64
echo "m: chroot $(chroot /work/r /bin/ls / | tr '\n' ' ')"
echo "m: pivot $(/probe/ns-probe pivot /work/r | tr '\n' ' ')"
"#;

/// What `unshare -m` runs in the container for the masks: a copy of the
/// mounts, in which Hull's attachments are locked.
const NS_MASK: &str = r#"#!/bin/sh
echo "k: shadow $(wc -c < /etc/shadow) passwd $([ -s /etc/passwd ] && echo nonempty)"
echo "k: detach $(umount /etc/shadow 2>&1 | sed 's/.*: //')"
echo "k: bind-root $(mount --bind / /work/k 2>&1 | sed 's/.*: //')"
if mount --rbind / /work/k; then echo "k: rbind $(wc -c < /work/k/etc/shadow)"; fi
mount -t tmpfs tmpfs /work/b && touch /work/b/made && echo "k: mask made"
echo "k: made $(unshare -Urm umount /work/b 2>&1 | sed 's/.*: //')"
"#;

/// What runs as process 1 of the sandbox: its own numbers, links and
/// namespaces, each different from the container's.
const NS_SANDBOX: &str = r#"#!/bin/sh
echo "s: pid $$"
echo "s: links $(ip -o link 2>&1 | sed -E 's/^[0-9]+: ([^:@]+).*/\1/' | tr '\n' ' ')"
for n in net pid mnt user; do
	eval "outer=\$outer_$n"
	if [ "$(readlink /proc/self/ns/$n)" = "$outer" ]; then echo "s: $n same"; else echo "s: $n differs"; fi
done
"#;

/// What the container runs that has a program its users may run and not
/// read: alpine's busybox, which is dynamic, as one of them.
const UNREAD: &str = r#"#!/bin/sh
cp /bin/busybox /work/echo && chmod 111 /work/echo
su -s /bin/sh nobody -c '/work/echo "unread: ran"; cat /work/echo'
"#;

/// What the container whose namespaces others join runs: its links, a
/// System V segment, and then it waits for TERM.
const HOLD: &str = r#"#!/bin/sh
trap 'exit 0' TERM
echo "hold: ipc $(readlink /proc/self/ns/ipc)"
echo "hold: cgroup $(readlink /proc/self/ns/cgroup)"
/probe/ns-probe shm
echo "hold: ready"
sleep 600 &
wait
"#;

/// What a container that joined a namespace by its path runs: the links
/// it has and the System V segments it sees.
const JOIN: &str = r#"#!/bin/sh
echo "join: ipc $(readlink /proc/self/ns/ipc)"
echo "join: cgroup $(readlink /proc/self/ns/cgroup)"
echo "join: net $(readlink /proc/self/ns/net)"
echo "join: shm $(ipcs -m | grep -c 0x00004d4b)"
"#;

/// What the container runs that shows what it was given: a line for each.
const GIVEN: &str = r#"#!/bin/sh
echo "g: umask $(umask)"
echo "g: NoNewPrivs: $(sed -n 's/^NoNewPrivs:[^0-9]*//p' /proc/self/status)"
echo "g: device $(head -c 8 /dev/seeds | wc -c)"
if { echo x > /dev/seeds; } 2> /dev/null; then echo "g: device takes"; else echo "g: device refuses"; fi
if touch /dev/shm/made 2> /dev/null; then echo "g: shm takes"; else echo "g: shm refuses"; fi
echo "g: masked $(ls -A /deep | wc -l) $(ls -A /tmp | wc -l)"
"#;

/// The C program of [`HELPER_FILE`], by what it is given: `unshare FILE`
/// does what `unshare --user --net --fork sleep` does and writes the
/// number of the sleeper, here a process that waits to be killed, to FILE;
/// `link PATH` prints what the link says, which a shell of Dukovo cannot
/// read for `/proc/N/ns/*`; `shm` makes a System V segment with the key
/// 0x4d4b and ends, leaving it, as `ipcmk -M` does; `pivot DIR` makes the
/// folder DIR its root with `pivot_root`, which changes the root of the
/// caller alone, and lists it; `name ADDRESS PORT` connects to the IPv4
/// ADDRESS and PORT by TCP and prints the address `getsockname` gives the
/// connection as `name A.B.C.D`, then the first line it reads as `read
/// LINE`, for containers-network.
pub(super) const HELPER: &str = r#"#define _GNU_SOURCE
#include <arpa/inet.h>
#include <netinet/in.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ipc.h>
#include <sys/shm.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <unistd.h>

int main(int argc, char **argv) {
	if (argc == 3 && strcmp(argv[1], "unshare") == 0) {
		if (unshare(CLONE_NEWUSER | CLONE_NEWNET) != 0) {
			perror("unshare");
			return 1;
		}
		pid_t child = fork();
		if (child < 0) {
			perror("fork");
			return 1;
		}
		if (child == 0) {
			FILE *file = fopen(argv[2], "w");
			if (file == NULL) {
				perror(argv[2]);
				_exit(1);
			}
			fprintf(file, "%d\n", (int)getpid());
			fclose(file);
			for (;;) {
				pause();
			}
		}
		return 0;
	}
	if (argc == 3 && strcmp(argv[1], "link") == 0) {
		char text[256];
		ssize_t length = readlink(argv[2], text, sizeof text - 1);
		if (length < 0) {
			perror(argv[2]);
			return 1;
		}
		text[length] = '\0';
		puts(text);
		return 0;
	}
	if (argc == 2 && strcmp(argv[1], "shm") == 0) {
		int id = shmget(0x4d4b, 4096, IPC_CREAT | 0600);
		if (id < 0) {
			perror("shmget");
			return 1;
		}
		printf("shm %d\n", id);
		return 0;
	}
	if (argc == 3 && strcmp(argv[1], "pivot") == 0) {
		if (chdir(argv[2]) != 0 || syscall(SYS_pivot_root, ".", "old") != 0 || chdir("/") != 0) {
			perror("pivot_root");
			return 1;
		}
		execl("/bin/ls", "ls", "/", (char *)NULL);
		perror("ls");
		return 1;
	}
	if (argc == 4 && strcmp(argv[1], "name") == 0) {
		struct sockaddr_in to = {.sin_family = AF_INET};
		to.sin_port = htons((unsigned short)atoi(argv[3]));
		int fd = socket(AF_INET, SOCK_STREAM, 0);
		if (fd < 0 || inet_pton(AF_INET, argv[2], &to.sin_addr) != 1
		    || connect(fd, (struct sockaddr *)&to, sizeof to) != 0) {
			perror("connect");
			return 1;
		}
		struct sockaddr_in own;
		socklen_t length = sizeof own;
		char text[INET_ADDRSTRLEN];
		if (getsockname(fd, (struct sockaddr *)&own, &length) != 0
		    || inet_ntop(AF_INET, &own.sin_addr, text, sizeof text) == NULL) {
			perror("getsockname");
			return 1;
		}
		printf("name %s\n", text);
		char line[128];
		ssize_t got = read(fd, line, sizeof line - 1);
		if (got < 0) {
			perror("read");
			return 1;
		}
		line[got] = '\0';
		line[strcspn(line, "\n")] = '\0';
		printf("read %s\n", line);
		return 0;
	}
	fprintf(stderr, "usage: ns-probe unshare FILE | link PATH | shm | pivot DIR | name ADDRESS PORT\n");
	return 2;
}
"#;

/// What the alpine container from a writable root runs: the first time,
/// it makes a file and a folder at the top of its root and a file in its
/// `/dev`; the next time, it finds the file.
const TOP: &str = r#"#!/bin/sh
if [ -f /top-file ]; then echo "top: kept $(cat /top-file)"; exit 0; fi
if echo made > /top-file && mkdir /top-folder && touch /dev/top-device; then echo "top: made"; fi
"#;

/// The disk: FAT32 with room for both images' layers and the scripts.
const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    container_images_disk(64 * 1024, LABEL),
];

/// The test.
pub const CASE: Case = Case {
    name: "containers-runtime",
    about: "Hull, Dukovo's container runtime (ADR 0635), runs OCI containers as alice: hull image unpack makes busybox's and alpine's layers snapshots in her Btrfs home; hull spec --rootless, edited with sed, gives the host name box, 64 MiB, 32 threads and a seccomp filter; create, state, list, start, kill TERM and delete; inside, id, the host name, /proc/self/status, ps, memory.max, mount, System V and the filter say what the container is; a memory hog fails its allocation and memory.events counts it; alpine's apk runs without a network, an owner set inside is alice's outside, and a user namespace its root makes sees the files by its own ids (ADR 0639); from a writable snapshot, alpine makes a file and a folder at the top of its root and a file in /dev, and the file is there when it runs again (ADR 0640); in a container with /etc/shadow masked, unshare -m gives its root a copy of the mounts to bind, mount, unmount, chroot and pivot_root in, with the container's view unchanged, the mask cannot be detached or left out of a copy, a mask its root made is locked after unshare -Urm, a sandbox of unshare -Urmnpf --mount-proc has its own process 1, lo and links, and nsenter into a sibling sandbox's network is refused; alpine's unshare -r gives root 0, a map written once and several lines within the container's ids; containers join another's ipc and cgroup by /proc/PID/ns path and see its links and System V segment, and one joins the network namespace of a process of alice's, while a mount namespace path is refused (ADRs 0638 and 0639); linux-core's cases for a container pass in one: its credentials, two of its users who reach no process of each other's and see nothing of it in /proc but what everyone does, set-user-ID programs and scripts, programs that they may run and not read (ADR 1346), its host name and its seccomp filter (ADRs 0632 and 0634), and /proc and netlink sockets that linuxd still answers once the container's memory is full (ADR 0953); hull exec goes past a pipe in PATH and runs a program its user may not read, a container has a file mode mask of 022, no_new_privs without a profile, urandom by its number to read alone, a read-only /dev/shm and an empty folder over a masked one with a bind in it, a bind of /tmp or of / shows no state of Hull's, and a container whose keeper is killed ends and is deleted, one that joined another's number space too, while the other lives on (ADR 0635)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "",
    cpus: 2,
    memory: "2G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: containers_runtime,
    disks: DISKS,
    second: None,
};

/// Makes the disk the containers tests share: FAT32 holding busybox's and
/// alpine's layouts and the scripts of `containers-runtime` and
/// `containers-monitor`.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    let staged = ctx.target.join("containers-runtime").join("disk");
    if staged.exists() {
        std::fs::remove_dir_all(&staged)
            .map_err(|err| format!("clearing {}: {err}", staged.display()))?;
    }
    std::fs::create_dir_all(&staged)
        .map_err(|err| format!("making {}: {err}", staged.display()))?;
    for (name, fixture) in container_fixtures::hull_fixtures()? {
        container_fixtures::write_layout(ctx, &name, &fixture, &staged.join(&name))
            .map_err(|err| err.to_string())?;
    }
    let files = [
        (SCRIPT_FILE, SCRIPT),
        (PROBE_FILE, PROBE),
        (HOG_FILE, HOG),
        (ALPINE_FILE, ALPINE),
        (TOP_FILE, TOP),
        (NS_FILE, NS),
        (NS_MOUNT_FILE, NS_MOUNT),
        (NS_MASK_FILE, NS_MASK),
        (NS_SANDBOX_FILE, NS_SANDBOX),
        (HOLD_FILE, HOLD),
        (JOIN_FILE, JOIN),
        (GIVEN_FILE, GIVEN),
        (UNREAD_FILE, UNREAD),
        (super::containers_monitor::SCRIPT_FILE, super::containers_monitor::SCRIPT),
        (super::containers_monitor::TALK_FILE, super::containers_monitor::TALK),
    ];
    for (name, text) in files.into_iter().chain(super::containers_network::FILES.iter().copied()) {
        let file = staged.join(name);
        std::fs::write(&file, text).map_err(|err| format!("writing {}: {err}", file.display()))?;
    }
    build_helper(ctx, &staged.join(HELPER_FILE))?;
    super::linux_programs::build_core_with(ctx, "cc", &staged.join(CORE_FILE))?;
    let mut mkfs = std::process::Command::new(fat_tool("mkfs.fat"));
    mkfs.args(["-F", "32", "-n", disk.label, "-i", "494d4753", "-C"])
        .arg(path)
        .arg(disk.kib.to_string());
    host_tool(&mut mkfs)?;
    let mut entries: Vec<PathBuf> = std::fs::read_dir(&staged)
        .map_err(|err| format!("reading {}: {err}", staged.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    entries.sort();
    let mut copy = std::process::Command::new("mcopy");
    copy.args(["-s", "-i"]).arg(path).args(&entries).arg("::/");
    host_tool(&mut copy).map(drop)
}

/// Builds [`HELPER`] as a static Linux program with the build machine's
/// compiler, as `linux-programs` builds its C programs.
fn build_helper(ctx: &Ctx, program: &Path) -> Result<(), String> {
    build_static_c(ctx, "ns-probe", HELPER, program)
}

/// Builds the C program `text` as a static Linux program at `program`,
/// from a source file of `name` in this case's folder of the build
/// directory, for the cases that put a small program of their own on a
/// disk.
pub(super) fn build_static_c(
    ctx: &Ctx,
    name: &str,
    text: &str,
    program: &Path,
) -> Result<(), String> {
    let folder = ctx.target.join("containers-runtime");
    std::fs::create_dir_all(&folder)
        .map_err(|err| format!("creating {}: {err}", folder.display()))?;
    let source = folder.join(format!("{name}.c"));
    std::fs::write(&source, text).map_err(|err| format!("writing {}: {err}", source.display()))?;
    let mut cc = std::process::Command::new("cc");
    cc.args(["-std=c11", "-O2", "-Wall", "-Wextra", "-static"]).arg("-o").arg(program).arg(&source);
    host_tool(&mut cc).map(drop)
}

/// Runs `script` from the disk and checks that every step passed, with
/// the lines of those that did not.
pub(super) fn run_steps(vm: &mut Vm, script: &str, test: &str, seconds: u64) -> Result<(), String> {
    run_within(vm, &format!("clear; sh {VOLUME}/{script}"), seconds)?;
    let screen = vm.screen()?;
    if screen.iter().any(|line| line.trim() == format!("{test}: every step passed")) {
        return Ok(());
    }
    let failed: Vec<&str> = screen
        .iter()
        .map(|line| line.trim())
        .filter(|line| line.starts_with(&format!("{test}: ")))
        .collect();
    Err(format!("{test}: not every step passed: {}", failed.join("; ")))
}

fn containers_runtime(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    run_steps(vm, SCRIPT_FILE, "containers-runtime", RUN_SECONDS)?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_program_the_script_runs_is_on_the_disk() {
        for file in [PROBE_FILE, HOG_FILE, ALPINE_FILE, TOP_FILE] {
            assert!(SCRIPT.contains(&format!("/probe/{file}")), "{file} is never run");
        }
        assert!(SCRIPT.contains("hull spec --rootless"));
        for command in ["create", "start", "state", "list", "kill", "delete", "run"] {
            assert!(SCRIPT.contains(&format!("hull {command} ")), "hull {command}");
        }
    }

    #[test]
    fn linux_core_runs_every_case_that_needs_a_container() {
        let source = include_str!("../../../../../userspace/linux/core.c");
        let table = source.split_once("NAMED_ONLY[] = {").unwrap().1.split_once("};").unwrap().0;
        for line in table.lines().filter_map(|line| line.trim().strip_prefix("{\"")) {
            let case = line.split_once('"').unwrap().0;
            assert!(SCRIPT.contains(&format!("/probe/{CORE_FILE}")));
            let named = SCRIPT.contains(&format!("\"{case}\""))
                || SCRIPT.contains(&format!("--no-files {case}"));
            assert!(named, "no container runs linux-core's case {case}");
        }
    }

    #[test]
    fn each_wait_is_bounded_by_30_seconds() {
        assert_eq!(SCRIPT.matches("while [ $i -lt 30 ]").count(), 2);
        assert!(SCRIPT.contains("sleep 1"));
        // The programs that wait for a process of their own, each once.
        assert_eq!(NS.matches("[ $i -lt 30 ]").count(), 2);
        assert_eq!(NS_MOUNT.matches("[ $i -lt 30 ]").count(), 1);
        assert_eq!(ALPINE.matches("[ $i -lt 30 ]").count(), 1);
    }

    #[test]
    fn the_namespace_steps_run_their_programs_from_the_disk() {
        for file in [NS_FILE, HOLD_FILE, JOIN_FILE, GIVEN_FILE] {
            assert!(SCRIPT.contains(&format!(" {file} ")), "{file} is no bundle's program");
        }
        assert!(NS.contains(&format!("/probe/{NS_MOUNT_FILE}")));
        assert!(NS.contains(&format!("/probe/{NS_MASK_FILE}")));
        assert!(NS.contains(&format!("/probe/{NS_SANDBOX_FILE}")));
        assert!(HOLD.contains(&format!("/probe/{HELPER_FILE} shm")));
        assert!(SCRIPT.contains(&format!("$disk/{HELPER_FILE}")));
        for mode in ["unshare", "link", "shm", "pivot", "name"] {
            assert!(HELPER.contains(&format!("\"{mode}\"")), "{mode}");
        }
        for line in ["m: bind ok", "k: detach", "s: pid", "e: sibling", "e: parent"] {
            let said = [NS, NS_MOUNT, NS_MASK, NS_SANDBOX];
            assert!(said.iter().any(|program| program.contains(line)), "{line}");
        }
        for line in ["join: ipc ", "join: cgroup ", "join: net ", "join: shm "] {
            assert!(JOIN.contains(line), "{line}");
        }
        for line in ["umask", "NoNewPrivs:", "device refuses", "shm refuses", "masked"] {
            assert!(GIVEN.contains(&format!("echo \"g: {line}")), "{line}");
        }
    }

    #[test]
    fn the_probe_writes_a_line_for_each_check_the_script_reads() {
        for line in ["id: ", "hostname: ", "ps: ", "memory.max: ", "sysv: ", "seccomp: ", "probe: done"] {
            assert!(PROBE.contains(&format!("echo \"{line}")), "{line}");
        }
        assert!(PROBE.contains("trap 'exit 0' TERM"));
        for line in ["hog: refused", "hog: max above 0", "hog: $(head"] {
            assert!(HOG.contains(line), "{line}");
        }
    }

    #[test]
    fn the_root_is_on_btrfs_and_the_images_on_the_second_disk() {
        assert_eq!(DISKS.len(), 2);
        assert_eq!(DISKS[1].fat, CONTAINER_IMAGES);
        assert_eq!(CONTAINER_IMAGES, 55);
    }
}
