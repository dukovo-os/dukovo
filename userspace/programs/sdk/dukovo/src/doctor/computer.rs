// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The computer `doctor` looks at. It asks through [`Computer`] alone, so
//! that its checks are tried against computers that are not there.

use std::io::ErrorKind;
use std::process::{Command, Stdio};

use app_build::toolchain::NO_INSTALL;
use app_build::{Context, Result};

/// The system a computer runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    /// Any Linux.
    Linux,
    /// macOS.
    MacOs,
    /// Windows.
    Windows,
    /// Dukovo, which runs apps itself.
    Dukovo,
}

/// What `doctor` asks a computer.
pub trait Computer {
    /// Its system.
    fn system(&self) -> System;
    /// Whether its processor is an Arm one.
    fn arm(&self) -> bool;
    /// How many processors it has.
    fn processors(&self) -> usize;
    /// The environment variable `name`, if it is set and not empty.
    fn variable(&self, name: &str) -> Option<String>;
    /// The text of the file `path`.
    fn read(&self, path: &str) -> Option<String>;
    /// Whether there is a file `path`.
    fn exists(&self, path: &str) -> bool;
    /// Opens the device `path` to read and write, and closes it.
    ///
    /// # Errors
    ///
    /// Why it cannot be opened.
    fn open_device(&self, path: &str) -> std::result::Result<(), ErrorKind>;
    /// What `program` writes to its output when it is there and succeeds.
    fn run(&self, program: &str, arguments: &[&str]) -> Option<String>;
    /// Runs `words` for the person to see, its output on standard error
    /// when `aside`, and says whether it succeeded.
    ///
    /// # Errors
    ///
    /// If it cannot be started.
    fn execute(&self, words: &[String], aside: bool) -> Result<bool>;
}

/// The computer this program runs on.
#[derive(Debug)]
pub struct ThisComputer;

impl Computer for ThisComputer {
    fn system(&self) -> System {
        match std::env::consts::OS {
            "macos" => System::MacOs,
            "windows" => System::Windows,
            "radix" => System::Dukovo,
            _ => System::Linux,
        }
    }

    fn arm(&self) -> bool {
        // A program built for Intel also runs on an Arm computer, so the
        // system is asked, not the program.
        let says = |program: &str, arguments: &[&str], arm: &str| {
            self.run(program, arguments).is_some_and(|said| said.trim() == arm)
        };
        std::env::consts::ARCH == "aarch64"
            || match self.system() {
                System::MacOs => says("sysctl", &["-n", "hw.optional.arm64"], "1"),
                System::Windows => says(
                    "powershell",
                    &["-NoProfile", "-Command", "(Get-CimInstance Win32_Processor).Architecture"],
                    // The number of ARM64.
                    "12",
                ),
                System::Linux | System::Dukovo => false,
            }
    }

    fn processors(&self) -> usize {
        std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
    }

    fn variable(&self, name: &str) -> Option<String> {
        std::env::var(name).ok().filter(|value| !value.is_empty())
    }

    fn read(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn exists(&self, path: &str) -> bool {
        std::path::Path::new(path).is_file()
    }

    fn open_device(&self, path: &str) -> std::result::Result<(), ErrorKind> {
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map(drop)
            .map_err(|why| why.kind())
    }

    fn run(&self, program: &str, arguments: &[&str]) -> Option<String> {
        // Looking installs no toolchain, as rustup would to answer for the
        // one that a folder's `rust-toolchain.toml` names.
        let (variable, no) = NO_INSTALL;
        let said = Command::new(program)
            .args(arguments)
            .env(variable, no)
            .stdin(Stdio::null())
            .output()
            .ok()?;
        said.status.success().then(|| String::from_utf8_lossy(&said.stdout).into_owned())
    }

    fn execute(&self, words: &[String], aside: bool) -> Result<bool> {
        let Some((program, arguments)) = words.split_first() else { return Ok(true) };
        let mut command = Command::new(program);
        command.args(arguments);
        if aside {
            command.stdout(std::io::stderr());
        }
        let status = command.status().context(|| format!("running {program}"))?;
        Ok(status.success())
    }
}

/// Computers for the tests.
#[cfg(test)]
pub mod fake {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use super::*;

    /// A computer that is what a test says it is.
    pub struct Fake {
        /// Its system.
        pub system: System,
        /// Whether it has an Arm processor.
        pub arm: bool,
        /// What each command line writes; a line that is not here is not
        /// installed.
        pub programs: BTreeMap<String, String>,
        /// Its files and their text.
        pub files: BTreeMap<String, String>,
        /// What opening `/dev/kvm` gives.
        pub kvm: std::result::Result<(), ErrorKind>,
        /// Whether its person's name is not in the environment.
        pub nameless: bool,
        /// The command lines it was told to execute.
        pub executed: RefCell<Vec<String>>,
    }

    impl Fake {
        /// A computer with nothing on it.
        pub fn new(system: System) -> Fake {
            Fake {
                system,
                arm: false,
                programs: BTreeMap::new(),
                files: BTreeMap::new(),
                kvm: Err(ErrorKind::NotFound),
                nameless: false,
                executed: RefCell::new(Vec::new()),
            }
        }

        /// With `line` writing `says`.
        pub fn program(mut self, line: &str, says: &str) -> Fake {
            self.programs.insert(line.to_string(), says.to_string());
            self
        }

        /// With the file `path` holding `text`.
        pub fn file(mut self, path: &str, text: &str) -> Fake {
            self.files.insert(path.to_string(), text.to_string());
            self
        }
    }

    impl Computer for Fake {
        fn system(&self) -> System {
            self.system
        }

        fn arm(&self) -> bool {
            self.arm
        }

        fn processors(&self) -> usize {
            8
        }

        fn variable(&self, name: &str) -> Option<String> {
            match name {
                "USER" => (!self.nameless).then(|| "alex".into()),
                "ProgramFiles" => Some(r"C:\Program Files".into()),
                _ => None,
            }
        }

        fn read(&self, path: &str) -> Option<String> {
            self.files.get(path).cloned()
        }

        fn exists(&self, path: &str) -> bool {
            self.files.contains_key(path)
        }

        fn open_device(&self, _path: &str) -> std::result::Result<(), ErrorKind> {
            self.kvm
        }

        fn run(&self, program: &str, arguments: &[&str]) -> Option<String> {
            let line = std::iter::once(program)
                .chain(arguments.iter().copied())
                .collect::<Vec<_>>()
                .join(" ");
            self.programs.get(&line).cloned()
        }

        fn execute(&self, words: &[String], _aside: bool) -> Result<bool> {
            self.executed.borrow_mut().push(words.join(" "));
            Ok(!words.iter().any(|word| word == "fails"))
        }
    }
}
