// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A container is checkpointed and restored (Phase 18 step 7c, ADRs 0952 to
//! 0959). The disks and the Hull steps are those of the case containers-cpu,
//! on busybox's layer, with one static Linux program of this case, the probe
//! (`userspace/posix/linux/checkpoint-probe.c`), and two native programs of
//! the image, `checkpoint-guard` and `checkpoint-confined`.
//!
//! The probe makes 36 kinds of state (threads, memory of every kind, pipes,
//! Unix and TCP and UDP sockets, event files, timers, locks, System V
//! objects, a pseudo-terminal, a seccomp filter, clocks, and more). When it
//! gets USR1 it says, for each, a line that starts with `probe: PASS`, FAIL
//! or SKIP and the item's name, then a line `probe: round N` with the counts.
//! A round runs before the checkpoint and a second one after the restore, so
//! that each item is shown to survive. The case reads the lines of each round
//! and fails for every item that does not pass, and for each skip the step
//! did not allow.
//!
//! Hull's containers keep their output in a pipe that a program outside
//! copies to a log, as a restore makes a pipe again but cannot reopen a
//! file of the machine.
//!
//! Steps: the guard's checks of the kernel's side (a plain program cannot
//! restore a file it did not just make, one that is used or shared, or a
//! socket whose peer is another user's, a pseudo-terminal instance stops at
//! its limit, and memory that changes while a restore's calls fill or share
//! it is left alone); Hull alone (checkpoint, ten seconds away, restore, the
//! logs' words, memory within 5%, a second checkpoint and restore of the
//! restored container, the container's end); a native program that confined
//! itself, checkpoint-confined, which is as confined after a restore and runs
//! the code of its sealed memory files; a paused container
//! that is checkpointed and left running stays paused; what is refused, each
//! time with the container still there or not made: a lock or a TCP
//! connection without the option that carries it, a ping socket, a hull exec
//! process, a file that a program maps and another replaced, a restore without
//! the options, an image of a newer format or a truncated record, and a bundle
//! whose filter is not the image's; and Podman
//! (a checkpoint refused, with the container running on, while a published
//! port's stream to a native client and a connection to the machine go
//! through the machine's own stacks, container checkpoint and restore, a
//! checkpoint that leaves the container running, an export and two imports
//! of it under new names (the first's files have the image's owners), whose
//! probe holds no TCP connection as Podman takes no --tcp-established
//! with --name, a pre-dump and a later checkpoint with the pre-dump as its
//! parent, with 64 MiB of pages being written and other memory that only
//! moves with mremap, whose volume goes with the export and shows each
//! file's owner and mode as before, a container with a
//! terminal, and a restore that fails on a static IP that another container
//! holds and leaves nothing).
//!
//! Not covered here: an image edited to hold a thread whose instruction
//! pointer is in the kernel's half or whose filter chain lacks the spec's
//! (the kernel's tests cover both), System V message queues (which are not
//! carried), a connection kept through a published port (which goes
//! through the machine's own stacks and is refused), a shell at its prompt
//! (podman exec stands in for it), and another machine, which the lab's tests containers/migrate-export and
//! containers/migrate-import cover.
//!
//! Every wait is bounded and every command runs under `timeout`. Each check
//! says what it measured on the serial log. Run the case with `--timeout
//! 1800`.

use super::super::*;
use super::containers_cpu::HULL_HELPERS;
use super::containers_podman::{DISKS, PODMAN_FILE, first_run, install, power_off, ready, run_script};

/// How long the script may take, in seconds.
const RUN_SECONDS: u64 = 1500;

/// The test.
pub const CASE: Case = Case {
    name: "containers-checkpoint",
    about: "A container is checkpointed and restored (ADRs 0952 to 0959): the guard program shows that a plain program cannot restore a file it did not just make, one that is used or shared, or a Unix socket whose peer is another user, and that a pty instance stops at its limit; a probe that makes 36 kinds of state (threads, memory of every kind, pipes, Unix, TCP and UDP sockets, event files, timers, locks, System V objects, a pty, a seccomp filter, clocks) says PASS for each before a hull checkpoint and after a hull restore ten seconds later, the container is checkpointed and restored a second time, the dump and restore logs say frozen, settled, wrote, stopped, done, made and restored, the clocks' gap shows the time away and memory is within 5%; a native program that confined itself and runs code from sealed memory files is confined after a restore as before; podman refuses a checkpoint while a published port's stream and a connection to the machine go through the machine's own stacks and the container runs on, podman container checkpoint and restore bring a container back after 10 s, --leave-running, --export and --import twice from one export with the image's owners on the import's files, --pre-checkpoint and --with-previous write fewer pages the second time, a volume that goes with an export shows each file's owner and mode as before, and a container with a terminal is restored; a restore that cannot get its static IP leaves no container in Podman's list as paused nor in Hull's; a paused container checkpointed with --leave-running stays paused; a lock or a TCP connection without its option, a ping socket, a file that was replaced while a program maps it, a hull exec process, a restore without the options, an image of a newer format, a truncated record and another seccomp bundle are refused with the container still there or not made",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "",
    cpus: 4,
    memory: "3G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    // The card, as the Podman cases have it.
    qemu: &["-netdev", "user,id=n0", "-device", "virtio-net-pci,netdev=n0"],
    script: containers_checkpoint,
    disks: DISKS,
    second: None,
};

/// The probe's source, built static for Linux with the host's compiler as
/// the other programs of the cases are.
const PROBE_C: &str = include_str!("../../../../../userspace/posix/linux/checkpoint-probe.c");

/// The steps of this case.
const SCRIPT: &str = r#"seconds=120
# stamp: the seconds since the step began that Hull's logs put before a line.
stamp='^\([0-9]{2,}\.[0-9]{6}\) '
all="threads credentials memory-pattern memory-fork memory-shared memory-memfd memory-private-file memory-shared-file numbers children groups pipe unix-stream unix-seqpacket unix-datagram unix-listener eventfd timerfd signalfd pidfd inotify handlers timers deleted-file locks proc-file settings sysv tcp udp pty in-flight serve outside seccomp clocks"
unpack
# fresh NAME: empty folders for the probe's files, the image and the logs.
fresh() {
	rm -rf "$HOME/state-$1" "$HOME/image-$1" "$HOME/work-$1"
	mkdir -p "$HOME/state-$1" "$HOME/image-$1" "$HOME/work-$1"
}
# probe_bundle NAME ARGS: a bundle that runs the probe with ARGS, with its
# own files in a bind mount of a folder of the person's, as a container's
# root is read-only and its memory filesystems are not carried, and a network
# space with the loopback alone for its TCP connections.
probe_bundle() {
	fresh "$1"
	state_mount="{\"destination\": \"/state\", \"type\": \"bind\", \"source\": \"$HOME/state-$1\", \"options\": [\"rbind\", \"rw\"]},"
	bundle "$1" "\"-c\", \"exec /probe/checkpoint-probe $2\"" '' "$state_mount" || return 1
	sed -e 's|"namespaces": \[|"namespaces": [{"type": "network"},|' \
		-e 's|"ociVersion": "1.3.0",|"ociVersion": "1.3.0", "annotations": {"org.dukovo.hull.network": "none"},|' \
		"$bundles/$1/config.json" > "$bundles/$1/config.edited" && mv "$bundles/$1/config.edited" "$bundles/$1/config.json"
}
# up_logged NAME: as up, but process 1's output goes into a pipe that a
# program outside the container copies to NAME.log. A restore cannot reopen
# a file of the machine in the container's view, and makes a pipe again.
up_logged() {
	rm -f "$out/$1.created"
	{ timeout -k 2 60 hull create --bundle "$bundles/$1" "$1"; echo "$?" > "$out/$1.created"; } 2>&1 < /dev/null | cat > "$out/$1.log" &
	i=0
	while [ $i -lt 60 ] && [ ! -s "$out/$1.created" ]; do
		sleep 1
		i=$((i + 1))
	done
	timeout -k 2 60 hull start "$1" > "$out/$1.start" 2>&1 < /dev/null
}
# launch NAME: the container created, started and running, or a failed step.
launch() {
	up_logged "$1"
	if running "$1"; then pass "$1-running" "state says running"; else fail "$1-running" "$(tail -n 2 "$out/$1.log" | tr '\n' ' ')"; fi
}
# gone NAME: no container of the name is left, as a checkpoint deletes it.
gone() {
	if timeout -k 2 30 hull state "$1" > /dev/null 2>&1; then fail "$1-gone" "hull state still answers"; else pass "$1-gone" "no such container"; fi
}
# section FILE N: the lines of round N of the probe in FILE, up to and
# including its summary line.
section() {
	awk -v want="$2:" '/^probe: round / { if ($3 == want) { for (i = 0; i < n; i++) print held[i]; print; exit } n = 0; next } { held[n++] = $0 }' "$1"
}
# items STEP FILE SKIPS: every item says PASS in FILE, or SKIP if it is one of
# SKIPS, and no item says FAIL.
items() {
	for item in $all; do
		line=$(grep -E "^probe: (PASS|FAIL|SKIP) $item:" "$2" | head -n 1)
		case "$line" in
		"probe: PASS "*) pass "$1-$item" "$line" ;;
		"probe: SKIP "*)
			case " $3 " in
			*" $item "*) pass "$1-$item" "$line" ;;
			*) fail "$1-$item" "$line" ;;
			esac ;;
		*) fail "$1-$item" "${line:-no line for the item}" ;;
		esac
	done
	lacks "$1-no-failure" '^probe: FAIL' "$2"
}
# hull_round NAME LOG N SKIPS: the probe of container NAME, which writes LOG,
# checks all its items for the Nth time, and says so; its lines go through
# items.
hull_round() {
	run "$1-signal-$3" hull kill "$1" USR1
	exits "$1-signal-$3" 0
	waits "$1-round-$3" 60 grep "^probe: round $3:" "$2"
	section "$2" "$3" > "$out/$1-round-$3.txt"
	items "$1-round-$3" "$out/$1-round-$3.txt" "$4"
}
# plog NAME: Podman's log of the container, whole, in $out/NAME.plog.
plog() {
	timeout -k 2 60 podman logs "$1" > "$out/$1.plog" 2>&1 < /dev/null
}
# podman_round NAME N SKIPS: as hull_round, for a container of Podman's.
podman_round() {
	run "$1-signal-$2" podman kill --signal USR1 "$1"
	exits "$1-signal-$2" 0
	waits "$1-round-$2" 60 sh -c "timeout -k 2 60 podman logs $1 2>&1 | grep -q '^probe: round $2:'"
	plog "$1"
	section "$out/$1.plog" "$2" > "$out/$1-round-$2.txt"
	items "$1-round-$2" "$out/$1-round-$2.txt" "$3"
}
# memory NAME: the bytes of memory the container uses, as hull events --stats
# counts them.
memory() {
	timeout -k 2 30 hull events --stats "$1" 2> /dev/null | sed -n 's/.*"memory":{"usage":{"usage":\([0-9]*\).*/\1/p' | head -n 1
}
# close STEP BEFORE AFTER: AFTER is within 5% of BEFORE.
close() {
	if echo "$2 $3" | awk '{ d = $1 - $2; if (d < 0) d = -d; exit !($1 > 0 && d * 100 <= $1 * 5) }'; then pass "$1" "$2 then $3 bytes"; else fail "$1" "$2 then $3 bytes: more than 5% apart"; fi
}
# hull_restore NAME [OPTION]...: the container made again from its image, its
# output, through a pipe as up_logged has it, in NAME.r.log; the status is
# $code, for exits.
hull_restore() {
	run_name=$1-restore
	name=$1
	shift
	rm -f "$out/$name.r.code"
	{ timeout -k 2 120 hull restore --detach --image-path "$HOME/image-$name" --work-path "$HOME/work-$name" --bundle "$bundles/$name" --pid-file "$HOME/work-$name/pid" "$@" "$name"; echo "$?" > "$out/$name.r.code"; } 2>&1 < /dev/null | cat > "$out/$name.r.log" &
	i=0
	while [ $i -lt 130 ] && [ ! -s "$out/$name.r.code" ]; do
		sleep 1
		i=$((i + 1))
	done
	sleep 1
	code=$(cat "$out/$name.r.code" 2> /dev/null)
	code=${code:-124}
	echo "exit-status: $code" >> "$out/$run_name.out"
	cat "$out/$name.r.log" >> "$out/$run_name.out"
}
# stats_image STEP FILE: FILE is CRIU's statistics image, which podman
# --print-stats reads: the magics 0x55105940 and 0x57093306 as little-endian
# words, the payload's size, and a payload.
stats_image() {
	size=$(wc -c < "$2" 2> /dev/null | tr -d ' ')
	magic=$(echo $(od -An -tx1 -N8 -v "$2" 2> /dev/null))
	if [ "${size:-0}" -gt 12 ] && [ "$magic" = "40 59 10 55 06 33 09 57" ]; then pass "$1" "$size bytes, magic $magic"; else fail "$1" "$size bytes, magic '$magic': wanted more than 12 and 40 59 10 55 06 33 09 57"; fi
}
# hull_dump NAME [OPTION]...: the container's checkpoint.
hull_dump() {
	name=$1
	shift
	run "$name-checkpoint" hull checkpoint --image-path "$HOME/image-$name" --work-path "$HOME/work-$name" "$@" "$name"
}

# 0. The guard: what the kernel refuses a plain program.
run guard /system/tests/posix/checkpoint-guard
exits guard 0
check guard-passed '^guard: every check passed$' "$out/guard.out"
lacks guard-failures '^guard: FAIL' "$out/guard.out"

# 1. Hull alone: every item before, ten seconds away, every item after.
probe_bundle hl 'run /state' || fail hl-bundle "no bundle"
launch hl
waits hl-ready 60 grep '^probe: ready: ' "$out/hl.log"
sleep 3
hull_round hl "$out/hl.log" 1 "credentials serve outside"
used=$(memory hl)
hull_dump hl --tcp-established --file-locks
exits hl-checkpoint 0
gone hl
check hl-dump-frozen "${stamp}frozen in [0-9]+ us\$" "$HOME/work-hl/dump.log"
check hl-dump-settled "${stamp}settled in [0-9]+ us\$" "$HOME/work-hl/dump.log"
check hl-dump-wrote "${stamp}wrote [0-9]+ processes, [0-9]+ pages\$" "$HOME/work-hl/dump.log"
check hl-dump-stopped "${stamp}stopped the container\$" "$HOME/work-hl/dump.log"
check hl-dump-done "${stamp}done in [0-9]+ us\$" "$HOME/work-hl/dump.log"
stats_image hl-stats-dump "$HOME/work-hl/stats-dump"
if [ -s "$HOME/image-hl/hull.json" ]; then pass hl-image-finished "hull.json is there"; else fail hl-image-finished "no hull.json"; fi
sleep 10
hull_restore hl --tcp-established --file-locks
exits hl-restore 0
check hl-restore-made "${stamp}made [0-9]+ processes\$" "$HOME/work-hl/restore.log"
check hl-restore-away "${stamp}the container was away [0-9]+ s; its clocks go on\$" "$HOME/work-hl/restore.log"
check hl-restore-done "${stamp}restored in [0-9]+ us\$" "$HOME/work-hl/restore.log"
stats_image hl-stats-restore "$HOME/work-hl/stats-restore"
if running hl; then pass hl-restored-running "state says running"; else fail hl-restored-running "$(tail -n 2 "$out/hl.r.log" | tr '\n' ' ')"; fi
hull_round hl "$out/hl.r.log" 2 "credentials serve outside"
check hl-clock-gap 'largest gap: monotonic [0-9]+ ms, boottime [0-9]+ ms, real [0-9]{5,} ms' "$out/hl-round-2.txt"
close hl-memory "$used" "$(memory hl)"
# The restored container, with all its processes, is checkpointed and
# restored again: its standard descriptors are pipes of the restore's.
atleast hl-again-processes 2 "$(timeout -k 2 30 hull ps --format json hl | tr -d '[]' | tr ',' '\n' | wc -l)"
rm -rf "$HOME/image-hl" "$HOME/work-hl"
mkdir -p "$HOME/image-hl" "$HOME/work-hl"
hull_dump hl --tcp-established --file-locks
exits hl-checkpoint-again 0
gone hl
sleep 2
hull_restore hl --tcp-established --file-locks
exits hl-restore-again 0
check hl-restore-again-made "${stamp}made [0-9]+ processes\$" "$HOME/work-hl/restore.log"
if running hl; then pass hl-again-running "state says running"; else fail hl-again-running "$(tail -n 2 "$out/hl.r.log" | tr '\n' ' ')"; fi
hull_round hl "$out/hl.r.log" 3 "credentials serve outside"
run hl-term hull kill hl TERM
exits hl-term 0
waits hl-finished 60 grep '^probe: finished: 0 failed$' "$out/hl.r.log"
for item in threads-exit zombie-exit sysv-undo; do
	check "hl-$item" "^probe: PASS $item" "$out/hl.r.log"
done
down hl

# 1b. A native program that has confined itself (ADR 1400) and runs code from
# sealed memory files, one of which only its mapping keeps, is confined again.
# A Dukovo program takes no seccomp filter, so the bundle asks for none, which
# no_new_privs would.
confined_round() {
	run "cf-signal-$2" hull kill cf USR1
	exits "cf-signal-$2" 0
	waits "cf-round-$2" 30 grep "^confined: round $2:" "$1"
	check "cf-round-$2-passed" "^confined: round $2: 0 failed\$" "$1"
	lacks "cf-round-$2-failures" '^confined: FAIL' "$1"
}
fresh cf
if bundle cf '' '' '{"destination": "/system", "type": "bind", "source": "/system", "options": ["rbind", "ro"]},'; then
	sed -e 's|"noNewPrivileges": true|"noNewPrivileges": false|' -e 's|"sh", *$|"/system/tests/posix/checkpoint-confined"|' \
		"$bundles/cf/config.json" > "$bundles/cf/config.edited" && mv "$bundles/cf/config.edited" "$bundles/cf/config.json"
else
	fail cf-bundle "no bundle"
fi
launch cf
waits cf-ready 60 grep '^confined: ready$' "$out/cf.log"
confined_round "$out/cf.log" 1
hull_dump cf
exits cf-checkpoint 0
gone cf
hull_restore cf
exits cf-restore 0
if running cf; then pass cf-restored-running "state says running"; else fail cf-restored-running "$(tail -n 2 "$out/cf.r.log" | tr '\n' ' ')"; fi
run cf-status sh -c "cat /processes/$(machine_pid cf)/status"
check cf-still-confined '^confined: yes$' "$out/cf-status.out"
confined_round "$out/cf.r.log" 2
down cf

# 2. A paused container checkpointed with --leave-running stays paused.
probe_bundle pz 'run /state' || fail pz-bundle "no bundle"
launch pz
waits pz-ready 60 grep '^probe: ready: ' "$out/pz.log"
run pz-pause hull pause pz
exits pz-pause 0
hull_dump pz --leave-running --tcp-established --file-locks
exits pz-checkpoint 0
run pz-state hull state pz
check pz-still-paused '"status": "paused"' "$out/pz-state.out"
run pz-resume hull resume pz
exits pz-resume 0
hull_round pz "$out/pz.log" 1 "credentials serve outside"
down pz

# 3. Refusals: the container is there afterwards, or is not made.
# A lock needs --file-locks.
probe_bundle lk 'hold lock /state' || fail lk-bundle "no bundle"
launch lk
waits lk-ready 30 grep -x 'hold: lock ready' "$out/lk.log"
hull_dump lk --tcp-established
refused lk-lock "it holds a lock: checkpoint with --file-locks"
if running lk; then pass lk-continues "state says running"; else fail lk-continues "the container ended"; fi
down lk
# A TCP connection needs --tcp-established.
probe_bundle tc 'hold tcp /state' || fail tc-bundle "no bundle"
launch tc
waits tc-ready 30 grep -x 'hold: tcp ready' "$out/tc.log"
hull_dump tc --file-locks
refused tc-tcp "an established TCP connection: checkpoint with --tcp-established"
if running tc; then pass tc-continues "state says running"; else fail tc-continues "the container ended"; fi
# The image of a container that holds a connection is refused at the restore
# that lacks the option.
hull_dump tc --file-locks --tcp-established
exits tc-checkpoint-with 0
hull_restore tc --file-locks
refused tc-restore-lacks "the image holds an established TCP connection: restore with --tcp-established"
gone tc
down tc
# A ping socket is refused with its kind named.
probe_bundle pg 'hold ping /state' || fail pg-bundle "no bundle"
launch pg
sleep 3
if grep -q -x 'hold: ping ready' "$out/pg.log"; then
	hull_dump pg --file-locks --tcp-established
	check pg-refused ': a ping socket, which no checkpoint carries' "$out/pg-checkpoint.out"
	if [ "$code" != 0 ]; then pass pg-failed "exit $code"; else fail pg-failed "the checkpoint went through"; fi
else
	pass pg-no-socket "the probe has no ping socket here: $(tail -n 1 "$out/pg.log")"
fi
down pg
# A file that a program maps, and that another took the place of, is not
# what a restore would find at its path: refused.
probe_bundle rp 'hold replaced /state' || fail rp-bundle "no bundle"
launch rp
waits rp-ready 30 grep -x 'hold: replaced ready' "$out/rp.log"
hull_dump rp
refused rp-replaced "a file that was removed, which no restore finds"
if running rp; then pass rp-continues "state says running"; else fail rp-continues "the container ended"; fi
down rp
# A process that hull exec started is the keeper's child: refused.
probe_bundle ex 'run /state' || fail ex-bundle "no bundle"
launch ex
waits ex-ready 60 grep '^probe: ready: ' "$out/ex.log"
timeout -k 2 30 hull exec --detach ex sleep 100 > /dev/null 2>&1 < /dev/null
hull_dump ex --tcp-established --file-locks
refused ex-exec "was started by"
if running ex; then pass ex-continues "state says running"; else fail ex-continues "the container ended"; fi
down ex
# An image that the restore reads as it must: restored without the options a
# lock names, of a newer format, with a record cut short, and with a bundle
# whose filter is not the image's.
probe_bundle bad 'run /state' || fail bad-bundle "no bundle"
launch bad
waits bad-ready 60 grep '^probe: ready: ' "$out/bad.log"
hull_dump bad --tcp-established --file-locks
exits bad-checkpoint 0
hull_restore bad --tcp-established
refused bad-lacks-locks "the image holds a lock: restore with --file-locks"
gone bad
sed 's/"format": *1/"format": 2/' "$HOME/image-bad/hull.json" > "$HOME/image-bad/hull.edited"
cp "$HOME/image-bad/hull.json" "$HOME/image-bad/hull.original"
mv "$HOME/image-bad/hull.edited" "$HOME/image-bad/hull.json"
hull_restore bad --tcp-established --file-locks
refused bad-newer "which a newer Hull writes"
gone bad
mv "$HOME/image-bad/hull.original" "$HOME/image-bad/hull.json"
cp "$HOME/image-bad/process-1.rec" "$HOME/image-bad/process-1.whole"
head -c 20 "$HOME/image-bad/process-1.whole" > "$HOME/image-bad/process-1.rec"
hull_restore bad --tcp-established --file-locks
if [ "$code" != 0 ]; then pass bad-truncated-refused "exit $code"; else fail bad-truncated-refused "the restore went through"; fi
check bad-truncated-names-record 'process-1.rec' "$HOME/work-bad/restore.log"
gone bad
mv "$HOME/image-bad/process-1.whole" "$HOME/image-bad/process-1.rec"
# The same image, with a bundle whose seccomp filter is another: the kernel
# says the first filter of a chain is not the spec's, and no container is made.
mkdir -p "$bundles/other"
cp "$bundles/bad/config.json" "$bundles/other/config.json"
sed -i 's|"defaultAction": "[A-Z_]*"|"defaultAction": "SCMP_ACT_ERRNO"|' "$bundles/other/config.json"
if cmp -s "$bundles/bad/config.json" "$bundles/other/config.json"; then
	pass bad-seccomp-skipped "the bundle has no filter to change"
else
	run_name=bad-other
	timeout -k 2 120 hull restore --detach --image-path "$HOME/image-bad" --work-path "$HOME/work-bad" --bundle "$bundles/other" --tcp-established --file-locks bad > "$out/bad-other.out" 2>&1 < /dev/null
	code=$?
	if [ "$code" = 0 ]; then fail bad-seccomp-refused "the restore went through"; else check bad-seccomp-refused '\.rec: restoring (it|the thread): invalid_argument' "$out/bad-other.out"; fi
	gone bad
fi
# And the image itself is whole: the same bundle restores it.
hull_restore bad --tcp-established --file-locks
exits bad-restores 0
hull_round bad "$out/bad.r.log" 1 "credentials serve outside"
down bad

# 4. Podman.
seconds=300
run load-busybox podman load -i "$disk/busybox.tar"
check load-busybox "^Loaded image: $busybox\$" "$out/load-busybox.out"
gateway=10.88.0.1
card=10.0.2.15
for name in ck1 ck2 ck3 ck4; do
	rm -rf "$HOME/pstate-$name"
	mkdir -p "$HOME/pstate-$name"
done
# A published port's stream to a native client and a connection to the
# machine both go through the machine's own stacks, which a quiet network
# space does not cover (ADR 0958): the checkpoint is refused, naming them,
# and the container runs on.
( sleep 200 ) | timeout -k 2 220 nc -nvl "$card" 7010 > "$out/outside.out" 2> "$out/outside.err" &
outside=$!
run ck1-run podman run -d --name ck1 -p 8081:8081 -v "$HOME/pstate-ck1:/state" -v "$disk:/probe:ro" $busybox /probe/checkpoint-probe run /state --serve 8081 --outside $gateway 7010
exits ck1-run 0
waits_on ck1 ck1-ready 90 sh -c "timeout -k 2 60 podman logs ck1 2>&1 | grep -q '^probe: ready: '"
( sleep 150 ) | timeout -k 2 170 nc 127.0.0.1 8081 > "$out/stream.out" 2> "$out/stream.err" &
client=$!
sleep 3
podman_round ck1 1 "credentials"
atleast ck1-stream-before 3 "$(wc -l < "$out/stream.out")"
atleast ck1-outside-before 3 "$(wc -l < "$out/outside.out")"
run ck1-checkpoint podman container checkpoint --tcp-established --file-locks ck1
refused ck1-machine-stacks "a TCP connection through the machine's own stacks"
run ck1-up podman inspect --format '{{.State.Running}}' ck1
check ck1-runs-on '^true$' "$out/ck1-up.out"
kill $client $outside 2> /dev/null
run ck1-rm podman rm -f ck1
exits ck1-rm 0
# A checkpoint stops a container whose connections are its own, and a
# restore 10 s later brings it back with its clocks' gap.
run ck4-run podman run -d --name ck4 -v "$HOME/pstate-ck4:/state" -v "$disk:/probe:ro" $busybox /probe/checkpoint-probe run /state
exits ck4-run 0
waits_on ck4 ck4-ready 90 sh -c "timeout -k 2 60 podman logs ck4 2>&1 | grep -q '^probe: ready: '"
sleep 3
podman_round ck4 1 "credentials serve outside"
run ck4-checkpoint podman container checkpoint --tcp-established --file-locks --print-stats ck4
exits ck4-checkpoint 0
check ck4-pages-written '"pages_written": *[0-9]+' "$out/ck4-checkpoint.out"
run ck4-state podman ps -a --format '{{.Names}} {{.Status}}'
check ck4-stopped '^ck4 .*(Exited|Stopped|Checkpointed)' "$out/ck4-state.out"
sleep 10
run ck4-restore podman container restore --tcp-established --file-locks --print-stats ck4
exits ck4-restore 0
check ck4-pages-restored '"pages_restored": *[0-9]+' "$out/ck4-restore.out"
podman_round ck4 2 "credentials serve outside"
check ck4-clock-gap 'largest gap: monotonic [0-9]+ ms, boottime [0-9]+ ms, real [0-9]{5,} ms' "$out/ck4-round-2.txt"
run ck4-rm podman rm -f ck4
exits ck4-rm 0

# --leave-running keeps the container going and its probe well; --export then
# --import twice from one export makes two containers with the same state.
# Podman refuses --tcp-established with --name, as a container restored under
# a new name gets a new address, so this probe holds no TCP connection
# (--no-tcp); the containers hl and ck4 carry one.
run ck2-run podman run -d --name ck2 -v "$HOME/pstate-ck2:/state" -v "$disk:/probe:ro" $busybox /probe/checkpoint-probe run /state --no-tcp
exits ck2-run 0
waits_on ck2 ck2-ready 90 sh -c "timeout -k 2 60 podman logs ck2 2>&1 | grep -q '^probe: ready: '"
sleep 3
podman_round ck2 1 "credentials serve outside tcp"
run ck2-leave podman container checkpoint --leave-running --tcp-established --file-locks ck2
exits ck2-leave 0
run ck2-up podman inspect --format '{{.State.Running}}' ck2
check ck2-still-runs '^true$' "$out/ck2-up.out"
podman_round ck2 2 "credentials serve outside tcp"
rm -f "$HOME/ck2.tar"
run ck2-export podman container checkpoint --export "$HOME/ck2.tar" --tcp-established --file-locks ck2
exits ck2-export 0
if [ -s "$HOME/ck2.tar" ]; then pass ck2-export-file "$(ls -l "$HOME/ck2.tar" | tr -s ' ' | cut -d' ' -f5) bytes"; else fail ck2-export-file "no export"; fi
run ck2-rm podman rm -f ck2
exits ck2-rm 0
run ck2-import-first podman container restore --import "$HOME/ck2.tar" --name ck2b --ignore-static-ip --file-locks
exits ck2-import-first 0
run ck2b-up podman inspect --format '{{.State.Running}}' ck2b
check ck2b-runs '^true$' "$out/ck2b-up.out"
# The import's files have the owners the image gives them, as a new
# container's do: storage takes no ID maps from the exported specification,
# which holds the person's.
run ck2b-owners podman exec ck2b stat -c %u:%g /etc/passwd
check ck2b-image-owners '^0:0$' "$out/ck2b-owners.out"
run ck2b-rm podman rm -f ck2b
exits ck2b-rm 0
run ck2-import-second podman container restore --import "$HOME/ck2.tar" --name ck2c --ignore-static-ip --file-locks
exits ck2-import-second 0
podman_round ck2c 1 "credentials serve outside tcp"
run ck2c-rm podman rm -f ck2c
exits ck2c-rm 0

# Pre-dump: 64 MiB written, the second dump writes the pages dirtied since.
# Each is exported, and the import takes both (--import-previous), as an
# export of a checkpoint taken --with-previous holds no parent of its own.
# Its volume goes with it, and each file and the volume's folder have the
# owner and mode they had, the bits that a umask takes from a new file too.
run ck3-run podman run -d --name ck3 -v ck3-files:/files -v "$disk:/probe:ro" $busybox /probe/checkpoint-probe write 64
exits ck3-run 0
waits_on ck3 ck3-ready 90 sh -c "timeout -k 2 60 podman logs ck3 2>&1 | grep -q '^writer: ready 64 MiB'"
run ck3-files podman exec ck3 sh -c 'cd /files && echo kept > open && echo kept > own && chown 1000:1000 open own && chmod 666 open && chmod 4710 own && chmod 1777 .'
exits ck3-files 0
rm -f "$HOME/ck3-pre.tar"
run ck3-pre podman container checkpoint --pre-checkpoint --export "$HOME/ck3-pre.tar" --print-stats ck3
exits ck3-pre 0
first=$(sed -n 's/.*"pages_written": *\([0-9]*\).*/\1/p' "$out/ck3-pre.out" | head -n 1)
atleast ck3-pre-pages 8192 "${first:-0}"
sleep 2
rm -f "$HOME/ck3.tar"
run ck3-final podman container checkpoint --with-previous --export "$HOME/ck3.tar" --print-stats ck3
exits ck3-final 0
second=$(sed -n 's/.*"pages_written": *\([0-9]*\).*/\1/p' "$out/ck3-final.out" | head -n 1)
atmost ck3-final-pages "$(( ${first:-0} - 1 ))" "${second:-99999999}"
run ck3-rm podman rm -f ck3
exits ck3-rm 0
run ck3-files-rm podman volume rm ck3-files
exits ck3-files-rm 0
run ck3-import podman container restore --import-previous "$HOME/ck3-pre.tar" --import "$HOME/ck3.tar" --name ck3b --ignore-static-ip
exits ck3-import 0
sleep 2
run ck3b-up podman inspect --format '{{.State.Running}}' ck3b
check ck3b-runs '^true$' "$out/ck3b-up.out"
plog ck3b
check ck3b-writer 'writer: ready 64 MiB' "$out/ck3b.plog"
lacks ck3b-moved-memory 'writer: moved memory is not whole' "$out/ck3b.plog"
run ck3b-files podman exec ck3b stat -c '%n %a %u:%g' /files /files/open /files/own
check ck3b-files-folder '^/files 1777 0:0$' "$out/ck3b-files.out"
check ck3b-files-open '^/files/open 666 1000:1000$' "$out/ck3b-files.out"
check ck3b-files-own '^/files/own 4710 1000:1000$' "$out/ck3b-files.out"
run ck3b-writes podman exec --user 1001:1001 ck3b sh -c 'cd /files && echo more >> open && echo new > new && cat open new'
exits ck3b-writes 0
run ck3b-rm podman rm -f ck3b
exits ck3b-rm 0
run ck3b-files-rm podman volume rm ck3-files
exits ck3b-files-rm 0

# A container with a terminal is restored and entered. Its shell leads the
# session of its terminal (group, session, terminal and foreground group in
# /proc/1/stat), and has the new terminal after the restore.
run sh-run podman run -dit --name sh1 $busybox sh
exits sh-run 0
run sh-leads podman exec sh1 cut -d ' ' -f 5-8 /proc/1/stat
check sh-leads-its-terminal '^1 1 [1-9][0-9]* 1$' "$out/sh-leads.out"
run sh-mark podman exec sh1 sh -c 'echo marked > /tmp/mark'
exits sh-mark 0
run sh-checkpoint podman container checkpoint sh1
exits sh-checkpoint 0
run sh-restore podman container restore sh1
exits sh-restore 0
run sh-exec podman exec sh1 cat /tmp/mark
check sh-state-kept '^marked$' "$out/sh-exec.out"
run sh-again podman exec sh1 cut -d ' ' -f 5-8 /proc/1/stat
check sh-leads-the-new-terminal '^1 1 [1-9][0-9]* 1$' "$out/sh-again.out"
run sh-rm podman rm -f sh1
exits sh-rm 0

# The limit refused the container memory, which it lived with: the end a
# checkpoint gives it is none for want of memory.
run full-run podman run -d --name full1 --memory 64m $busybox sh -c 'head -c 100000000 /dev/zero | sort > /dev/null; echo refused; exec sleep 600'
exits full-run 0
waits_on full1 full-refused 90 sh -c "timeout -k 2 60 podman logs full1 2>&1 | grep -q '^refused'"
run full-checkpoint podman container checkpoint full1
exits full-checkpoint 0
run full-state podman inspect --format '{{.State.OOMKilled}}' full1
check full-not-oom '^false$' "$out/full-state.out"
run full-rm podman rm -f full1
exits full-rm 0

# A restore that fails once the runtime has made the container, here because
# another container holds its static IP, leaves no frozen container, nothing
# in Hull's list, and a container that restores when the IP is free.
run ip-run podman run -d --name ipk --ip 10.88.0.51 $busybox sleep 600
exits ip-run 0
run ip-checkpoint podman container checkpoint ipk
exits ip-checkpoint 0
run ip-hold podman run -d --name iph --ip 10.88.0.51 $busybox sleep 600
exits ip-hold 0
run ip-restore podman container restore ipk
if [ "$code" != 0 ]; then pass ip-restore-refused "exit $code: $(tail -n 2 "$out/ip-restore.out" | tr '\n' ' ')"; else fail ip-restore-refused "the restore went through with the IP held"; fi
run ip-state podman ps -a --format '{{.Names}} {{.Status}}'
check ip-left-stopped '^ipk .*(Exited|Stopped|Checkpointed)' "$out/ip-state.out"
lacks ip-not-paused '^ipk .*[Pp]aused' "$out/ip-state.out"
ipk_id=$(timeout -k 2 30 podman inspect --format '{{.ID}}' ipk)
run ip-hull-list hull list
lacks ip-nothing-in-hull "${ipk_id:-no-id}" "$out/ip-hull-list.out"
run ip-free podman rm -f iph
exits ip-free 0
run ip-again podman container restore ipk
exits ip-again 0
run ipk-up podman inspect --format '{{.State.Running}}' ipk
check ipk-runs '^true$' "$out/ipk-up.out"
run ipk-rm podman rm -f ipk
exits ipk-rm 0
"#;

/// Writes the case's script and the probe into `staged`, the folder of the
/// disk of archives.
pub(super) fn stage(ctx: &Ctx, staged: &Path) -> Result<(), String> {
    let script = super::containers_podman::script(
        "containers-checkpoint",
        &format!("{HULL_HELPERS}{SCRIPT}"),
    )?;
    let file = staged.join("run-checkpoint.sh");
    std::fs::write(&file, script).map_err(|err| format!("writing {}: {err}", file.display()))?;
    super::containers_runtime::build_static_c(
        ctx,
        "checkpoint-probe",
        PROBE_C,
        &staged.join("checkpoint-probe"),
    )
}

fn containers_checkpoint(vm: &mut Vm, case: &Case) -> Result<(), String> {
    ready(vm, case)?;
    install(vm, PODMAN_FILE, false)?;
    first_run(vm, "podman --version", "podman version 6.2.1")?;
    run_script(vm, "run-checkpoint.sh", "containers-checkpoint", RUN_SECONDS)?;
    power_off(vm)
}

#[cfg(test)]
mod tests {
    use super::super::containers_podman::unbounded_calls;
    use super::*;

    fn body() -> String {
        format!("{HULL_HELPERS}{SCRIPT}")
    }

    /// The names of the probe's items, in the order of its table.
    fn probe_items() -> Vec<String> {
        let table = PROBE_C.split("ITEMS[] = {").nth(1).expect("the table of items");
        let table = table.split("\n};").next().expect("the end of the table");
        table
            .lines()
            .filter_map(|line| line.trim().strip_prefix("{\""))
            .filter_map(|line| line.split('"').next())
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn every_call_of_hull_and_podman_is_bounded_by_timeout() {
        assert_eq!(unbounded_calls(&body()), Vec::<String>::new());
    }

    #[test]
    fn every_loop_counts_to_a_bound_and_every_wait_names_its_seconds() {
        for line in body().lines().filter(|line| line.trim_start().starts_with("while ")) {
            assert!(line.contains("-lt ") || line == "while :; do", "{line}");
        }
        for wait in body().lines().filter(|line| line.starts_with("waits")) {
            let seconds: u64 = wait.split(' ').find_map(|word| word.parse().ok()).unwrap();
            assert!((1..=60).contains(&seconds) || wait.starts_with("waits_on"), "{wait}");
        }
        for wait in SCRIPT.lines().filter(|line| line.starts_with("waits_on")) {
            let seconds: u64 = wait.split(' ').filter_map(|word| word.parse().ok()).next().unwrap();
            assert!((1..=120).contains(&seconds), "{wait}");
        }
        const { assert!(RUN_SECONDS < 3600) };
    }

    #[test]
    fn the_scripts_items_are_the_probes_in_its_order() {
        let items = probe_items();
        assert_eq!(items.len(), 36);
        let listed = SCRIPT
            .lines()
            .find_map(|line| line.strip_prefix("all=\""))
            .and_then(|line| line.strip_suffix('"'))
            .expect("the list of items");
        assert_eq!(listed.split(' ').collect::<Vec<_>>(), items);
        assert!(PROBE_C.contains("\"probe: ready: %d of %zu items made, process %d\""));
        assert!(PROBE_C.contains("probe: round"));
        assert!(PROBE_C.contains("probe: finished: %d failed"));
        for name in ["threads-exit", "zombie-exit", "sysv-undo"] {
            assert!(PROBE_C.contains(&format!("{name}:")), "{name}");
        }
        assert!(PROBE_C.contains("largest gap: monotonic"));
        for line in ["hold: %s ready", "writer: ready %s MiB"] {
            assert!(PROBE_C.contains(line), "{line}");
        }
    }

    #[test]
    fn the_logs_words_are_hulls() {
        let save = include_str!("../../../../../userspace/programs/systools/src/hull/checkpoint/save.rs");
        for words in ["frozen in {} us", "settled in {} us", "wrote {} processes, {} pages", "stopped the container", "done in {} us"] {
            assert!(save.contains(words), "{words}");
        }
        let restore = include_str!("../../../../../userspace/programs/systools/src/hull/checkpoint/restore.rs");
        for words in ["made {} processes", "restored in {} us", "the container was away {away} s; its clocks go on"] {
            assert!(restore.contains(words), "{words}");
        }
        for (text, wanted) in [
            ("dump.log", "frozen in"),
            ("restore.log", "restored in"),
            ("stats-dump", "stats-dump"),
            ("stats-restore", "stats-restore"),
        ] {
            assert!(SCRIPT.contains(text) && SCRIPT.contains(wanted), "{text}");
        }
    }

    /// The part of a line of Hull's log that the script's `stamp` matches:
    /// two digits or more, a point, six digits, a parenthesis and a space,
    /// in parentheses.
    fn stamped(line: &str) -> Option<&str> {
        let rest = line.strip_prefix('(')?;
        let (seconds, rest) = rest.split_once('.')?;
        let (micros, rest) = rest.split_once(") ")?;
        let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
        (seconds.len() >= 2 && digits(seconds) && micros.len() == 6 && digits(micros)).then_some(rest)
    }

    #[test]
    fn the_logs_needles_expect_the_stamp_hull_puts_before_each_line() {
        let log = include_str!("../../../../../userspace/programs/systools/src/hull/checkpoint/log.rs");
        assert!(log.contains(r#"format!("({:02}.{:06}) {line}\n","#));
        assert!(SCRIPT.contains(r"stamp='^\([0-9]{2,}\.[0-9]{6}\) '"));
        // The line Log::line writes for the first dump word, formatted as it does.
        let line = format!("({:02}.{:06}) {}", 3, 1234, format_args!("frozen in {} us", 77));
        assert_eq!(stamped(&line), Some("frozen in 77 us"));
        assert_eq!(stamped("frozen in 77 us"), None);
        for needle in SCRIPT.lines().filter(|line| line.starts_with("check hl-dump-") || line.starts_with("check hl-restore-")) {
            assert!(needle.contains("\"${stamp}"), "{needle}");
            assert!(!needle.contains("'^"), "{needle}");
        }
    }

    #[test]
    fn the_statistics_images_are_checked_by_their_magics() {
        let stats = include_str!("../../../../../userspace/programs/systools/src/hull/checkpoint/stats.rs");
        assert!(stats.contains("0x5510_5940") && stats.contains("0x5709_3306"));
        // 0x55105940 then 0x57093306, as little-endian bytes.
        assert!(SCRIPT.contains("40 59 10 55 06 33 09 57"));
        assert!(SCRIPT.contains("stats_image hl-stats-dump") && SCRIPT.contains("stats_image hl-stats-restore"));
    }

    #[test]
    fn the_refusals_are_the_words_of_hull() {
        let hull = [
            include_str!("../../../../../userspace/programs/systools/src/hull/checkpoint/save.rs"),
            include_str!("../../../../../userspace/programs/systools/src/hull/checkpoint/restore.rs"),
            include_str!("../../../../../userspace/programs/systools/src/hull/checkpoint/image.rs"),
            include_str!("../../../../../userspace/programs/systools/src/hull/checkpoint/save/files.rs"),
        ]
        .concat();
        for words in [
            "it holds a lock: checkpoint with --file-locks",
            "an established TCP connection: checkpoint with --tcp-established",
            "the image holds an established TCP connection: restore with",
            "the image holds a lock: restore with --file-locks",
            "which a newer Hull writes",
            "was started by",
            "a file that was removed, which no restore finds",
        ] {
            assert!(hull.contains(words), "{words}");
            let wanted = words.split("--").next().unwrap().trim_end_matches([':', ' ']);
            assert!(SCRIPT.contains(wanted), "{wanted}");
        }
    }

    #[test]
    fn the_guard_and_the_probe_are_the_programs_the_script_runs() {
        let guard = include_str!("../../../../../userspace/posix/checkpoint-guard.c");
        assert!(SCRIPT.contains("/system/tests/posix/checkpoint-guard"));
        assert!(guard.contains("guard: every check passed") && guard.contains("guard: FAIL"));
        let confined = include_str!("../../../../../userspace/posix/checkpoint-confined.c");
        assert!(SCRIPT.contains("/system/tests/posix/checkpoint-confined"));
        assert!(confined.contains("confined: ready\\n") && confined.contains("confined: round %d: %d failed"));
        for check in [
            "restore-own",
            "restore-used",
            "restore-shared",
            "restore-other-user",
            "restore-not-owner",
            "pts-instance-each",
            "pts-instance-all",
            "pts-machine",
            "load-moves",
            "share-moves",
        ] {
            assert!(guard.contains(&format!("\"{check}\"")), "{check}");
        }
        for arguments in ["run /state", "hold lock /state", "hold tcp /state", "hold ping /state", "hold replaced /state", "write 64", "--serve 8081", "--outside $gateway 7010"] {
            assert!(SCRIPT.contains(arguments), "{arguments}");
        }
    }

    #[test]
    fn a_restore_under_a_new_name_never_asks_for_established_connections() {
        // Podman's own rule (cmd/podman/containers/restore.go): a container
        // restored under a new name gets a new address, so its image must
        // hold no established TCP connection, and the probe that makes it
        // runs with --no-tcp.
        let lab = include_str!("../../../../../lab/tests/containers/checkpoint.sh");
        for script in [SCRIPT, lab] {
            let renamed: Vec<&str> =
                script.lines().filter(|line| line.contains("container restore") && line.contains(" --name ")).collect();
            assert!(!renamed.is_empty());
            for line in renamed {
                assert!(!line.contains("--tcp-established"), "{line}");
            }
        }
        assert!(SCRIPT.contains("/probe/checkpoint-probe run /state --no-tcp"));
        assert!(lab.contains("start ck-source --no-tcp"));
        assert!(PROBE_C.contains("\"--no-tcp\""));
    }

    #[test]
    fn podmans_options_are_the_ones_the_patch_reads() {
        for option in ["--tcp-established", "--file-locks", "--leave-running", "--export", "--import", "--pre-checkpoint", "--with-previous", "--print-stats", "--ignore-static-ip"] {
            assert!(SCRIPT.contains(option), "{option}");
        }
    }

    #[test]
    fn the_case_is_staged_with_the_other_podman_cases() {
        let podman = include_str!("containers-podman.rs");
        assert!(podman.contains("super::containers_checkpoint::stage(ctx, root)?;"));
    }
}
