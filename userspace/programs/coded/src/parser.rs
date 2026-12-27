// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One parser: a process that has a socket and no way to anything else.
//!
//! It is made without a root, a network or a log, so that there is no moment
//! at which it holds them, and in a resource domain of its own, whose limit
//! is the one that memory of C's is held to as well. What a process has by
//! itself, code-parser(8) lets go of before it hears the first byte.
//!
//! On another system, where the tests run, it is started as any program is.

use std::io;
use std::os::fd::OwnedFd;
use std::path::Path;

use sysapi::process;

/// How much memory a parser may have: its trees
/// (`code_parser::session::TREES_MAX`) and half as much again for the texts
/// and for what weighs more than most.
pub const MEMORY: u64 = 1536 << 20;

/// A parser that runs, or has ended by itself. It ends with this.
#[derive(Debug)]
pub struct Parser {
    number: libc::pid_t,
    has_ended: bool,
    /// Its domain, by which it is stopped with whatever it might have
    /// started.
    #[cfg(target_os = "radix")]
    domain: OwnedFd,
}

impl Parser {
    /// Starts `program` with `socket` as its standard input. While somebody
    /// else has that open too, the app does not hear the parser's end.
    ///
    /// # Errors
    ///
    /// What the kernel refuses it with.
    pub fn start(program: &Path, socket: &OwnedFd) -> io::Result<Parser> {
        make(program, socket)
    }

    /// Whether it runs.
    pub fn runs(&mut self) -> bool {
        // One that cannot be waited for is none.
        self.has_ended = self.has_ended || !matches!(process::try_wait(self.number), Ok(None));
        !self.has_ended
    }
}

impl Drop for Parser {
    fn drop(&mut self) {
        if self.runs() {
            self.stop();
            let _ = process::wait(self.number);
        }
    }
}

#[cfg(not(target_os = "radix"))]
fn make(program: &Path, socket: &OwnedFd) -> io::Result<Parser> {
    let child =
        std::process::Command::new(program).env_clear().stdin(socket.try_clone()?).spawn()?;
    // A number that waits is the child's as long as nobody waited.
    Ok(Parser { number: child.id().cast_signed(), has_ended: false })
}

#[cfg(not(target_os = "radix"))]
impl Parser {
    fn stop(&self) {
        let _ = process::kill(self.number, libc::SIGKILL);
    }
}

#[cfg(target_os = "radix")]
use radix::make;

#[cfg(target_os = "radix")]
mod radix {
    use std::fs::File;
    use std::io;
    use std::os::fd::OwnedFd;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::atomic::{AtomicU32, Ordering};

    use radix_abi::capability::Rights;
    use radix_abi::directory::{self, OpenFlags};
    use radix_abi::resource_domain::{self, OomClass, WEIGHT_DEFAULT};
    use radix_abi::{process, startup};
    use sysapi::domain::PAGE_BYTES;
    use sysapi::kernel::{SYS, io_error, new_descriptor, slot_of};

    use super::{MEMORY, Parser};

    /// The slots a program of the C library's has.
    const SLOTS: u32 = 128;

    /// Tells the domains apart in top(1).
    static NEXT: AtomicU32 = AtomicU32::new(0);

    pub(super) fn make(program: &Path, socket: &OwnedFd) -> io::Result<Parser> {
        let path = program.as_os_str().as_bytes();
        let file = new_descriptor(|to| {
            let path = path.strip_prefix(b"/").unwrap_or(path);
            directory::open(&SYS, startup::SLOT_ROOT, path, OpenFlags::NONE, Rights::READ, to, 0)
                .map(|_| ())
        });
        let name = format!("parser-{}", NEXT.fetch_add(1, Ordering::Relaxed));
        let domain = new_descriptor(|to| {
            let (name, pages) = (name.as_bytes(), MEMORY / PAGE_BYTES);
            let above = startup::SLOT_DOMAIN;
            resource_domain::create(&SYS, above, name, WEIGHT_DEFAULT, pages, OomClass::App, to)
        });
        let (file, domain) = (file.map_err(io_error)?, domain.map_err(io_error)?);
        let child =
            new_descriptor(|to| resource_domain::create_process(&SYS, slot_of(&domain), SLOTS, to))
                .map_err(io_error)?;
        // What it writes where nobody listens is gone.
        let null = File::options().write(true).open("/devices/null")?;
        let given = [
            (startup::SLOT_RANDOM, startup::SLOT_RANDOM, Rights::ALL),
            (slot_of(socket), startup::SLOT_FD_BASE, Rights::ALL),
            (slot_of(&null), startup::SLOT_FD_BASE + 1, Rights::WRITE),
            (slot_of(&null), startup::SLOT_FD_BASE + 2, Rights::WRITE),
        ];
        for (from, to, rights) in given {
            process::share(&SYS, slot_of(&child), from, to, rights, 0).map_err(io_error)?;
        }
        let block = exec_block(path);
        process::exec(&SYS, slot_of(&child), slot_of(&file), &block).map_err(io_error)?;
        let number = process::info(&SYS, slot_of(&child)).map_err(io_error)?.number;
        let number = libc::pid_t::try_from(number).map_err(|_| io::ErrorKind::InvalidData)?;
        Ok(Parser { number, has_ended: false, domain })
    }

    /// The block that `exec` takes (radix-process(2)): one argument, the
    /// program's own name, no environment, the folder it is in, and its path.
    fn exec_block(path: &[u8]) -> Vec<u8> {
        let mut block = Vec::new();
        for word in [process::EXEC_VERSION, 1, 0, 2] {
            block.extend(word.to_le_bytes());
        }
        for string in [path, b"/", path] {
            block.extend(string);
            block.push(0);
        }
        block
    }

    impl Parser {
        pub(super) fn stop(&self) {
            let _ = resource_domain::stop(&SYS, slot_of(&self.domain));
        }
    }
}
