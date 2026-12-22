// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `display-test peer-listen PATH`, `peer-connect PATH`, `own-login`,
//! `new-login` and `signal-login`: login sessions (ADRs 1121 and 1139) as
//! a program sees them, for the boot test `login-sessions`. They need no
//! screen.
//!
//! The two peer commands are the ends of one Unix socket. `peer-listen`
//! binds PATH, accepts one connection, and `peer-connect` connects to
//! it; each says what `socket_peer` reports of the process at the other
//! end, as a line `peer login: N KIND (process N, user N)`. The test
//! starts them in different sign-ins and compares the lines. `own-login`
//! says the login session of the program itself as `own login: N KIND`,
//! read from its `/processes/N/status`, which a child of a sign-in's
//! shell shows as its parent's.
//!
//! `new-login` asks for a login session for this very process, and to
//! start it beside its parent as a job of the parent's, as only authd may,
//! and says `new_login: refused` and `start_beside: refused` with the
//! status if the kernel refused both, as it must: the program holds its
//! person's domain, not the domain `people`. `signal-login` asks the same way to
//! hang up a login session numbered as none is, and says
//! `signal_login: refused` with the status.

use std::fs;
use std::os::unix::net::{UnixListener, UnixStream};

use radix_abi::errors::Kernel;
use radix_abi::process::{self, LoginKind};
use radix_abi::{file, startup};
use sysapi::kernel::{self, SYS};

use crate::rig::Outcome;

/// The words `/processes/N/status` and the boot test call a kind.
fn kind_name(raw: u32) -> &'static str {
    u8::try_from(raw).ok().and_then(LoginKind::from_raw).map_or("unknown", LoginKind::name)
}

/// Says what `socket_peer` reports of the process at the other end of
/// `stream`.
fn say_peer(stream: &UnixStream) -> Outcome {
    let slot = kernel::slot_of(stream);
    let peer = file::socket_peer(&SYS, slot).map_err(|err| format!("socket_peer: {err:?}"))?;
    println!(
        "peer login: {} {} (process {}, user {})",
        peer.login,
        kind_name(peer.login_kind),
        peer.process,
        peer.user
    );
    Ok(())
}

/// Binds `path`, accepts one connection and says who connected.
pub fn listen(path: &str) -> Outcome {
    let _ = fs::remove_file(path);
    let listener = UnixListener::bind(path).map_err(|err| format!("{path}: {err}"))?;
    let (stream, _) = listener.accept().map_err(|err| format!("accepting on {path}: {err}"))?;
    say_peer(&stream)
}

/// Connects to the socket at `path` and says who listens.
pub fn connect(path: &str) -> Outcome {
    let stream = UnixStream::connect(path).map_err(|err| format!("{path}: {err}"))?;
    say_peer(&stream)
}

/// Says the login session of this process, as its status file has it.
pub fn own_login() -> Outcome {
    let path = format!("/processes/{}/status", std::process::id());
    let status = fs::read_to_string(&path).map_err(|err| format!("{path}: {err}"))?;
    let line = status.lines().find_map(|line| line.strip_prefix("login: "));
    println!("own login: {}", line.ok_or_else(|| format!("{path} has no login line"))?);
    Ok(())
}

/// Asks for a login session for this process, and to start it beside its
/// parent, which must both be refused.
pub fn new_login() -> Outcome {
    let (own, logins) = (startup::SLOT_PROCESS, startup::SLOT_DOMAIN);
    match process::new_login(&SYS, own, logins, own, LoginKind::Console) {
        Err(status) if Kernel::from_status(status) == Some(Kernel::NotPermitted) => {
            println!("new_login: refused: not_permitted");
        }
        other => {
            return Err(format!("new_login by a program that is not authd gave {other:?}"));
        }
    }
    // The kernel looks at the domain before the process: one that runs,
    // as this one does, is refused with busy to whoever holds the domain.
    let parent = u64::from(std::os::unix::process::parent_id());
    match process::start_beside(&SYS, own, logins, own, parent) {
        Err(status) if Kernel::from_status(status) == Some(Kernel::NotPermitted) => {
            println!("start_beside: refused: not_permitted");
            Ok(())
        }
        other => Err(format!("start_beside by a program that is not authd gave {other:?}")),
    }
}

/// Asks the kernel to hang up a login session, which must be refused. The
/// number is one no session has, so that nothing is hung up even if the
/// kernel let it through.
pub fn signal_login() -> Outcome {
    let (own, logins) = (startup::SLOT_PROCESS, startup::SLOT_DOMAIN);
    let hang_up = libc::SIGHUP.unsigned_abs();
    match process::signal_login(&SYS, own, logins, u64::MAX >> 8, hang_up) {
        Err(status) if Kernel::from_status(status) == Some(Kernel::NotPermitted) => {
            println!("signal_login: refused: not_permitted");
            Ok(())
        }
        other => Err(format!("signal_login by a program that is not authd gave {other:?}")),
    }
}
