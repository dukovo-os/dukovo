// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The container rows of `ob bench`, `ct_start`, `ct_exec`, `ct_tcp_segment`,
//! `ct_tcp_carried`, `ct_podman_run` and `ct_nginx` (Phase 18, ADRs 0635,
//! 0638 and 0641): what they cost on the runner's own Linux, measured here,
//! and what the files are that Dukovo's side is measured with.
//!
//! The Linux side is what runc, or crun when the runner has no runc, costs
//! for the same bundle that Hull runs on Dukovo, what a TCP exchange costs
//! between network namespaces on the runner, and what Podman with crun
//! costs. The virtual machine's initramfs has no container runtime, so
//! these are the runner's numbers, in the report's "Linux (host)" column,
//! and the rows compare with them.
//!
//! Dukovo's side is measured by `userspace/posix/bench.c` with `--containers`,
//! which `tools/xtask/src/test/container_bench.rs` boots Dukovo for, as
//! alice with Podman installed. This module writes what the disk of that
//! boot holds that is the same as here: the bundles' `config.json` files
//! ([`radix_configs`]), nginx's settings ([`NGINX_CONF`]), `pingpong`
//! ([`build_pingpong`]) and the names of the images ([`images_file`]). Each
//! row does the same thing on both sides, the same number of times, from the
//! same images:
//!
//! | Row | On the runner's Linux | On Dukovo |
//! | --- | --- | --- |
//! | `ct_start` | `runc run` | `hull run` |
//! | `ct_exec` | `runc exec` of `true`, in a container that runs | `hull exec` |
//! | `ct_tcp_segment` | `pingpong` in two network namespaces joined by a veth pair | `pingpong` in two containers on one segment of Hull's network |
//! | `ct_tcp_carried` | `pingpong` in a network namespace to a server in another that stands for the machine, through pasta if the runner has it | `pingpong` in a container to a server of the bench program, at the segment's gateway |
//! | `ct_podman_run` | `podman run --rm busybox true` with crun | the same with Hull |
//! | `ct_nginx` | `serverbench --http` against nginx in Podman's container | the same |
//!
//! A Dukovo side that fails says why on the serial log and gives no number
//! for the row, and the report then shows the Linux side alone, as it does
//! for a runner that cannot run containers. Dukovo's bundles unpack
//! busybox's image with `hull image unpack` from an OCI layout, where the
//! runner's untar its layer, and their `config.json` files are Hull's own
//! kind (a root mapped to alice, `/proc` and `/dev`) rather than runc's
//! default, which the runner's runtime writes for its version.
//!
//! The bundle is busybox's image, the fixture of
//! `tools/xtask/src/test/containers-fixtures.toml` unpacked into a folder
//! with a `config.json` that runs `busybox true`, so that what is measured
//! is the runtime's own work: a namespace set, a root and the process's
//! start and end. `ct_start` is `run` from its start to the container's
//! exit, `ct_exec` is `exec` of `true` in a container that is running.
//! Each is the average of [`ROUNDS`] runs.
//!
//! The two TCP rows time one request and its response of
//! [`EXCHANGE_BYTES`] bytes each, on one established connection, averaged
//! over [`EXCHANGES`] exchanges, which `pingpong` (a small C program the
//! runner builds) makes. `ct_tcp_segment` is between two network
//! namespaces joined by a veth pair, as two containers are on a segment;
//! `ct_tcp_carried` is from a network namespace to a server on the
//! runner's own network, as a container reaches the machine: through
//! pasta, which rootless Podman uses, if the runner has it, and else
//! through a veth pair between a namespace and the one the server is in
//! (which the runner's own network cannot be without root, so the
//! server's namespace stands for it; no address is translated for a
//! server on the machine itself). The namespaces are made in a user
//! namespace of their own, so a runner needs no root, and nothing of the
//! runner's own network is changed.
//!
//! A runner that cannot run a container, because it has no runtime or no
//! user namespaces, gives no numbers and says why: the rows then show only
//! Dukovo's. The same goes for the TCP rows on a runner that cannot make
//! network namespaces and a veth pair without root.
//!
//! The two Podman rows run the command a person types, with crun as
//! Podman's runtime and its own folders for the images and state, from
//! the same OCI archives the boot tests load (`containers-fixtures.toml`).
//! `ct_podman_run` is `podman run --rm busybox true` from the command to
//! its exit, averaged over [`ROUNDS`] runs after one that is not counted.
//! `ct_nginx` is the nanoseconds of one request, the reciprocal of the
//! requests a second, that `serverbench --http` (the HTTP driver of the
//! server rows, `userspace/posix/serverbench.c`) measures against nginx's
//! image in a container, through a published port at 127.0.0.1. A runner
//! without Podman and crun, or one that cannot run a rootless container,
//! gives no number for them and says why.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use crate::bench::Measurement;
use crate::process::{self, step};
use crate::test::container_fixtures::Fixture;
use crate::{Context as _, Ctx, Error, Result};

/// The names of the rows, which `ob bench` reports and the Radix side
/// measures by the same names.
pub const START_ROW: &str = "ct_start";
pub const EXEC_ROW: &str = "ct_exec";
pub const TCP_SEGMENT_ROW: &str = "ct_tcp_segment";
pub const TCP_CARRIED_ROW: &str = "ct_tcp_carried";
pub const PODMAN_RUN_ROW: &str = "ct_podman_run";
pub const NGINX_ROW: &str = "ct_nginx";
pub const FREEZE_ROW: &str = "ct_freeze";
/// The time to checkpoint a container that holds [`HOLD_MIB`] MiB of written
/// memory and keeps running, and to restore one, both through Podman.
pub const CHECKPOINT_ROW: &str = "ct_checkpoint";
pub const RESTORE_ROW: &str = "ct_restore";
/// The MiB the container of the checkpoint rows writes (`pingpong hold`),
/// and how many times each row is timed: the memory is the work, so a few
/// rounds are enough.
pub(crate) const HOLD_MIB: u64 = 64;
pub(crate) const CHECKPOINT_ROUNDS: u64 = 5;
/// The container of the checkpoint rows.
pub(crate) const CHECKPOINT_CONTAINER: &str = "ob-bench-checkpoint";
/// A pipe round trip between CPUs 0 and 1 (`pingpong pipes`) in a container
/// whose domain has a quota of four CPUs, which never throttles it: what a
/// switch between threads of a limited domain costs. The runner's side is
/// the same program with no quota. Design section 10's target is within 5
/// percent of Dukovo's `pipe_roundtrip_cross_cpu`, the same round trip
/// without a domain's quota, which the report shows in its own row.
pub const SWITCH_LIMITED_ROW: &str = "sched_switch_limited";

/// The shell script of the container of `ct_freeze`, which makes 64 busy
/// tasks: busybox's `sh` has no threads, so each is a process, on both sides.
pub(crate) const FREEZE_SCRIPT: &str =
    "i=0; while [ $i -lt 64 ]; do (while :; do :; done) & i=$((i+1)); done; wait";

/// The CPU quota of the container of `sched_switch_limited`, in
/// microseconds per period: four CPUs.
pub(crate) const SWITCH_QUOTA: u64 = 400_000;
pub(crate) const SWITCH_PERIOD: u64 = 100_000;

/// How many round trips `sched_switch_limited` makes.
pub(crate) const SWITCH_ROUNDS: u64 = 20_000;

/// How many request and response pairs the TCP rows send on a connection,
/// and the size of each: an exchange takes tens of microseconds.
pub(crate) const EXCHANGES: u64 = 20_000;
pub(crate) const EXCHANGE_BYTES: u64 = 64;

/// The port of the TCP server, and how long, in seconds, a TCP row may
/// take before it is given up as stuck.
pub(crate) const TCP_PORT: &str = "7000";
const TCP_SECONDS: &str = "120";

/// How many times each row's operation runs: a container takes tens of
/// milliseconds, so this is seconds.
pub(crate) const ROUNDS: u64 = 20;

/// The program the containers run: busybox's own `true` and `sleep`, by the
/// path of the image, which names its applets by the program's own name.
pub(crate) const BUSYBOX: &str = "/bin/busybox";

/// The container runtimes, in the order `ob bench` prefers them.
const RUNTIMES: [&str; 2] = ["runc", "crun"];

/// The program of `ct_podman_run`, from busybox's image.
const PODMAN_PROGRAM: &str = "true";

/// The name of the container of `ct_nginx`, and the port of the machine it
/// is published at: not serverbench's own nginx port, 18080.
const NGINX_CONTAINER: &str = "ob-bench-nginx";
pub(crate) const NGINX_PORT: &str = "18090";

/// The page `ct_nginx` asks for: the one the image's nginx serves.
pub(crate) const NGINX_PAGE: &str = "index.html";

/// How long nginx's container may take to say it started, in seconds.
const NGINX_START_SECONDS: u64 = 60;

/// The settings of nginx in the container, in the place of the image's
/// default server, which has the same page. The image closes a connection
/// after 1000 requests, which serverbench's driver takes for a failure, and
/// logs each request to the container's output, which would measure the
/// logger. Both sides give the container this file, Dukovo's from its disk
/// ([`DISK_NGINX_CONF`]).
pub(crate) const NGINX_CONF: &str = "keepalive_requests 1000000;
access_log off;
server {
    listen 80;
    location / {
        root /usr/share/nginx/html;
    }
}
";

/// The container rows' numbers on the runner: the runtime's, the TCP
/// exchanges' and Podman's.
///
/// # Errors
///
/// What [`runtime_numbers`], [`tcp_numbers`] and [`podman_numbers`] say.
pub fn host_numbers(ctx: &Ctx, work: &Path) -> Result<Vec<Measurement>> {
    let mut numbers = runtime_numbers(ctx, work)?;
    numbers.extend(tcp_numbers(ctx, work)?);
    numbers.extend(podman_numbers(ctx, work)?);
    numbers.extend(checkpoint_numbers(ctx, work)?);
    Ok(numbers)
}

/// The names of the files on the disk of Dukovo's side, which `--containers`
/// of `userspace/posix/bench.c` reads, and what is in each: busybox's image
/// as an OCI layout, `pingpong`, the file of the images' full names, nginx's
/// settings, and the bundles' `config.json` files by the bundle's name.
pub(crate) const DISK_LAYOUT: &str = "busybox";
pub(crate) const DISK_PINGPONG: &str = "pingpong";
pub(crate) const DISK_IMAGES: &str = "images";
pub(crate) const DISK_NGINX_CONF: &str = "nginx-conf";
pub(crate) const DISK_CONFIGS: &str = "configs";

/// The network of the TCP rows on Dukovo, which Hull makes with this prefix:
/// the machine's end is the first host, the gateway, and the first
/// container to join gets the next. They are the addresses of the Linux
/// side's veth pair, so that the two sides run the same command lines.
pub(crate) const SEGMENT: &str = "ctbench";
/// bench.c makes the network with its own copy of this prefix, which a test
/// holds to this one.
#[cfg(test)]
const SEGMENT_PREFIX: &str = "10.99.0.0/24";
const SEGMENT_GATEWAY: &str = "10.99.0.1";
const SEGMENT_FIRST: &str = "10.99.0.2";

/// Where a container finds the disk, which holds `pingpong`.
const CONTAINER_DISK: &str = "/bench";

/// The base of the bundles' `config.json` files on Dukovo: busybox's image
/// as the root of a user namespace that maps root to alice, with `/proc`
/// and `/dev`, which Hull's own boot test runs (`containers-runtime`). The
/// root is a read-only layer, so it is not made writable as the Linux
/// side's is. `@ROOTFS@`, `@DIR@`, `"@UID@"` and `"@GID@"` are put in by
/// the program on the machine, which knows where Hull unpacks the layer and
/// who runs it. A bundle on a segment has a network namespace of its own
/// and, for `pingpong`, the disk.
fn radix_spec(segment: bool) -> serde_json::Value {
    let mut namespaces: Vec<&str> = vec!["pid", "ipc", "uts", "mount", "cgroup", "user"];
    let mut mounts = vec![
        serde_json::json!({"destination": "/proc", "type": "proc", "source": "proc"}),
        serde_json::json!({"destination": "/dev", "type": "tmpfs", "source": "tmpfs"}),
    ];
    let mut annotations = serde_json::json!({});
    if segment {
        namespaces.push("network");
        mounts.push(serde_json::json!({
            "destination": CONTAINER_DISK,
            "type": "bind",
            "source": "@DIR@",
            "options": ["rbind", "ro"],
        }));
        annotations = serde_json::json!({ "org.dukovo.hull.network": SEGMENT });
    }
    serde_json::json!({
        "ociVersion": "1.2.0",
        "process": {
            "terminal": false,
            "user": {"uid": 0, "gid": 0},
            "args": ["sh"],
            "env": ["PATH=/usr/sbin:/usr/bin:/sbin:/bin"],
            "cwd": "/",
            "noNewPrivileges": true,
        },
        "root": {"path": "@ROOTFS@", "readonly": true},
        "hostname": "bench",
        "mounts": mounts,
        "annotations": annotations,
        "linux": {
            "namespaces": namespaces.iter().map(|kind| serde_json::json!({"type": kind})).collect::<Vec<_>>(),
            "uidMappings": [{"containerID": 0, "hostID": "@UID@", "size": 1}],
            "gidMappings": [{"containerID": 0, "hostID": "@GID@", "size": 1}],
        },
    })
}

/// The `config.json` of each bundle of Dukovo's side, by the bundle's name:
/// `run` runs busybox's `true` as `ct_start` times it, `exec` runs `sleep
/// 600` for `ct_exec`'s `exec` of `true`, and the three of `pingpong`, which
/// is on the disk: `server` and `client` on one segment for
/// `ct_tcp_segment`, and `carried`, a client that reaches the machine's
/// server at the segment's gateway, for `ct_tcp_carried`.
///
/// # Errors
///
/// If a file cannot be written as JSON, which these values cannot cause.
pub(crate) fn radix_configs() -> Result<Vec<(&'static str, String)>> {
    let busybox = |args: &[&str]| -> Vec<String> {
        std::iter::once(BUSYBOX).chain(args.iter().copied()).map(String::from).collect()
    };
    let pingpong = |args: &[&str]| -> Vec<String> {
        std::iter::once(format!("{CONTAINER_DISK}/{DISK_PINGPONG}"))
            .chain(args.iter().map(|arg| (*arg).to_string()))
            .collect()
    };
    let text = |segment: bool, argv: Vec<String>| -> Result<String> {
        with_argv(&print_config(&radix_spec(segment))?, &argv)
    };
    let exchanges = EXCHANGES.to_string();
    Ok(vec![
        ("run", text(false, busybox(&["true"]))?),
        ("exec", text(false, busybox(&["sleep", "600"]))?),
        ("server", text(true, pingpong(&["server", SEGMENT_FIRST, TCP_PORT]))?),
        ("client", text(true, pingpong(&["client", SEGMENT_FIRST, TCP_PORT, &exchanges]))?),
        ("carried", text(true, pingpong(&["client", SEGMENT_GATEWAY, TCP_PORT, &exchanges]))?),
        ("freeze", text(false, busybox(&["sh", "-c", FREEZE_SCRIPT]))?),
        ("limited", limited_config(&pingpong(&["pipes", &SWITCH_ROUNDS.to_string()]))?),
    ])
}

/// The `config.json` of the container of `sched_switch_limited`: on no
/// segment, with the disk for `pingpong`, and with a CPU quota of
/// [`SWITCH_QUOTA`] in each [`SWITCH_PERIOD`].
fn limited_config(argv: &[String]) -> Result<String> {
    let mut spec = radix_spec(true);
    spec["annotations"] = serde_json::json!({});
    if let Some(namespaces) = spec["linux"]["namespaces"].as_array_mut() {
        namespaces.retain(|namespace| namespace["type"] != "network");
    }
    spec["linux"]["resources"] =
        serde_json::json!({"cpu": {"quota": SWITCH_QUOTA, "period": SWITCH_PERIOD}});
    with_argv(&print_config(&spec)?, argv)
}

/// The disk's file of the images' full names, `busybox NAME` and `nginx
/// NAME` on a line each, which Podman names them by once loaded.
pub(crate) fn images_file(busybox: &str, nginx: &str) -> String {
    format!("busybox {busybox}\nnginx {nginx}\n")
}

/// Measures `ct_start` and `ct_exec` with the first of [`RUNTIMES`] the
/// runner has, on busybox's image unpacked by [`unpack_busybox`].
///
/// # Errors
///
/// If the image cannot be fetched or unpacked. A runner without a runtime,
/// or one whose runtime cannot start the container, gives no numbers and
/// is not an error.
fn runtime_numbers(ctx: &Ctx, work: &Path) -> Result<Vec<Measurement>> {
    let Some(runtime) = RUNTIMES.iter().find_map(process::find_program) else {
        eprintln!("    No runc or crun on this machine, so no container rows on Linux.");
        return Ok(Vec::new());
    };
    step(&format!("Measuring a container's start and exec with {}", runtime.display()));
    let bundle = work.join("container-bundle");
    unpack_busybox(ctx, &crate::test::container_fixtures::busybox_layer(ctx)?, &bundle)?;
    let rootless = !running_as_root()?;
    write_config(&runtime, &bundle, rootless, &["true"])?;
    let started = measure(ROUNDS, |id| {
        let mut run = runtime_command(&runtime, &bundle);
        run.args(["run", "--bundle"]).arg(&bundle).arg(id);
        run
    });
    let Some(started) = started else {
        eprintln!(
            "    {} could not run the container (is this machine allowed user namespaces?), so no \
             container rows on Linux.",
            runtime.display()
        );
        return Ok(Vec::new());
    };
    write_config(&runtime, &bundle, rootless, &["sleep", "600"])?;
    let exec = measure_exec(&runtime, &bundle);
    let mut numbers = vec![Measurement { name: START_ROW.into(), ns: started, iterations: ROUNDS }];
    numbers.extend(exec.map(|ns| Measurement { name: EXEC_ROW.into(), ns, iterations: ROUNDS }));
    write_config(&runtime, &bundle, rootless, &["sh", "-c", FREEZE_SCRIPT])?;
    let freeze = measure_freeze(&runtime, &bundle);
    if freeze.is_none() {
        eprintln!("    No cgroup v2 freezer for this runtime here, so no ct_freeze on Linux.");
    }
    numbers.extend(freeze.map(|ns| Measurement {
        name: FREEZE_ROW.into(),
        ns,
        iterations: ROUNDS,
    }));
    Ok(numbers)
}

/// The program of the TCP rows, in C, built with `SIZE` as
/// [`EXCHANGE_BYTES`]: `pingpong server ADDRESS PORT` takes one connection
/// and answers each request of that many bytes with as many; `pingpong
/// client ADDRESS PORT EXCHANGES` makes that many exchanges on one
/// connection, with no delay, and prints `ns_per_exchange N`. It is static, so that it runs in any namespace
/// whatever the runner has, and Dukovo's Linux personality can run the same
/// program for the Radix side.
const PINGPONG: &str = r#"#define _GNU_SOURCE
#include <arpa/inet.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <sched.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

// Writes MIB MiB of memory, says so, and waits to be killed: the memory a
// checkpoint has to write.
static int hold(long mib) {
	size_t bytes = (size_t)mib << 20;
	char *memory = mmap(NULL, bytes, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
	if (memory == MAP_FAILED) {
		perror("hold");
		return 1;
	}
	for (size_t at = 0; at < bytes; at += 4096) {
		memory[at] = (char)(at / 4096 + 1);
	}
	printf("held %ld MiB\n", mib);
	fflush(stdout);
	for (;;) {
		pause();
	}
}

static void pin(int cpu) {
	cpu_set_t set;
	CPU_ZERO(&set);
	CPU_SET(cpu, &set);
	sched_setaffinity(0, sizeof set, &set);
}

/* A byte through two pipes between two processes on CPUs 0 and 1. Each
 * closes the ends it does not use, so that the child reads the end of `up`
 * once the parent closes its own, and the parent the end of `down` if the
 * child ends first. */
static int pipes(long rounds) {
	int up[2], down[2];
	char byte = 'x';
	if (pipe(up) != 0 || pipe(down) != 0) {
		return 1;
	}
	pid_t child = fork();
	if (child < 0) {
		return 1;
	}
	if (child == 0) {
		close(up[1]);
		close(down[0]);
		pin(1);
		while (read(up[0], &byte, 1) == 1) {
			if (write(down[1], &byte, 1) != 1) {
				break;
			}
		}
		_exit(0);
	}
	close(up[0]);
	close(down[1]);
	pin(0);
	struct timespec began, ended;
	clock_gettime(CLOCK_MONOTONIC, &began);
	for (long i = 0; i < rounds; i++) {
		if (write(up[1], &byte, 1) != 1 || read(down[0], &byte, 1) != 1) {
			return 1;
		}
	}
	clock_gettime(CLOCK_MONOTONIC, &ended);
	close(up[1]);
	waitpid(child, NULL, 0);
	double ns = (double)(ended.tv_sec - began.tv_sec) * 1e9
		  + (double)(ended.tv_nsec - began.tv_nsec);
	printf("ns_per_exchange %.1f\n", ns / (double)rounds);
	return 0;
}

static int exchange(int fd, char *buffer, int writing) {
	size_t done = 0;
	while (done < SIZE) {
		ssize_t n = writing ? write(fd, buffer + done, SIZE - done)
				    : read(fd, buffer + done, SIZE - done);
		if (n <= 0) {
			return -1;
		}
		done += (size_t)n;
	}
	return 0;
}

static int address(struct sockaddr_in *to, const char *host, const char *port) {
	memset(to, 0, sizeof *to);
	to->sin_family = AF_INET;
	to->sin_port = htons((unsigned short)atoi(port));
	return inet_pton(AF_INET, host, &to->sin_addr) == 1 ? 0 : -1;
}

int main(int argc, char **argv) {
	struct sockaddr_in to;
	if (argc == 3 && strcmp(argv[1], "hold") == 0) {
		return hold(atol(argv[2]));
	}
	if (argc == 3 && strcmp(argv[1], "pipes") == 0) {
		return pipes(atol(argv[2]));
	}
	char buffer[SIZE];
	int one = 1;
	if (argc == 4 && strcmp(argv[1], "server") == 0 && address(&to, argv[2], argv[3]) == 0) {
		int listener = socket(AF_INET, SOCK_STREAM, 0);
		setsockopt(listener, SOL_SOCKET, SO_REUSEADDR, &one, sizeof one);
		if (bind(listener, (struct sockaddr *)&to, sizeof to) != 0 || listen(listener, 1) != 0) {
			perror("server");
			return 1;
		}
		int fd = accept(listener, NULL, NULL);
		if (fd < 0) {
			perror("accept");
			return 1;
		}
		setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &one, sizeof one);
		while (exchange(fd, buffer, 0) == 0 && exchange(fd, buffer, 1) == 0) {
		}
		return 0;
	}
	if (argc == 5 && strcmp(argv[1], "client") == 0 && address(&to, argv[2], argv[3]) == 0) {
		long rounds = atol(argv[4]);
		int fd = -1;
		for (int tries = 0; tries < 100; tries++) {
			fd = socket(AF_INET, SOCK_STREAM, 0);
			if (connect(fd, (struct sockaddr *)&to, sizeof to) == 0) {
				break;
			}
			close(fd);
			fd = -1;
			usleep(100000);
		}
		if (fd < 0) {
			fprintf(stderr, "no connection to %s:%s\n", argv[2], argv[3]);
			return 1;
		}
		setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &one, sizeof one);
		memset(buffer, 'x', sizeof buffer);
		struct timespec began, ended;
		clock_gettime(CLOCK_MONOTONIC, &began);
		for (long round = 0; round < rounds; round++) {
			if (exchange(fd, buffer, 1) != 0 || exchange(fd, buffer, 0) != 0) {
				fprintf(stderr, "the exchange %ld failed\n", round);
				return 1;
			}
		}
		clock_gettime(CLOCK_MONOTONIC, &ended);
		double ns = (double)(ended.tv_sec - began.tv_sec) * 1e9
			  + (double)(ended.tv_nsec - began.tv_nsec);
		printf("ns_per_exchange %.1f\n", ns / (double)rounds);
		return 0;
	}
	fprintf(stderr, "usage: pingpong server ADDRESS PORT | client ADDRESS PORT EXCHANGES | pipes ROUNDS | hold MIB\n");
	return 2;
}
"#;

/// The script `sh -c` runs as root of a user and network namespace of its
/// own, with `$1` the program, `$2` the exchanges and `$3` the row: it makes
/// a second network namespace, held by a process, joins the two by a veth
/// pair, and runs the server in one and the client in the other. For
/// `segment` the server is in the second, as one container is to another;
/// for `carried` the server is in the first, which stands for the machine,
/// and the client in the second, which is the container.
const NAMESPACES: &str = r#"set -e
pingpong=$1
exchanges=$2
unshare --net sleep 600 &
holder=$!
trap 'kill $holder 2> /dev/null' EXIT
i=0
while [ "$(readlink /proc/$holder/ns/net)" = "$(readlink /proc/self/ns/net)" ]; do
	i=$((i + 1))
	[ $i -lt 100 ] || exit 3
	sleep 0.05
done
ip link add veth-a type veth peer name veth-b
ip link set veth-b netns $holder
ip addr add 10.99.0.1/24 dev veth-a
ip link set veth-a up
ip link set lo up
nsenter --net=/proc/$holder/ns/net sh -c 'ip addr add 10.99.0.2/24 dev veth-b && ip link set veth-b up && ip link set lo up'
case "$3" in
segment)
	nsenter --net=/proc/$holder/ns/net "$pingpong" server 10.99.0.2 7000 &
	"$pingpong" client 10.99.0.2 7000 "$exchanges"
	;;
carried)
	"$pingpong" server 0.0.0.0 7000 &
	nsenter --net=/proc/$holder/ns/net "$pingpong" client 10.99.0.1 7000 "$exchanges"
	;;
esac
"#;

/// Measures `ct_tcp_segment` and `ct_tcp_carried`: the average nanoseconds
/// of an exchange between two network namespaces joined by a veth pair, and
/// from one to a server on the runner's network, by pasta where the runner
/// has it and by a veth pair where it does not.
///
/// # Errors
///
/// If `pingpong` cannot be built. A runner that cannot make the namespaces
/// gives no numbers and is not an error.
fn tcp_numbers(ctx: &Ctx, work: &Path) -> Result<Vec<Measurement>> {
    let missing: Vec<&str> = ["cc", "ip", "nsenter", "sh", "timeout", "unshare"]
        .into_iter()
        .filter(|name| process::find_program(name).is_none())
        .collect();
    if !missing.is_empty() {
        eprintln!(
            "    No {} on this machine, so no TCP container rows on Linux.",
            missing.join(", ")
        );
        return Ok(Vec::new());
    }
    step("Measuring TCP between network namespaces on this machine");
    let program = build_pingpong(ctx, work)?;
    let mut numbers = Vec::new();
    let segment = in_namespaces(&program, "segment");
    if segment.is_none() {
        eprintln!(
            "    This machine could not make two network namespaces joined by a veth pair \
             without root (is it allowed user namespaces and veth?), so no ct_tcp_segment on Linux."
        );
    }
    numbers.extend(segment.map(|ns| tcp_measurement(TCP_SEGMENT_ROW, ns)));
    let carried = pasta(&program).or_else(|| in_namespaces(&program, "carried"));
    if carried.is_none() {
        eprintln!(
            "    This machine has no pasta, and could not make network namespaces joined by a \
             veth pair without root, so no ct_tcp_carried on Linux."
        );
    }
    numbers.extend(carried.map(|ns| tcp_measurement(TCP_CARRIED_ROW, ns)));
    // The same pipe round trip as `sched_switch_limited`, on two CPUs of
    // the runner without a quota: the row's Linux side.
    let pipes = Command::new("timeout")
        .args(["-k", "5", TCP_SECONDS])
        .arg(&program)
        .args(["pipes", &SWITCH_ROUNDS.to_string()])
        .stdin(Stdio::null())
        .output()
        .ok()
        .filter(|said| said.status.success())
        .and_then(|said| exchange_ns(&String::from_utf8_lossy(&said.stdout)));
    if pipes.is_none() {
        eprintln!(
            "    pingpong pipes failed or ran past {TCP_SECONDS} s on this machine, so no \
             {SWITCH_LIMITED_ROW} on Linux."
        );
    }
    numbers.extend(pipes.map(|ns| Measurement {
        name: SWITCH_LIMITED_ROW.into(),
        ns,
        iterations: SWITCH_ROUNDS,
    }));
    Ok(numbers)
}

/// Builds [`PINGPONG`] as a static program in `work`, which the TCP rows run
/// in network namespaces on Linux and, on the disk of Dukovo's side, in
/// containers.
///
/// # Errors
///
/// If the C compiler fails.
pub(crate) fn build_pingpong(ctx: &Ctx, work: &Path) -> Result<PathBuf> {
    let source = work.join("pingpong.c");
    std::fs::write(&source, PINGPONG).context(|| format!("writing {}", source.display()))?;
    let program = work.join("pingpong");
    let mut cc = Command::new("cc");
    cc.args(["-std=c11", "-O2", "-static"])
        .arg(format!("-DSIZE={EXCHANGE_BYTES}"))
        .arg("-o")
        .arg(&program)
        .arg(&source);
    process::run(ctx, &mut cc)?;
    Ok(program)
}

fn tcp_measurement(name: &str, ns: f64) -> Measurement {
    Measurement { name: name.into(), ns, iterations: EXCHANGES }
}

/// The nanoseconds per exchange of `row` (`segment` or `carried`) in
/// network namespaces made as root of a user namespace, or `None` if it
/// could not be made or measured.
fn in_namespaces(program: &Path, row: &str) -> Option<f64> {
    let said = Command::new("timeout")
        .args(["-k", "5", TCP_SECONDS])
        .args(["unshare", "--user", "--map-root-user", "--net", "sh", "-c", NAMESPACES, "sh"])
        .arg(program)
        .arg(EXCHANGES.to_string())
        .arg(row)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    said.status.success().then(|| exchange_ns(&String::from_utf8_lossy(&said.stdout)))?
}

/// The nanoseconds per exchange a client through pasta measures against a
/// server on the runner's own network, reached at the runner's address; if
/// the runner has no pasta, or pasta cannot make its namespace, `None`.
fn pasta(program: &Path) -> Option<f64> {
    let pasta = process::find_program("pasta")?;
    let route = Command::new("ip").args(["-4", "route", "get", "192.0.2.1"]).output().ok()?;
    let route = String::from_utf8_lossy(&route.stdout).into_owned();
    let address = route.split_whitespace().skip_while(|word| *word != "src").nth(1)?.to_string();
    let mut server = Command::new(program)
        .args(["server", "0.0.0.0", TCP_PORT])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let client = Command::new("timeout")
        .args(["-k", "5", TCP_SECONDS])
        .arg(pasta)
        .args(["--config-net", "--quiet", "--"])
        .arg(program)
        .args(["client", &address, TCP_PORT, &EXCHANGES.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let printed = client.ok().and_then(|mut client| {
        let status = client.wait().ok()?;
        // A pasta that fails to set up leaves a process of its own behind
        // that holds the client's output open, which would never end: it
        // is in the process group `timeout` makes of itself, which goes.
        end_group(client.id());
        let mut text = String::new();
        client.stdout.take()?.read_to_string(&mut text).ok()?;
        status.success().then_some(text)
    });
    let _ = server.kill();
    let _ = server.wait();
    exchange_ns(&printed?)
}

/// Kills what is left of the process group `group`, if anything is.
fn end_group(group: u32) {
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{group}")])
        .stderr(Stdio::null())
        .status();
}

/// Podman as the Podman rows run it: the program, the runtime it is told to
/// use and the folder its images and state are kept in, so that a run of
/// `ob bench` leaves nothing in the runner's own.
struct Podman {
    program: PathBuf,
    runtime: PathBuf,
    state: PathBuf,
}

impl Podman {
    /// The command with Podman's own options: its folders, `crun`, and
    /// the cgroup manager and the event log that need no login session,
    /// which a runner has none of.
    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.arg("--root").arg(self.state.join("storage"));
        cmd.arg("--runroot").arg(self.state.join("run"));
        // Where its containers' exit files and locks go, which is
        // otherwise a folder of the runner's own.
        cmd.arg("--tmpdir").arg(self.state.join("tmp"));
        cmd.arg("--runtime").arg(&self.runtime);
        cmd.args(["--cgroup-manager", "cgroupfs", "--events-backend", "file"]);
        cmd.stdin(Stdio::null());
        cmd
    }

    /// Runs `args` and gives what it printed, to its output and then to
    /// its error, which is where a container's log of nginx's notices
    /// comes out. If it fails, the error is the last line of its error.
    fn say(&self, args: &[&str]) -> std::result::Result<String, String> {
        let said = self.command().args(args).output().map_err(|err| err.to_string())?;
        let error = String::from_utf8_lossy(&said.stderr);
        if said.status.success() {
            return Ok(format!("{}{error}", String::from_utf8_lossy(&said.stdout)));
        }
        Err(error.lines().last().unwrap_or("it printed nothing").trim().to_string())
    }

    /// Empties the state. Its files belong to the user ids of Podman's
    /// user namespace, which only a process in it may remove.
    fn clear(&self) {
        if self.state.exists() {
            let mut unshare = self.command();
            unshare.args(["unshare", "rm", "-rf"]).arg(&self.state);
            // A failure leaves files that the next run's `clear` tries
            // again, and that a run of `rm -rf` outside the namespace
            // reports; there is nothing more to do here.
            let _ = unshare.output();
            let _ = std::fs::remove_dir_all(&self.state);
        }
    }
}

/// Measures `ct_podman_run` and `ct_nginx` with the Podman and crun of the
/// runner, on the busybox and nginx images of the fixtures, loaded from
/// their archives.
///
/// # Errors
///
/// If the fixtures' archives cannot be made or `serverbench` cannot be
/// built. A runner without Podman or crun, or one whose Podman cannot run
/// the images, gives no numbers and is not an error.
fn podman_numbers(ctx: &Ctx, work: &Path) -> Result<Vec<Measurement>> {
    let (Some(program), Some(runtime)) =
        (process::find_program("podman"), process::find_program("crun"))
    else {
        eprintln!("    No podman and crun on this machine, so no Podman rows on Linux.");
        return Ok(Vec::new());
    };
    step(&format!("Measuring Podman with {}", runtime.display()));
    let fixtures = crate::test::container_fixtures::fixtures().map_err(Error::new)?;
    let archives = crate::test::container_fixtures::archive_cache(ctx);
    // Podman refuses a run root longer than 50 characters, which a folder
    // under a CI runner's checkout is, so the state is in the temporary
    // folder, named for this process so that two runs do not share it.
    let state = std::env::temp_dir().join(format!("ob-podman-{}", std::process::id()));
    let podman = Podman { program, runtime, state };
    podman.clear();
    process::create_dir(&podman.state)?;
    let numbers = podman_rows(ctx, work, &podman, &fixtures, &archives);
    podman.clear();
    numbers
}

/// The rows of [`podman_numbers`], with the state of `podman` in place.
fn podman_rows(
    ctx: &Ctx,
    work: &Path,
    podman: &Podman,
    fixtures: &std::collections::BTreeMap<String, Fixture>,
    archives: &Path,
) -> Result<Vec<Measurement>> {
    let mut numbers = Vec::new();
    let busybox = &fixtures["busybox"];
    let archive =
        crate::test::container_fixtures::cached_archive(ctx, "busybox", busybox, archives)?;
    let image = busybox.reference();
    let run = ["run", "--rm", &image, PODMAN_PROGRAM];
    // One run that is not counted makes the state the rows run on and shows
    // whether the runner can run a container at all.
    let ran =
        podman.say(&["load", "-i", &archive.to_string_lossy()]).and_then(|_| podman.say(&run));
    if let Err(reason) = ran {
        eprintln!("    Podman could not run busybox ({reason}), so no Podman rows on Linux.");
        return Ok(numbers);
    }
    let started = measure(ROUNDS, |_| {
        let mut cmd = podman.command();
        cmd.args(run).stdout(Stdio::null()).stderr(Stdio::null());
        cmd
    });
    if let Some(ns) = started {
        numbers.push(Measurement { name: PODMAN_RUN_ROW.into(), ns, iterations: ROUNDS });
    } else {
        eprintln!("    A podman run of busybox failed while measuring, so no ct_podman_run.");
    }
    let nginx = nginx_requests(ctx, work, podman, fixtures, archives)?;
    numbers.extend(nginx);
    Ok(numbers)
}

/// The nanoseconds of a request to nginx's page through a published port,
/// as `serverbench --http` measures them, from the image of the fixtures
/// in a container that is removed at the end.
///
/// # Errors
///
/// If `serverbench` cannot be built or the image's archive made. A container
/// that does not start, or a driver that fails, gives no number and is not
/// an error.
fn nginx_requests(
    ctx: &Ctx,
    work: &Path,
    podman: &Podman,
    fixtures: &std::collections::BTreeMap<String, Fixture>,
    archives: &Path,
) -> Result<Option<Measurement>> {
    let nginx = &fixtures["nginx"];
    let archive = crate::test::container_fixtures::cached_archive(ctx, "nginx", nginx, archives)?;
    let driver = work.join("serverbench");
    let mut cc = Command::new("cc");
    cc.args(["-std=c11", "-D_GNU_SOURCE", "-O2", "-pthread", "-o"])
        .arg(&driver)
        .arg(ctx.root.join("userspace/posix/serverbench.c"));
    process::run(ctx, &mut cc)?;
    let conf = work.join("nginx-conf");
    process::create_dir(&conf)?;
    let file = conf.join("default.conf");
    std::fs::write(&file, NGINX_CONF).context(|| format!("writing {}", file.display()))?;
    let container = start_nginx(podman, &archive, &nginx.reference(), &conf);
    let measured = container.and_then(|()| {
        let said = Command::new(&driver)
            .args(["--http", NGINX_PORT, NGINX_PAGE, NGINX_ROW])
            .stdin(Stdio::null())
            .output()
            .map_err(|err| format!("{}: {err}", driver.display()))?;
        let text = String::from_utf8_lossy(&said.stdout).into_owned();
        crate::bench::parse(&text)
            .into_iter()
            .filter(|row| row.name == NGINX_ROW)
            .min_by(|a, b| a.ns.total_cmp(&b.ns))
            .ok_or_else(|| text.lines().last().unwrap_or("serverbench printed nothing").to_string())
    });
    // A container that never started is not there to remove.
    let _ = podman.say(&["rm", "--force", NGINX_CONTAINER]);
    if let Err(reason) = &measured {
        eprintln!("    nginx in a container could not be measured ({reason}), so no ct_nginx.");
    }
    Ok(measured.ok())
}

/// Loads the archive and starts nginx's container with `conf` for its
/// settings, published at [`NGINX_PORT`], and waits until nginx says its
/// workers started.
fn start_nginx(
    podman: &Podman,
    archive: &Path,
    image: &str,
    conf: &Path,
) -> std::result::Result<(), String> {
    podman.say(&["load", "-i", &archive.to_string_lossy()])?;
    let volume = format!("{}:/etc/nginx/conf.d:ro", conf.display());
    let publish = format!("{NGINX_PORT}:80");
    podman.say(&[
        "run",
        "--detach",
        "--name",
        NGINX_CONTAINER,
        "-p",
        &publish,
        "-v",
        &volume,
        image,
    ])?;
    for _ in 0..NGINX_START_SECONDS {
        let log = podman.say(&["logs", NGINX_CONTAINER])?;
        if log.contains("start worker process") {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    Err(format!("nginx did not start in {NGINX_START_SECONDS} s"))
}

/// Measures [`CHECKPOINT_ROW`] and [`RESTORE_ROW`] with the Podman, runc and
/// CRIU of the runner, which must run as root, as CRIU does: Podman cannot
/// checkpoint a rootless container. `runc` and `criu` come from the
/// distribution's packages, CRIU from `ppa:criu/ppa` where the release has
/// none recent enough. A runner without them gives no numbers and says so.
///
/// # Errors
///
/// If the fixtures' archives cannot be made or `pingpong` built.
fn checkpoint_numbers(ctx: &Ctx, work: &Path) -> Result<Vec<Measurement>> {
    let (Some(program), Some(runtime), Some(_)) = (
        process::find_program("podman"),
        process::find_program("runc"),
        process::find_program("criu"),
    ) else {
        eprintln!(
            "    No podman, runc and criu on this machine (CRIU is in ppa:criu/ppa), so no \
             ct_checkpoint and ct_restore on Linux yet."
        );
        return Ok(Vec::new());
    };
    if !running_as_root()? {
        eprintln!("    CRIU needs root, so no ct_checkpoint and ct_restore on Linux.");
        return Ok(Vec::new());
    }
    step(&format!("Measuring Podman's checkpoint with {} and criu", runtime.display()));
    let fixtures = crate::test::container_fixtures::fixtures().map_err(Error::new)?;
    let archives = crate::test::container_fixtures::archive_cache(ctx);
    let state = std::env::temp_dir().join(format!("ob-checkpoint-{}", std::process::id()));
    let podman = Podman { program, runtime, state };
    podman.clear();
    process::create_dir(&podman.state)?;
    let numbers = checkpoint_rows(ctx, work, &podman, &fixtures, &archives);
    podman.clear();
    numbers
}

/// The rows of [`checkpoint_numbers`], with the state of `podman` in place.
fn checkpoint_rows(
    ctx: &Ctx,
    work: &Path,
    podman: &Podman,
    fixtures: &std::collections::BTreeMap<String, Fixture>,
    archives: &Path,
) -> Result<Vec<Measurement>> {
    let busybox = &fixtures["busybox"];
    let archive =
        crate::test::container_fixtures::cached_archive(ctx, "busybox", busybox, archives)?;
    build_pingpong(ctx, work)?;
    let volume = format!("{}:{CONTAINER_DISK}:ro", work.display());
    let held = format!("{CONTAINER_DISK}/{DISK_PINGPONG}");
    let mib = HOLD_MIB.to_string();
    let started = podman
        .say(&["load", "-i", &archive.to_string_lossy()])
        .and_then(|_| {
            podman.say(&[
                "run",
                "--detach",
                "--name",
                CHECKPOINT_CONTAINER,
                "-v",
                &volume,
                &busybox.reference(),
                &held,
                "hold",
                &mib,
            ])
        })
        .and_then(|_| wait_held(podman));
    let numbers = match started {
        Ok(()) => checkpoint_times(podman),
        Err(reason) => Err(reason),
    };
    // A container that never started is not there to remove.
    let _ = podman.say(&["rm", "--force", CHECKPOINT_CONTAINER]);
    match numbers {
        Ok(numbers) => Ok(numbers),
        Err(reason) => {
            eprintln!("    A checkpoint under Podman failed ({reason}), so no ct_checkpoint.");
            Ok(Vec::new())
        }
    }
}

/// Waits until the container says it holds its memory.
fn wait_held(podman: &Podman) -> std::result::Result<(), String> {
    for _ in 0..NGINX_START_SECONDS {
        if podman.say(&["logs", CHECKPOINT_CONTAINER])?.contains(&format!("held {HOLD_MIB} MiB")) {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    Err(format!("the container did not hold its memory in {NGINX_START_SECONDS} s"))
}

/// The two rows: the average of `podman container checkpoint
/// --leave-running`, and of `podman container restore` after a checkpoint
/// that stops the container, which is not counted.
fn checkpoint_times(podman: &Podman) -> std::result::Result<Vec<Measurement>, String> {
    let leave = ["container", "checkpoint", "--leave-running", CHECKPOINT_CONTAINER];
    let stop = ["container", "checkpoint", CHECKPOINT_CONTAINER];
    let restore = ["container", "restore", CHECKPOINT_CONTAINER];
    let rounds = CHECKPOINT_ROUNDS;
    let mut checkpointed = std::time::Duration::ZERO;
    let mut restored = std::time::Duration::ZERO;
    for _ in 0..rounds {
        let began = std::time::Instant::now();
        podman.say(&leave)?;
        checkpointed += began.elapsed();
    }
    for _ in 0..rounds {
        podman.say(&stop)?;
        let began = std::time::Instant::now();
        podman.say(&restore)?;
        restored += began.elapsed();
    }
    let row = |name: &str, total: std::time::Duration| Measurement {
        name: name.into(),
        ns: total.as_secs_f64() * 1e9 / rounds as f64,
        iterations: rounds,
    };
    Ok(vec![row(CHECKPOINT_ROW, checkpointed), row(RESTORE_ROW, restored)])
}

/// The number `pingpong`'s client printed, `ns_per_exchange N`.
fn exchange_ns(output: &str) -> Option<f64> {
    output
        .lines()
        .find_map(|line| line.strip_prefix("ns_per_exchange "))
        .and_then(|number| number.trim().parse().ok())
}

/// Whether `ob` runs as root, for whom runc needs no user namespace.
fn running_as_root() -> Result<bool> {
    use std::os::unix::fs::MetadataExt as _;
    let own = std::fs::metadata("/proc/self").context(|| "reading /proc/self".to_string())?;
    Ok(own.uid() == 0)
}

/// The command for `runtime` with its state kept beside the bundle, so
/// that a run of `ob bench` leaves nothing in the runner's own folders.
fn runtime_command(runtime: &Path, bundle: &Path) -> Command {
    let mut cmd = Command::new(runtime);
    cmd.arg("--root").arg(bundle.with_file_name("container-state"));
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd
}

/// The average nanoseconds `command` takes over `rounds` runs, each with an
/// ID of its own; `None` if one fails.
fn measure(rounds: u64, command: impl Fn(&str) -> Command) -> Option<f64> {
    let began = Instant::now();
    for round in 0..rounds {
        let status = command(&format!("ob-bench-{round}")).status().ok()?;
        if !status.success() {
            return None;
        }
    }
    Some(began.elapsed().as_nanos() as f64 / rounds as f64)
}

/// The average nanoseconds `exec` of `true` takes in a container that is
/// running, which is created and started first and killed and deleted last;
/// `None` if any of it fails.
fn measure_exec(runtime: &Path, bundle: &Path) -> Option<f64> {
    let id = "ob-bench-exec";
    let run = |args: &[&str]| runtime_command(runtime, bundle).args(args).status().ok();
    let ok = |status: Option<std::process::ExitStatus>| status.is_some_and(|s| s.success());
    let created = {
        let mut cmd = runtime_command(runtime, bundle);
        cmd.args(["create", "--bundle"]).arg(bundle).arg(id);
        ok(cmd.status().ok())
    };
    let numbers = (created && ok(run(&["start", id]))).then(|| {
        let began = Instant::now();
        let all = (0..ROUNDS).all(|_| ok(run(&["exec", id, BUSYBOX, "true"])));
        all.then(|| began.elapsed().as_nanos() as f64 / ROUNDS as f64)
    });
    let _ = run(&["kill", id, "KILL"]);
    let _ = run(&["delete", "--force", id]);
    numbers.flatten()
}

/// The average nanoseconds of `pause` and then `resume` of a container of
/// 64 busy processes ([`FREEZE_SCRIPT`]) over [`ROUNDS`] rounds, which is created
/// and started first and killed and deleted last. Only where the runner has
/// cgroup v2, as crun has no pause on cgroup v1; `None` there, or if any of
/// it fails (a rootless runtime has no cgroup to freeze).
fn measure_freeze(runtime: &Path, bundle: &Path) -> Option<f64> {
    if !Path::new("/sys/fs/cgroup/cgroup.controllers").exists() {
        return None;
    }
    let id = "ob-bench-freeze";
    let run = |args: &[&str]| runtime_command(runtime, bundle).args(args).status().ok();
    let ok = |status: Option<std::process::ExitStatus>| status.is_some_and(|s| s.success());
    let created = {
        let mut cmd = runtime_command(runtime, bundle);
        cmd.args(["create", "--bundle"]).arg(bundle).arg(id);
        ok(cmd.status().ok())
    };
    let number = (created && ok(run(&["start", id]))).then(|| {
        let began = Instant::now();
        let all = (0..ROUNDS).all(|_| ok(run(&["pause", id])) && ok(run(&["resume", id])));
        all.then(|| began.elapsed().as_nanos() as f64 / ROUNDS as f64)
    });
    // Cleanup: a container that was never made, or has gone, fails these,
    // and the number does not depend on them.
    let _ = run(&["kill", id, "KILL"]);
    let _ = run(&["delete", "--force", id]);
    number.flatten()
}

/// Unpacks busybox's layer into `bundle/rootfs`, made anew.
fn unpack_busybox(ctx: &Ctx, layer: &Path, bundle: &Path) -> Result<()> {
    let rootfs = bundle.join("rootfs");
    if bundle.exists() {
        std::fs::remove_dir_all(bundle).context(|| format!("clearing {}", bundle.display()))?;
    }
    process::create_dir(&rootfs)?;
    let mut tar = Command::new("tar");
    tar.arg("-xzf").arg(layer).arg("-C").arg(&rootfs);
    process::run(ctx, &mut tar)
}

/// Writes the bundle's `config.json` from the runtime's own default, which
/// is right for the runtime's version, with the process of busybox running
/// `args`, no terminal and a writable root. A `config.json` already there
/// goes first, as `spec` will not write over one.
fn write_config(runtime: &Path, bundle: &Path, rootless: bool, args: &[&str]) -> Result<()> {
    let file = bundle.join("config.json");
    match std::fs::remove_file(&file) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        removed => removed.context(|| format!("removing {}", file.display()))?,
    }
    let mut spec = Command::new(runtime);
    spec.arg("spec").arg("--bundle").arg(bundle);
    if rootless {
        spec.arg("--rootless");
    }
    let said = spec.output().context(|| format!("running {} spec", runtime.display()))?;
    if !said.status.success() {
        return Err(crate::Error::new(format!(
            "{} spec failed: {}",
            runtime.display(),
            String::from_utf8_lossy(&said.stderr).trim()
        )));
    }
    let text = std::fs::read_to_string(&file).context(|| format!("reading {}", file.display()))?;
    let patched = with_process(&text, args)?;
    std::fs::write(&file, patched).context(|| format!("writing {}", file.display()))
}

/// `config` with the process that runs `args` of busybox, no terminal, and
/// a writable root.
fn with_process(config: &str, args: &[&str]) -> Result<String> {
    let mut argv = vec![BUSYBOX.to_string()];
    argv.extend(args.iter().map(|arg| (*arg).to_string()));
    let mut spec = parse_config(&with_argv(config, &argv)?)?;
    spec["root"]["readonly"] = serde_json::json!(false);
    print_config(&spec)
}

/// `config` with the process that runs `argv` and no terminal.
fn with_argv(config: &str, argv: &[String]) -> Result<String> {
    let mut spec = parse_config(config)?;
    spec["process"]["args"] = serde_json::json!(argv);
    spec["process"]["terminal"] = serde_json::json!(false);
    print_config(&spec)
}

fn parse_config(config: &str) -> Result<serde_json::Value> {
    serde_json::from_str(config).map_err(|err| crate::Error::new(format!("config.json: {err}")))
}

fn print_config(spec: &serde_json::Value) -> Result<String> {
    serde_json::to_string_pretty(spec).map_err(|err| crate::Error::new(err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `pingpong pipes` ends, and says how long a round trip took, on the
    /// machine the tests run on: the row's program once never ended, its
    /// child holding the write end it read the end of.
    #[test]
    fn the_pipe_round_trips_end_and_are_timed() {
        let dir = std::env::temp_dir().join(format!("ob-bench-pingpong-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("pingpong.c");
        std::fs::write(&source, PINGPONG).unwrap();
        let program = dir.join("pingpong");
        let built = Command::new("cc")
            .args(["-std=c11", "-O2"])
            .arg(format!("-DSIZE={EXCHANGE_BYTES}"))
            .arg("-o")
            .arg(&program)
            .arg(&source)
            .status()
            .unwrap();
        assert!(built.success());
        let said = Command::new("timeout")
            .arg("30")
            .arg(&program)
            .args(["pipes", "200"])
            .output()
            .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(said.status.success(), "{said:?}");
        assert!(exchange_ns(&String::from_utf8_lossy(&said.stdout)).is_some_and(|ns| ns > 0.0));
    }

    #[test]
    fn the_container_runs_busybox_with_the_program_given_and_no_terminal() {
        let config = r#"{"process":{"args":["sh"],"terminal":true},"root":{"path":"rootfs","readonly":true}}"#;
        let patched: serde_json::Value =
            serde_json::from_str(&with_process(config, &["sleep", "600"]).unwrap()).unwrap();
        assert_eq!(patched["process"]["args"], serde_json::json!(["/bin/busybox", "sleep", "600"]));
        assert_eq!(patched["process"]["terminal"], false);
        assert_eq!(patched["root"]["readonly"], false);
        assert_eq!(patched["root"]["path"], "rootfs");
    }

    #[test]
    fn a_bundle_gets_a_config_for_each_process_from_a_runtime_that_writes_over_none() {
        let dir = std::env::temp_dir().join(format!("ob-bench-config-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // A runtime whose `spec` refuses to write over a config.json, as
        // runc's does. A shell writes it: a file this process held open
        // to write could be in a child another test forks meanwhile, and
        // running it would then fail with ETXTBSY.
        let runtime = dir.join("runtime");
        let script = "#!/bin/sh\n\
             [ -e \"$3/config.json\" ] && { echo 'File config.json exists' >&2; exit 1; }\n\
             echo '{\"process\":{\"args\":[\"sh\"]},\"root\":{\"path\":\"rootfs\"}}' \
             > \"$3/config.json\"\n";
        let wrote = Command::new("sh")
            .args(["-c", "printf '%s' \"$1\" > \"$2\" && chmod 755 \"$2\"", "sh", script])
            .arg(&runtime)
            .status()
            .unwrap();
        assert!(wrote.success());
        let config = || -> serde_json::Value {
            serde_json::from_str(&std::fs::read_to_string(dir.join("config.json")).unwrap())
                .unwrap()
        };
        write_config(&runtime, &dir, false, &["true"]).unwrap();
        assert_eq!(config()["process"]["args"], serde_json::json!(["/bin/busybox", "true"]));
        write_config(&runtime, &dir, false, &["sleep", "600"]).unwrap();
        assert_eq!(
            config()["process"]["args"],
            serde_json::json!(["/bin/busybox", "sleep", "600"])
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_config_that_is_not_json_is_refused_by_name() {
        assert!(with_process("{", &["true"]).unwrap_err().to_string().starts_with("config.json:"));
    }

    #[test]
    fn the_rows_are_the_ones_the_report_lists() {
        assert_eq!((START_ROW, EXEC_ROW), ("ct_start", "ct_exec"));
        assert_eq!((TCP_SEGMENT_ROW, TCP_CARRIED_ROW), ("ct_tcp_segment", "ct_tcp_carried"));
        assert_eq!((PODMAN_RUN_ROW, NGINX_ROW), ("ct_podman_run", "ct_nginx"));
        assert_eq!((CHECKPOINT_ROW, RESTORE_ROW), ("ct_checkpoint", "ct_restore"));
    }

    #[test]
    fn the_checkpoint_rows_hold_the_same_memory_and_count_the_same_rounds_on_both_sides() {
        assert_eq!(bench_c("CT_HOLD_MIB"), HOLD_MIB.to_string());
        assert_eq!(bench_c("CT_CHECKPOINT_ROUNDS"), CHECKPOINT_ROUNDS.to_string());
        assert_eq!(bench_c("CT_CHECKPOINT_NAME"), CHECKPOINT_CONTAINER);
        assert!(PINGPONG.contains("hold(atol(argv[2]))") && PINGPONG.contains("\"held %ld MiB"));
        assert!(include_str!("bench_containers.rs").contains("held {HOLD_MIB} MiB"));
    }

    #[test]
    fn podman_keeps_its_files_in_the_state_and_runs_containers_with_crun() {
        let podman = Podman {
            program: PathBuf::from("/usr/bin/podman"),
            runtime: PathBuf::from("/usr/bin/crun"),
            state: PathBuf::from("/work/podman-state"),
        };
        let cmd = podman.command();
        let args: Vec<String> =
            cmd.get_args().map(|arg| arg.to_string_lossy().into_owned()).collect();
        let joined = args.join(" ");
        assert!(joined.starts_with(
            "--root /work/podman-state/storage --runroot /work/podman-state/run \
             --tmpdir /work/podman-state/tmp "
        ));
        assert!(joined.contains("--runtime /usr/bin/crun"));
        assert!(joined.contains("--cgroup-manager cgroupfs --events-backend file"));
    }

    #[test]
    fn nginx_in_the_container_keeps_connections_and_logs_nothing() {
        assert!(NGINX_CONF.contains("keepalive_requests 1000000;"));
        assert!(NGINX_CONF.contains("access_log off;"));
        // The page is the one the image serves, from the folder it serves.
        assert!(NGINX_CONF.contains("root /usr/share/nginx/html;"));
    }

    #[test]
    fn the_requests_are_driven_by_serverbench_which_prints_the_rows_name() {
        let driver = include_str!("../../../userspace/posix/serverbench.c");
        assert!(driver.contains("!strcmp(argv[1], \"--http\")"));
        assert_eq!(NGINX_PORT.parse::<u16>().ok().filter(|port| *port != 18080), Some(18090));
    }

    #[test]
    fn the_exchange_is_the_number_the_client_prints() {
        assert_eq!(exchange_ns("ns_per_exchange 31812.8\n"), Some(31812.8));
        assert_eq!(exchange_ns("no connection to 10.99.0.2:7000\n"), None);
        assert_eq!(exchange_ns("ns_per_exchange soon\n"), None);
    }

    #[test]
    fn the_namespaces_run_the_server_and_the_client_of_each_row() {
        assert!(NAMESPACES.contains("segment)") && NAMESPACES.contains("carried)"));
        assert!(NAMESPACES.contains("ip link add veth-a type veth peer name veth-b"));
        // The size comes from the compiler's command line, as the constant.
        assert!(PINGPONG.contains("SIZE") && !PINGPONG.contains("#define SIZE"));
        assert!(PINGPONG.contains("ns_per_exchange"));
    }

    /// The value of `#define NAME VALUE` in bench.c, which Dukovo's side is.
    fn bench_c(name: &str) -> String {
        let source = include_str!("../../../userspace/posix/bench.c");
        let prefix = format!("#define {name} ");
        let line = source.lines().find_map(|line| line.strip_prefix(&prefix));
        line.unwrap_or_else(|| panic!("bench.c does not define {name}")).trim_matches('"').into()
    }

    #[test]
    fn dukovos_side_times_what_the_linux_side_times_as_often() {
        assert_eq!(bench_c("CT_ROUNDS"), ROUNDS.to_string());
        assert_eq!(bench_c("CT_EXCHANGES"), EXCHANGES.to_string());
        assert_eq!(bench_c("CT_EXCHANGE_BYTES"), EXCHANGE_BYTES.to_string());
        assert_eq!(bench_c("CT_PORT"), TCP_PORT);
        assert_eq!(bench_c("CT_NGINX_PORT"), NGINX_PORT);
        assert_eq!(bench_c("CT_WAIT_SECONDS"), NGINX_START_SECONDS.to_string());
    }

    #[test]
    fn dukovos_program_reads_the_files_the_disk_has() {
        assert_eq!(bench_c("CT_LAYOUT"), DISK_LAYOUT);
        assert_eq!(bench_c("CT_PINGPONG"), DISK_PINGPONG);
        assert_eq!(bench_c("CT_IMAGES"), DISK_IMAGES);
        assert_eq!(bench_c("CT_NGINX_CONF"), DISK_NGINX_CONF);
        assert_eq!(bench_c("CT_CONFIGS"), DISK_CONFIGS);
        for (name, _) in radix_configs().unwrap() {
            let source = include_str!("../../../userspace/posix/bench.c");
            assert!(source.contains(&format!("ct_bundle(\"{name}\"")), "{name}");
        }
    }

    #[test]
    fn the_segment_is_the_one_the_linux_side_has() {
        assert_eq!(bench_c("CT_SEGMENT"), SEGMENT);
        assert_eq!(bench_c("CT_PREFIX"), SEGMENT_PREFIX);
        assert_eq!(bench_c("CT_FIRST"), SEGMENT_FIRST);
        // The same two addresses as the veth pair's.
        assert!(NAMESPACES.contains(&format!("{SEGMENT_GATEWAY}/24")));
        assert!(NAMESPACES.contains(&format!("{SEGMENT_FIRST}/24")));
        assert!(SEGMENT_PREFIX.starts_with(&SEGMENT_GATEWAY[..SEGMENT_GATEWAY.len() - 1]));
    }

    #[test]
    fn the_bundles_run_what_each_row_times() {
        let configs = radix_configs().unwrap();
        let names: Vec<&str> = configs.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, ["run", "exec", "server", "client", "carried", "freeze", "limited"]);
        let args = |name: &str| -> Vec<String> {
            let text = &configs.iter().find(|(file, _)| *file == name).unwrap().1;
            let config: serde_json::Value = serde_json::from_str(text).unwrap();
            serde_json::from_value(config["process"]["args"].clone()).unwrap()
        };
        assert_eq!(args("run"), ["/bin/busybox", "true"]);
        assert_eq!(args("exec"), ["/bin/busybox", "sleep", "600"]);
        assert_eq!(args("server"), ["/bench/pingpong", "server", "10.99.0.2", "7000"]);
        assert_eq!(args("client"), ["/bench/pingpong", "client", "10.99.0.2", "7000", "20000"]);
        assert_eq!(args("carried"), ["/bench/pingpong", "client", "10.99.0.1", "7000", "20000"]);
        assert_eq!(args("freeze"), ["/bin/busybox", "sh", "-c", FREEZE_SCRIPT]);
        assert_eq!(args("limited"), ["/bench/pingpong", "pipes", "20000"]);
        assert!(FREEZE_SCRIPT.contains("-lt 64"));
        let limited = &configs.iter().find(|(file, _)| *file == "limited").unwrap().1;
        let limited: serde_json::Value = serde_json::from_str(limited).unwrap();
        assert_eq!(limited["linux"]["resources"]["cpu"]["quota"], SWITCH_QUOTA);
        assert_eq!(limited["linux"]["resources"]["cpu"]["period"], SWITCH_PERIOD);
        assert_eq!((SWITCH_QUOTA / SWITCH_PERIOD, SWITCH_ROUNDS), (4, 20_000));
    }

    #[test]
    fn only_the_tcp_bundles_have_a_network_of_their_own_and_the_disk() {
        for (name, text) in radix_configs().unwrap() {
            let config: serde_json::Value = serde_json::from_str(&text).unwrap();
            let tcp = ["server", "client", "carried"].contains(&name);
            // `limited` has the disk for `pingpong` but no network of its own.
            let disk = tcp || name == "limited";
            let kinds: Vec<&str> = config["linux"]["namespaces"]
                .as_array()
                .unwrap()
                .iter()
                .map(|namespace| namespace["type"].as_str().unwrap())
                .collect();
            assert_eq!(kinds.contains(&"network"), tcp, "{name}");
            assert!(kinds.contains(&"user"), "{name}");
            assert_eq!(text.contains("@DIR@"), disk, "{name}");
            let segment = &config["annotations"]["org.dukovo.hull.network"];
            if tcp {
                assert_eq!(segment, SEGMENT, "{name}");
            } else {
                assert!(segment.is_null(), "{name}");
            }
            assert_eq!(config["process"]["terminal"], false, "{name}");
        }
    }

    #[test]
    fn the_machine_puts_in_its_folders_and_alices_numbers() {
        let (_, text) = &radix_configs().unwrap()[0];
        assert!(text.contains("\"path\": \"@ROOTFS@\""));
        assert!(text.contains("\"hostID\": \"@UID@\""));
        assert!(text.contains("\"hostID\": \"@GID@\""));
        let source = include_str!("../../../userspace/posix/bench.c");
        for token in ["@UID@", "@GID@", "@ROOTFS@", "@DIR@"] {
            assert!(source.contains(token), "{token}");
        }
    }

    #[test]
    fn the_images_are_named_in_full_for_podman() {
        assert_eq!(
            images_file("docker.io/library/busybox:1.38.0", "docker.io/library/nginx:1.30"),
            "busybox docker.io/library/busybox:1.38.0\nnginx docker.io/library/nginx:1.30\n"
        );
        assert_eq!(bench_c("CT_NGINX_NAME"), NGINX_CONTAINER);
    }

    #[test]
    fn a_round_that_fails_gives_no_number() {
        assert_eq!(measure(3, |_| Command::new("false")), None);
        assert!(measure(3, |_| Command::new("true")).is_some());
    }
}
