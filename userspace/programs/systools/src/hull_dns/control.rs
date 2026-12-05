// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How `hull-network` reaches the name server: it signals the process
//! whose number `aardvark.pid` holds, in the folder of the files, and
//! starts the server where there is none, as netavark does for
//! aardvark-dns.

use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

use super::files::{Directory, PID_FILE};

/// Asks the name server to read the files again.
///
/// Whether there was a server to ask: no pid file, or one of a process
/// that has ended, is none. The pid file is read as netavark writes it,
/// the number alone.
///
/// # Errors
///
/// A pid file that holds no number, and a signal the person may not send.
pub fn reload(directory: &Directory) -> io::Result<bool> {
    let text = match fs::read_to_string(directory.path().join(PID_FILE)) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    let pid = text.trim().parse().map_err(|_| {
        io::Error::other(format!("{PID_FILE} holds '{}', which is no process number", text.trim()))
    })?;
    match sysapi::process::kill(pid, libc::SIGHUP) {
        Ok(()) => Ok(true),
        Err(error) if error.raw_os_error() == Some(libc::ESRCH) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Starts the name server `binary` for the files in `directory`, and
/// waits until it is serving: it goes to the background itself, and
/// ends with a failure that it says on its standard error if it cannot.
///
/// # Errors
///
/// The server's failure, in its words.
pub fn start(binary: &Path, directory: &Directory) -> Result<(), String> {
    let output = Command::new(binary)
        .arg("--config")
        .arg(directory.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output()
        .map_err(|error| format!("{} cannot be started: {error}", binary.display()))?;
    if output.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&output.stderr);
    let said = said.trim();
    if said.is_empty() {
        Err(format!("{} ended without saying why ({})", binary.display(), output.status))
    } else {
        Err(format!("{} failed to start: {said}", binary.display()))
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn folder(name: &str) -> Directory {
        let path = std::env::temp_dir().join(format!("hull-dns-ctl-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Directory::new(path)
    }

    #[test]
    fn no_pid_file_or_a_process_that_has_ended_is_no_server_to_signal() {
        let directory = folder("none");
        assert!(!reload(&directory).unwrap());
        // A number no process has: past the pid_max of any system.
        fs::write(directory.path().join(PID_FILE), "2147483646").unwrap();
        assert!(!reload(&directory).unwrap());
        fs::write(directory.path().join(PID_FILE), "soon").unwrap();
        assert!(reload(&directory).unwrap_err().to_string().contains("no process number"));
        fs::remove_dir_all(directory.path()).unwrap();
    }

    #[test]
    fn a_server_that_is_started_is_given_the_folder_and_its_failure_is_told() {
        let directory = folder("start");
        let script = directory.path().join("server");
        fs::write(
            &script,
            "#!/bin/sh\n[ \"$1\" = --config ] || exit 3\necho \"cannot serve $2\" >&2\nexit 1\n",
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let told = start(&script, &directory).unwrap_err();
        assert!(told.contains("failed to start: cannot serve "), "{told}");
        assert!(told.contains(&directory.path().display().to_string()), "{told}");
        fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
        start(&script, &directory).unwrap();
        let missing = start(&directory.path().join("nothing"), &directory).unwrap_err();
        assert!(missing.contains("cannot be started"), "{missing}");
        fs::remove_dir_all(directory.path()).unwrap();
    }
}
