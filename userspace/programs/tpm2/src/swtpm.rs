// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! swtpm, a TPM 2.0 in software built on the specification's own reference
//! code, for the tests of this crate and of those that use it.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use crate::{Tpm, Transport};

/// A running swtpm, ended and wiped when dropped.
#[derive(Debug)]
pub struct Chip {
    dir: PathBuf,
    process: Child,
}

impl Chip {
    /// One with no state yet; `None`, with a note, where swtpm is not
    /// installed, which only CI minds.
    ///
    /// # Panics
    ///
    /// On CI, if swtpm does not start.
    #[must_use]
    pub fn new() -> Option<Chip> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tpm2-{}-{number}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        match Chip::start(&dir) {
            Ok(process) => Some(Chip { dir, process }),
            Err(err) => {
                let _ = std::fs::remove_dir_all(&dir);
                assert!(std::env::var_os("CI").is_none(), "swtpm does not start: {err}");
                eprintln!("not tested: swtpm does not start: {err}");
                None
            }
        }
    }

    fn start(dir: &Path) -> io::Result<Child> {
        let socket = dir.join("socket");
        let _ = std::fs::remove_file(&socket);
        let process = Command::new("swtpm")
            .args(["socket", "--tpm2", "--flags", "not-need-init,startup-clear", "--tpmstate"])
            .arg(format!("dir={}", dir.display()))
            .arg("--server")
            .arg(format!("type=unixio,path={}", socket.display()))
            .stdout(Stdio::null())
            .spawn()?;
        let start = Instant::now();
        while !socket.exists() && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(process)
    }

    /// A restart of the computer: the registers start anew, and what was
    /// sealed stays.
    ///
    /// # Panics
    ///
    /// If it does not start again.
    pub fn restart(&mut self) {
        self.process.kill().unwrap();
        self.process.wait().unwrap();
        self.process = Chip::start(&self.dir).unwrap();
    }

    /// A line to it.
    ///
    /// # Panics
    ///
    /// If it does not run.
    #[must_use]
    pub fn socket(&self) -> Socket {
        Socket(UnixStream::connect(self.dir.join("socket")).unwrap())
    }

    /// The TPM.
    ///
    /// # Panics
    ///
    /// If it does not run.
    #[must_use]
    pub fn open(&self) -> Tpm {
        Tpm::with(Box::new(self.socket())).unwrap()
    }
}

impl Drop for Chip {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The line to it.
#[derive(Debug)]
pub struct Socket(UnixStream);

impl Transport for Socket {
    fn transmit(&mut self, command: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
        self.0.write_all(command)?;
        let mut answer = Zeroizing::new(vec![0; 4096]);
        let len = self.0.read(&mut answer)?;
        answer.truncate(len);
        Ok(answer)
    }
}
