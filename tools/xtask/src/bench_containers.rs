// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Linux side of `ob bench`'s container rows, `ct_start`, `ct_exec`,
//! `ct_tcp_segment` and `ct_tcp_carried` (Phase 18, ADRs 0635 and 0638):
//! what runc, or crun when the runner has no runc, costs on the runner's
//! own Linux for the same bundle that Hull runs on Dukovo, and what a TCP
//! exchange costs between network namespaces on it. The virtual machine's
//! initramfs has no container runtime, so these are the runner's numbers,
//! in the report's "Linux (host)" column, and the rows compare with them.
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

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

use crate::bench::Measurement;
use crate::process::{self, step};
use crate::{Context as _, Ctx, Result};

/// The names of the rows, which `ob bench` reports and the Radix side
/// measures by the same names.
pub const START_ROW: &str = "ct_start";
pub const EXEC_ROW: &str = "ct_exec";
pub const TCP_SEGMENT_ROW: &str = "ct_tcp_segment";
pub const TCP_CARRIED_ROW: &str = "ct_tcp_carried";

/// How many request and response pairs the TCP rows send on a connection,
/// and the size of each: an exchange takes tens of microseconds.
const EXCHANGES: u64 = 20_000;
const EXCHANGE_BYTES: u64 = 64;

/// The port of the TCP server, and how long, in seconds, a TCP row may
/// take before it is given up as stuck.
const TCP_PORT: &str = "7000";
const TCP_SECONDS: &str = "120";

/// How many times each row's operation runs: a container takes tens of
/// milliseconds, so this is seconds.
const ROUNDS: u64 = 20;

/// The program the containers run: busybox's own `true` and `sleep`, by the
/// path of the image, which names its applets by the program's own name.
const BUSYBOX: &str = "/bin/busybox";

/// The container runtimes, in the order `ob bench` prefers them.
const RUNTIMES: [&str; 2] = ["runc", "crun"];

/// The container rows' numbers on the runner: the runtime's, and the TCP
/// exchanges'.
///
/// # Errors
///
/// What [`runtime_numbers`] and [`tcp_numbers`] say.
pub fn host_numbers(ctx: &Ctx, work: &Path) -> Result<Vec<Measurement>> {
    let mut numbers = runtime_numbers(ctx, work)?;
    numbers.extend(tcp_numbers(ctx, work)?);
    Ok(numbers)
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
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>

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
	fprintf(stderr, "usage: pingpong server ADDRESS PORT | client ADDRESS PORT EXCHANGES\n");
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
    Ok(numbers)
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
    let said = Command::new("timeout")
        .args(["-k", "5", TCP_SECONDS])
        .arg(pasta)
        .args(["--config-net", "--quiet", "--"])
        .arg(program)
        .args(["client", &address, TCP_PORT, &EXCHANGES.to_string()])
        .stdin(Stdio::null())
        .output();
    let _ = server.kill();
    let _ = server.wait();
    let said = said.ok()?;
    said.status.success().then(|| exchange_ns(&String::from_utf8_lossy(&said.stdout)))?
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
/// `args`, no terminal and a writable root.
fn write_config(runtime: &Path, bundle: &Path, rootless: bool, args: &[&str]) -> Result<()> {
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
    let file = bundle.join("config.json");
    let text = std::fs::read_to_string(&file).context(|| format!("reading {}", file.display()))?;
    let patched = with_process(&text, args)?;
    std::fs::write(&file, patched).context(|| format!("writing {}", file.display()))
}

/// `config` with the process that runs `args` of busybox, no terminal, and
/// a writable root.
fn with_process(config: &str, args: &[&str]) -> Result<String> {
    let mut spec: serde_json::Value = serde_json::from_str(config)
        .map_err(|err| crate::Error::new(format!("config.json: {err}")))?;
    let mut argv = vec![BUSYBOX.to_string()];
    argv.extend(args.iter().map(|arg| (*arg).to_string()));
    spec["process"]["args"] = serde_json::json!(argv);
    spec["process"]["terminal"] = serde_json::json!(false);
    spec["root"]["readonly"] = serde_json::json!(false);
    serde_json::to_string_pretty(&spec).map_err(|err| crate::Error::new(err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn a_config_that_is_not_json_is_refused_by_name() {
        assert!(with_process("{", &["true"]).unwrap_err().to_string().starts_with("config.json:"));
    }

    #[test]
    fn the_rows_are_the_ones_the_report_lists() {
        assert_eq!((START_ROW, EXEC_ROW), ("ct_start", "ct_exec"));
        assert_eq!((TCP_SEGMENT_ROW, TCP_CARRIED_ROW), ("ct_tcp_segment", "ct_tcp_carried"));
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

    #[test]
    fn a_round_that_fails_gives_no_number() {
        assert_eq!(measure(3, |_| Command::new("false")), None);
        assert!(measure(3, |_| Command::new("true")).is_some());
    }
}
