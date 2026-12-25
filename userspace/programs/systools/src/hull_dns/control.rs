// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How `hull-network` reaches the name server, and how the server shows it
//! is there: the process whose number `aardvark.pid` holds, in the folder
//! of the files, is the server only while it holds a `flock` on that file,
//! which it does for its whole life. A pid file with nobody holding it is
//! a dead server's, and its number may be another process's now, so it is
//! never signalled. `hull-network` asks a running server to read the files
//! again with a request and a signal, waits for the server's answer
//! ([`Directory::request`]), and starts the server where there is none, as
//! netavark does for aardvark-dns.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use sysapi::fs::{Lock, lock};

use super::files::{Directory, PID_FILE};

/// How long a reload may take before the name server is called stuck.
const ANSWER_WAIT: Duration = Duration::from_secs(10);
/// How often a process that waits for an answer looks for it.
const ANSWER_LOOK: Duration = Duration::from_millis(5);

/// The pid file of a running server, held locked until the server ends.
#[derive(Debug)]
pub struct PidFile {
    /// Open for as long as the lock is held.
    _file: File,
    directory: Directory,
}

impl PidFile {
    /// Locks the pid file, which is made if it is not there, and writes the
    /// number of this process in it.
    ///
    /// # Errors
    ///
    /// `ErrorKind::WouldBlock` when another process holds the lock: a
    /// server is running already. What the folder or the file fails with.
    pub fn take(directory: &Directory) -> io::Result<PidFile> {
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o644)
            .open(directory.path().join(PID_FILE))?;
        // Not truncated before the lock is held: a running server's number
        // stays in the file it holds.
        lock(&file, Lock::Exclusive, false)?;
        file.set_len(0)?;
        file.write_all(format!("{}\n", std::process::id()).as_bytes())?;
        Ok(PidFile { _file: file, directory: directory.clone() })
    }

    /// Takes the file away and lets go of the lock, in that order, so that
    /// a process that finds the file finds a server that is there.
    ///
    /// # Errors
    ///
    /// That the file cannot be removed.
    pub fn remove(self) -> io::Result<()> {
        match fs::remove_file(self.directory.path().join(PID_FILE)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

/// The number of the process that runs the server of `directory`, if one
/// is running: the pid file is there and another process holds its lock.
///
/// # Errors
///
/// A pid file that holds no process number, and what the file fails with.
pub fn running(directory: &Directory) -> io::Result<Option<libc::pid_t>> {
    let mut file = match File::open(directory.path().join(PID_FILE)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    match lock(&file, Lock::Shared, false) {
        // Nobody holds it, and the lock goes when `file` does.
        Ok(()) => return Ok(None),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
        Err(error) => return Err(error),
    }
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    let pid = text.trim().parse::<libc::pid_t>().ok().filter(|pid| *pid > 0).ok_or_else(|| {
        io::Error::other(format!("{PID_FILE} holds '{}', which is no process number", text.trim()))
    })?;
    Ok(Some(pid))
}

/// A reload that was asked for and not yet answered.
#[derive(Debug)]
pub struct Asked {
    directory: Directory,
}

/// Asks the running name server to read the files again, after the file of
/// `network` was changed, with the request that the answer goes to. `None`
/// when no server is running. The caller holds the folder's lock, which
/// keeps another process from starting a second server meanwhile.
///
/// # Errors
///
/// A pid file that holds no process number, a signal the person may not
/// send, and what the request fails with.
pub fn reload(directory: &Directory, network: &str) -> io::Result<Option<Asked>> {
    let Some(pid) = running(directory)? else { return Ok(None) };
    directory.request(network)?;
    if let Err(error) = sysapi::process::kill(pid, libc::SIGHUP) {
        directory.withdraw()?;
        return Err(error);
    }
    Ok(Some(Asked { directory: directory.clone() }))
}

impl Asked {
    /// Waits until the server has read the files again.
    ///
    /// # Errors
    ///
    /// What the server says is wrong with the network, that it ended or
    /// did not answer within [`ANSWER_WAIT`], and what the folder fails
    /// with.
    pub fn wait(self) -> io::Result<()> {
        let until = Instant::now() + ANSWER_WAIT;
        loop {
            if let Some(said) = self.directory.take_answer()? {
                return if said.is_empty() { Ok(()) } else { Err(io::Error::other(said)) };
            }
            let why = if running(&self.directory)?.is_none() {
                "the name server ended before it read the files"
            } else if Instant::now() >= until {
                "the name server did not read the files in time"
            } else {
                std::thread::sleep(ANSWER_LOOK);
                continue;
            };
            self.directory.withdraw()?;
            return Err(io::Error::other(why));
        }
    }
}

/// Starts the name server `binary` for the files in `directory`, and
/// waits until it is serving: it goes to the background itself, and
/// ends with a failure that it says on its standard error if it cannot.
/// It fails if it cannot serve `network`, the one that is being set up.
///
/// # Errors
///
/// The server's failure, in its words.
pub fn start(binary: &Path, directory: &Directory, network: &str) -> Result<(), String> {
    let output = Command::new(binary)
        .arg("--config")
        .arg(directory.path())
        .arg("--network")
        .arg(network)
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

    use sysapi::signal::{self, Caught};

    use super::*;

    fn folder(name: &str) -> Directory {
        let path = std::env::temp_dir().join(format!("hull-dns-ctl-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Directory::new(path)
    }

    #[test]
    fn a_pid_file_nobody_holds_is_no_server_whatever_number_it_has() {
        let directory = folder("none");
        assert_eq!(running(&directory).unwrap(), None);
        // The number of this very process: alive, and no server.
        fs::write(directory.path().join(PID_FILE), format!("{}\n", std::process::id())).unwrap();
        assert_eq!(running(&directory).unwrap(), None);
        assert!(reload(&directory, "lab").unwrap().is_none());
        assert!(directory.requests().unwrap().is_empty());
        fs::remove_dir_all(directory.path()).unwrap();
    }

    #[test]
    fn a_pid_file_that_is_held_names_the_server_and_one_with_no_number_is_refused() {
        let directory = folder("held");
        let held = PidFile::take(&directory).unwrap();
        assert_eq!(running(&directory).unwrap(), Some(std::process::id().cast_signed()));
        // A second server cannot take it.
        let again = PidFile::take(&directory).unwrap_err();
        assert_eq!(again.kind(), io::ErrorKind::WouldBlock);
        // The number it holds is still the first one's.
        assert_eq!(
            fs::read_to_string(directory.path().join(PID_FILE)).unwrap(),
            format!("{}\n", std::process::id())
        );
        // Held, with a number that can name no one process: 0 would be
        // this process's group, and a negative number another group.
        for text in ["0", "-1", "soon", ""] {
            fs::write(directory.path().join(PID_FILE), text).unwrap();
            let why = running(&directory).unwrap_err().to_string();
            assert!(why.contains("no process number"), "{text}: {why}");
        }
        held.remove().unwrap();
        assert_eq!(running(&directory).unwrap(), None);
        assert!(!directory.path().join(PID_FILE).exists());
        // Nothing holds it any more: the next server takes it.
        PidFile::take(&directory).unwrap().remove().unwrap();
        fs::remove_dir_all(directory.path()).unwrap();
    }

    #[test]
    fn a_reload_waits_for_the_answer_the_server_gives() {
        let directory = folder("answer");
        // This process stands for the server: it holds the pid file, and
        // catches the signal. An ignored one would stay ignored in every
        // program that another test starts.
        static RELOAD: Caught = Caught::new();
        let server = PidFile::take(&directory).unwrap();
        signal::catch(libc::SIGHUP, &RELOAD, libc::SA_RESTART).unwrap();
        let asked = reload(&directory, "lab").unwrap().expect("a server is running");
        let requests = directory.requests().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].network, "lab");
        let answering = directory.clone();
        let answerer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            answering.answer(&requests[0], "").unwrap();
        });
        asked.wait().unwrap();
        answerer.join().unwrap();
        assert!(directory.requests().unwrap().is_empty());
        // What is wrong with the network is the failure.
        let asked = reload(&directory, "lab").unwrap().unwrap();
        let request = directory.requests().unwrap().remove(0);
        directory.answer(&request, "network lab is not served: occupied").unwrap();
        assert_eq!(asked.wait().unwrap_err().to_string(), "network lab is not served: occupied");
        // A server that ends before it answers ends the wait.
        let asked = reload(&directory, "lab").unwrap().unwrap();
        server.remove().unwrap();
        let why = asked.wait().unwrap_err().to_string();
        assert!(why.contains("ended before it read"), "{why}");
        assert!(directory.requests().unwrap().is_empty());
        fs::remove_dir_all(directory.path()).unwrap();
    }

    #[test]
    fn a_server_that_is_started_is_given_the_folder_and_the_network_and_its_failure_is_told() {
        let directory = folder("start");
        let script = directory.path().join("server");
        fs::write(
            &script,
            "#!/bin/sh\n[ \"$1\" = --config ] && [ \"$3\" = --network ] || exit 3\n\
             echo \"cannot serve $4 from $2\" >&2\nexit 1\n",
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let told = start(&script, &directory, "lab").unwrap_err();
        assert!(told.contains("failed to start: cannot serve lab from "), "{told}");
        assert!(told.contains(&directory.path().display().to_string()), "{told}");
        fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
        start(&script, &directory, "lab").unwrap();
        let missing = start(&directory.path().join("nothing"), &directory, "lab").unwrap_err();
        assert!(missing.contains("cannot be started"), "{missing}");
        fs::remove_dir_all(directory.path()).unwrap();
    }
}
