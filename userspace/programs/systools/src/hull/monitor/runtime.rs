// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The OCI runtime's command line, built from the monitor's options as
//! conmon's `configure_runtime_args` builds it, argument for argument:
//!
//! ```text
//! RUNTIME [--systemd-cgroup] [RUNTIME-ARG...]
//!     create|restore --bundle B --pid-file P [--no-pivot] [--no-new-keyring]
//!         [--detach --image-path CHECKPOINT --work-path B]
//!     | exec --pid-file P --process SPEC --detach
//!     [RUNTIME-OPT...] [--console-socket S] ID
//! ```
//!
//! `--systemd-cgroup` goes only to create and restore, and `--no-pivot` and
//! `--no-new-keyring` only there too: an exec session joins a container that
//! is already set up. The runtime options come after the command's own, which
//! is where Podman's `--runtime-opt --preserve-fds --runtime-opt N` lands.

use super::args::Options;

/// The runtime's argument vector, its path first. `console_socket` is the
/// socket the runtime sends the terminal's descriptor to, which the monitor
/// makes when the container has a terminal.
pub fn command(options: &Options, console_socket: Option<&str>) -> Vec<String> {
    let mut argv = vec![options.runtime.clone()];
    if !options.exec && options.systemd_cgroup {
        argv.push(String::from("--systemd-cgroup"));
    }
    argv.extend(options.runtime_args.iter().cloned());
    if options.exec {
        exec_command(options, &mut argv);
    } else {
        create_command(options, &mut argv);
    }
    argv.extend(options.runtime_opts.iter().cloned());
    if let Some(socket) = console_socket {
        argv.extend([String::from("--console-socket"), socket.to_owned()]);
    }
    argv.push(options.cid.clone());
    argv
}

fn exec_command(options: &Options, argv: &mut Vec<String>) {
    argv.extend([
        String::from("exec"),
        String::from("--pid-file"),
        options.container_pidfile.clone(),
        String::from("--process"),
        options.exec_process_spec.clone(),
        String::from("--detach"),
    ]);
}

fn create_command(options: &Options, argv: &mut Vec<String>) {
    let bundle = options.bundle.clone();
    let verb = if options.restore.is_some() { "restore" } else { "create" };
    argv.extend([
        String::from(verb),
        String::from("--bundle"),
        bundle.clone(),
        String::from("--pid-file"),
        options.container_pidfile.clone(),
    ]);
    if options.no_pivot {
        argv.push(String::from("--no-pivot"));
    }
    if options.no_new_keyring {
        argv.push(String::from("--no-new-keyring"));
    }
    if let Some(checkpoint) = &options.restore {
        // A restored container runs as soon as the runtime has made it, so
        // the runtime must detach for the monitor to get its turn. CRIU
        // keeps its logs in the work path.
        argv.extend([
            String::from("--detach"),
            String::from("--image-path"),
            checkpoint.clone(),
            String::from("--work-path"),
            bundle,
        ]);
    }
}

#[cfg(test)]
mod tests {
    use super::super::args::{Invocation, parse};
    use super::*;

    fn options(args: &[&str]) -> Options {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        match parse(&args, "/work") {
            Ok(Invocation::Run(options)) => *options,
            other => panic!("{other:?}"),
        }
    }

    fn line(argv: &[String]) -> String {
        argv.join(" ")
    }

    const BASE: [&str; 8] = ["-c", "ctr1", "-u", "ctr1", "-r", "/usr/bin/crun", "-l", "none"];

    fn with(extra: &[&'static str]) -> Options {
        let mut args = BASE.to_vec();
        args.extend(extra);
        options(&args)
    }

    #[test]
    fn a_create_names_the_bundle_the_pid_file_and_the_container() {
        let opts = with(&["-b", "/run/ctr1", "-p", "/run/ctr1/pidfile"]);
        assert_eq!(
            line(&command(&opts, None)),
            "/usr/bin/crun create --bundle /run/ctr1 --pid-file /run/ctr1/pidfile ctr1"
        );
    }

    #[test]
    fn a_create_with_every_flag_podman_passes() {
        let opts = with(&[
            "-b",
            "/run/ctr1",
            "-p",
            "/run/ctr1/pidfile",
            "-s",
            "--runtime-arg",
            "--root",
            "--runtime-arg",
            "/run/crun",
            "--no-pivot",
            "--no-new-keyring",
            "--runtime-opt",
            "--preserve-fds",
            "--runtime-opt",
            "3",
        ]);
        assert_eq!(
            line(&command(&opts, Some("/tmp/conmon-term.AbC123"))),
            "/usr/bin/crun --systemd-cgroup --root /run/crun create --bundle /run/ctr1 \
             --pid-file /run/ctr1/pidfile --no-pivot --no-new-keyring --preserve-fds 3 \
             --console-socket /tmp/conmon-term.AbC123 ctr1"
        );
    }

    #[test]
    fn the_runtime_arguments_podman_adds_for_the_oci_log_come_before_the_verb() {
        let opts = with(&[
            "-b",
            "/b",
            "-p",
            "/p",
            "--runtime-arg",
            "--log-format=json",
            "--runtime-arg",
            "--log",
            "--runtime-arg=/run/ctr1/oci-log",
            "--runtime-arg",
            "--cgroup-manager",
            "--runtime-arg",
            "disabled",
        ]);
        assert_eq!(
            line(&command(&opts, None)),
            "/usr/bin/crun --log-format=json --log /run/ctr1/oci-log --cgroup-manager disabled \
             create --bundle /b --pid-file /p ctr1"
        );
    }

    #[test]
    fn a_restore_detaches_and_keeps_its_work_in_the_bundle() {
        let opts = with(&[
            "-b",
            "/b",
            "-p",
            "/p",
            "--restore",
            "/var/lib/c/checkpoint",
            "--runtime-opt",
            "--tcp-established",
            "--runtime-opt",
            "--file-locks",
        ]);
        assert_eq!(
            line(&command(&opts, None)),
            "/usr/bin/crun restore --bundle /b --pid-file /p --detach --image-path \
             /var/lib/c/checkpoint --work-path /b --tcp-established --file-locks ctr1"
        );
    }

    #[test]
    fn the_frozen_option_of_a_restore_lands_after_the_commands_own_and_before_the_id() {
        let opts = with(&[
            "-b",
            "/b",
            "-p",
            "/p",
            "--restore",
            "/var/lib/c/checkpoint",
            "--runtime-opt",
            "--tcp-established",
            "--runtime-opt",
            "--frozen",
        ]);
        assert_eq!(
            line(&command(&opts, Some("/tmp/conmon-term.AbC123"))),
            "/usr/bin/crun restore --bundle /b --pid-file /p --detach --image-path \
             /var/lib/c/checkpoint --work-path /b --tcp-established --frozen \
             --console-socket /tmp/conmon-term.AbC123 ctr1"
        );
    }

    #[test]
    fn a_create_without_a_bundle_uses_the_working_folder() {
        let opts = with(&[]);
        assert_eq!(
            line(&command(&opts, None)),
            "/usr/bin/crun create --bundle /work --pid-file /work/pidfile-ctr1 ctr1"
        );
    }

    #[test]
    fn an_exec_detaches_and_takes_the_process_spec() {
        let opts = with(&[
            "--api-version",
            "1",
            "-b",
            "/run/ctr1/exec/s9",
            "-p",
            "/run/ctr1/exec/s9/pidfile",
            "-e",
            "--exec-attach",
            "--exec-process-spec",
            "/run/ctr1/exec/s9/process.json",
        ]);
        assert_eq!(
            line(&command(&opts, None)),
            "/usr/bin/crun exec --pid-file /run/ctr1/exec/s9/pidfile --process \
             /run/ctr1/exec/s9/process.json --detach ctr1"
        );
    }

    #[test]
    fn an_exec_with_a_terminal_names_the_console_socket_before_the_container() {
        let opts = with(&[
            "--api-version",
            "1",
            "-p",
            "/p",
            "-t",
            "-s",
            "--no-pivot",
            "--no-new-keyring",
            "-e",
            "--exec-process-spec",
            "/spec.json",
            "--runtime-opt",
            "--preserve-fds",
            "--runtime-opt",
            "2",
        ]);
        // The cgroup manager, the pivot and the keyring belong to a create.
        assert_eq!(
            line(&command(&opts, Some("/tmp/conmon-term.XyZ"))),
            "/usr/bin/crun exec --pid-file /p --process /spec.json --detach --preserve-fds 2 \
             --console-socket /tmp/conmon-term.XyZ ctr1"
        );
    }
}
