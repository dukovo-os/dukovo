// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the monitor leaves behind when the container has ended: the exit
//! files, the oom files and the exit command that [`super::exit`] names.
//!
//! Podman waits for these files and not for the monitor's process, so each
//! is written whole, by a rename, as `g_file_set_contents` writes it.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use super::args::Options;
use super::exit::{self, ExitFile, FILE_MODE};

/// Writes `file` whole: a file of its own name with the process's number
/// after it, renamed over the name.
///
/// # Errors
///
/// What making, writing or renaming the file fails with.
pub fn write_whole(file: &ExitFile) -> io::Result<()> {
    let temporary = format!("{}.{}", file.path, std::process::id());
    let mut written = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(FILE_MODE)
        .open(&temporary)?;
    let result = written.write_all(file.contents.as_bytes());
    drop(written);
    match result.and_then(|()| fs::rename(&temporary, &file.path)) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = fs::remove_file(&temporary);
            Err(error)
        }
    }
}

/// Writes the exit files that say the container ended with `status`: the
/// persist folder's, then the exit folder's. A file that cannot be written
/// is a failure the caller reports, and the others are still written.
///
/// # Errors
///
/// The first file's failure, with its path.
pub fn write_exit_files(options: &Options, status: i32) -> io::Result<()> {
    let mut first_failure = None;
    for file in exit::exit_files(options, status) {
        if let Err(error) = write_whole(&file) {
            first_failure.get_or_insert(io::Error::new(
                error.kind(),
                format!("Failed to write {} to the exit file: {error}", file.path),
            ));
        }
    }
    first_failure.map_or(Ok(()), Err)
}

/// Makes the empty oom files. Whether they all were made.
pub fn create_oom_files(options: &Options) -> bool {
    exit::oom_files(options).iter().all(|path| File::create(Path::new(path)).is_ok())
}

/// Runs the exit command, if there is one, after the exit delay, and waits
/// for it. Its standard streams are the null device's: the monitor has no
/// terminal, and the command is Podman's cleanup, which logs for itself.
///
/// # Errors
///
/// What starting the program fails with.
pub fn run_exit_command(options: &Options) -> io::Result<()> {
    let Some(command) = exit::exit_command(options) else { return Ok(()) };
    if command.delay_seconds > 0 {
        std::thread::sleep(Duration::from_secs(u64::from(command.delay_seconds)));
    }
    let Some((program, arguments)) = command.argv.split_first() else { return Ok(()) };
    Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::args::{Invocation, parse};
    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("hull-finish-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("the test folder is made");
        path
    }

    fn options(extra: &[&str]) -> Options {
        let mut args = vec!["-c", "ctr1", "-u", "u", "-r", "/r", "-l", "none"];
        args.extend(extra);
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        match parse(&args, "/w") {
            Ok(Invocation::Run(options)) => *options,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_status_goes_to_both_folders_with_no_newline_and_no_leftover() {
        let dir = folder("exit");
        let (persist, exits) = (dir.join("persist"), dir.join("exits"));
        fs::create_dir_all(&persist).unwrap();
        fs::create_dir_all(&exits).unwrap();
        let opts = options(&[
            "--persist-dir",
            persist.to_str().unwrap(),
            "--exit-dir",
            exits.to_str().unwrap(),
        ]);
        write_exit_files(&opts, 137).unwrap();
        assert_eq!(fs::read_to_string(persist.join("exit")).unwrap(), "137");
        assert_eq!(fs::read_to_string(exits.join("ctr1")).unwrap(), "137");
        assert_eq!(fs::read_dir(&exits).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folder_that_is_gone_fails_the_write_and_the_other_file_is_still_written() {
        let dir = folder("missing");
        let opts = options(&[
            "--persist-dir",
            dir.join("gone").to_str().unwrap(),
            "--exit-dir",
            dir.to_str().unwrap(),
        ]);
        let error = write_exit_files(&opts, 1).unwrap_err();
        assert!(error.to_string().contains("gone/exit"), "{error}");
        assert_eq!(fs::read_to_string(dir.join("ctr1")).unwrap(), "1");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_oom_files_go_beside_the_exit_file_and_in_the_bundle() {
        let dir = folder("oom");
        let (persist, bundle) = (dir.join("persist"), dir.join("bundle"));
        fs::create_dir_all(&persist).unwrap();
        fs::create_dir_all(&bundle).unwrap();
        let opts =
            options(&["--persist-dir", persist.to_str().unwrap(), "-b", bundle.to_str().unwrap()]);
        assert!(create_oom_files(&opts));
        assert!(persist.join("oom").exists() && bundle.join("oom").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_exit_command_runs_with_its_arguments_and_the_monitor_waits_for_it() {
        let dir = folder("command");
        let marker = dir.join("ran");
        let opts = options(&[
            "--exit-command",
            "/bin/sh",
            "--exit-command-arg",
            "-c",
            "--exit-command-arg",
            &format!("echo \"$0 $1\" > {}", marker.display()),
            "--exit-command-arg",
            "container",
            "--exit-command-arg",
            "cleanup",
        ]);
        run_exit_command(&opts).unwrap();
        assert_eq!(fs::read_to_string(&marker).unwrap(), "container cleanup\n");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn no_exit_command_is_nothing_to_run() {
        assert!(run_exit_command(&options(&[])).is_ok());
    }
}
