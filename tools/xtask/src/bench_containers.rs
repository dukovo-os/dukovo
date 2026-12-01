// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Linux side of `ob bench`'s container rows, `ct_start` and
//! `ct_exec` (Phase 18, ADR 0635): what runc, or crun when the runner has
//! no runc, costs on the runner's own Linux for the same bundle that Hull
//! runs on Dukovo. The virtual machine's initramfs has no container
//! runtime, so these are the runner's numbers, in the report's "Linux
//! (host)" column, and the rows compare with them.
//!
//! The bundle is busybox's image, the fixture of
//! `tools/xtask/src/test/containers-fixtures.toml` unpacked into a folder
//! with a `config.json` that runs `busybox true`, so that what is measured
//! is the runtime's own work: a namespace set, a root and the process's
//! start and end. `ct_start` is `run` from its start to the container's
//! exit, `ct_exec` is `exec` of `true` in a container that is running.
//! Each is the average of [`ROUNDS`] runs.
//!
//! A runner that cannot run a container, because it has no runtime or no
//! user namespaces, gives no numbers and says why: the rows then show only
//! Dukovo's.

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

/// How many times each row's operation runs: a container takes tens of
/// milliseconds, so this is seconds.
const ROUNDS: u64 = 20;

/// The program the containers run: busybox's own `true` and `sleep`, by the
/// path of the image, which names its applets by the program's own name.
const BUSYBOX: &str = "/bin/busybox";

/// The container runtimes, in the order `ob bench` prefers them.
const RUNTIMES: [&str; 2] = ["runc", "crun"];

/// Measures `ct_start` and `ct_exec` with the first of [`RUNTIMES`] the
/// runner has, on busybox's image unpacked by [`unpack_busybox`].
///
/// # Errors
///
/// If the image cannot be fetched or unpacked. A runner without a runtime,
/// or one whose runtime cannot start the container, gives no numbers and
/// is not an error.
pub fn host_numbers(ctx: &Ctx, work: &Path) -> Result<Vec<Measurement>> {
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
    }

    #[test]
    fn a_round_that_fails_gives_no_number() {
        assert_eq!(measure(3, |_| Command::new("false")), None);
        assert!(measure(3, |_| Command::new("true")).is_some());
    }
}
