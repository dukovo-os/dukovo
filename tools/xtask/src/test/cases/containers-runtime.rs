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
//! Each wait is bounded by 30 seconds. The script says a line for each
//! step that failed and then that every step passed or how many did not;
//! every step's line is in /tmp/containers-runtime.txt, and what each
//! container wrote is in /tmp/containers-runtime.

use super::super::container_fixtures;
use super::super::*;

/// The disk's label, and where Spark mounts it: the second virtio disk,
/// after the root.
const LABEL: &str = "IMAGES";
const VOLUME: &str = "/volumes/vdb";

/// The script the test runs, and the programs its containers run.
pub(super) const SCRIPT_FILE: &str = "run-runtime.sh";
const PROBE_FILE: &str = "probe.sh";
const HOG_FILE: &str = "hog.sh";
const ALPINE_FILE: &str = "alpine.sh";
const TOP_FILE: &str = "top.sh";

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
	echo "containers-runtime: $1 FAILED: $2" | tee -a "$summary" | cut -c 1-78
}
# check STEP PATTERN FILE: a line of FILE matches PATTERN.
check() {
	if grep -q -E -e "$2" "$3"; then pass "$1"; else fail "$1" "no line /$2/ in $3"; fi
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
check chown '^chown: ok$' "$out/alpine.log"
check nested-stat '^nested: 0:0$' "$out/alpine.log"
check nested-chown '^nested: chown ok$' "$out/alpine.log"
check nested-unmapped '^nested: unmapped Invalid argument$' "$out/alpine.log"
check nested-other '^nested: other 65534:65534$' "$out/alpine.log"
check nested-chmod '^nested: chmod Operation not permitted$' "$out/alpine.log"
outside=$(stat -c %u "$HOME/alpine-work/owned" 2>/dev/null)
if [ "$outside" = "$own" ]; then pass owner-outside; else fail owner-outside "owned by '$outside', not $own"; fi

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
    about: "Hull, Dukovo's container runtime (ADR 0635), runs OCI containers as alice: hull image unpack makes busybox's and alpine's layers snapshots in her Btrfs home; hull spec --rootless, edited with sed, gives the host name box, 64 MiB, 32 threads and a seccomp filter; create, state, list, start, kill TERM and delete; inside, id, the host name, /proc/self/status, ps, memory.max, mount, System V and the filter say what the container is; a memory hog fails its allocation and memory.events counts it; alpine's apk runs without a network, an owner set inside is alice's outside, and a user namespace its root makes sees the files by its own ids (ADR 0639); from a writable snapshot, alpine makes a file and a folder at the top of its root and a file in /dev, and the file is there when it runs again (ADR 0640)",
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
    for (name, fixture) in container_fixtures::fixtures()? {
        container_fixtures::write_layout(ctx, &name, &fixture, &staged.join(&name))
            .map_err(|err| err.to_string())?;
    }
    let files = [
        (SCRIPT_FILE, SCRIPT),
        (PROBE_FILE, PROBE),
        (HOG_FILE, HOG),
        (ALPINE_FILE, ALPINE),
        (TOP_FILE, TOP),
        (super::containers_monitor::SCRIPT_FILE, super::containers_monitor::SCRIPT),
        (super::containers_monitor::TALK_FILE, super::containers_monitor::TALK),
    ];
    for (name, text) in files {
        let file = staged.join(name);
        std::fs::write(&file, text).map_err(|err| format!("writing {}: {err}", file.display()))?;
    }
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
    fn each_wait_is_bounded_by_30_seconds() {
        assert_eq!(SCRIPT.matches("while [ $i -lt 30 ]").count(), 2);
        assert!(SCRIPT.contains("sleep 1"));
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
